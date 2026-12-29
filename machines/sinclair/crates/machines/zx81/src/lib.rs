mod beam;
mod bus;
pub use bus::LOG_CHIPS;
mod keyboard;
mod save_state;
pub mod tape;
mod video;

use machine::{Clock, Machine, Region, RunStats};
use z80::Cpu;

use bus::Zx81Bus;
pub use keyboard::Zx81Key;

/// ZX81 ROM size (8K, the unexpanded machine's only ROM chip).
pub const ROM_SIZE: usize = 0x2000;
/// The ZX80's ROM size.
pub const ZX80_ROM_SIZE: usize = 0x1000;
/// Fixed RAM base address on real hardware.
pub const RAM_BASE: u16 = 0x4000;
/// Unexpanded ZX81 RAM size (1K on-board, no 16K RAM pack).
pub const RAM_SIZE: usize = 0x0400;
/// The RAM sizes (in K) a machine can have: the on-board 1K, a 2K upgrade, and the 16K, 32K, 48K and 56K packs.
pub const RAM_KB_CHOICES: [usize; 6] = [1, 2, 16, 32, 48, 56];
/// The ZX80's: its own 1K, 2K, and the 16K pack.
pub const ZX80_RAM_KB_CHOICES: [usize; 3] = [1, 2, 16];

/// Real ZX81 NMI generator rate while running: one pulse per TV line. The
/// ULA's sync/NMI generator counts 207 cycles of the 3.25 MHz clock and
/// resets (63.7 us, a little short of PAL's 64 us), and the ROM's display
/// code is written for 207 T-states per line (Andy Rea's ULA schematics,
/// the CLK emulator's ZX80/ZX81 notes; EightyOne and ZEsarUX count 207 too).
/// An earlier value here, 208, was derived as 64 us * 3.25 MHz instead.
/// Applied for NTSC/Japan too (the same ULA counter).
const NMI_PERIOD_TSTATES: u32 = 207;

/// TV lines in one host frame: a PAL frame of 312 (262 on NTSC). The ZX81
/// draws its own vertical sync in software, so this only sets the pacing
/// quantum `frame_rate` reports (312 x 207 = 64584 T-states, 50.32 Hz),
/// the frame ZEsarUX counts too.
const PAL_FRAME_LINES: u32 = 312;
const NTSC_FRAME_LINES: u32 = 262;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// The earlier machine: a 4K ROM and no NMI generator, so it shows a picture only while it waits for a key.
    Zx80,
    Zx81,
}

/// Where a ROM's `LOAD` and `SAVE` touch the tape, all read from the ROMs.
struct TapeEntries {
    /// `LOAD` starts to read, `SAVE` to write; the opcode there, so that a custom ROM that has something else is left alone.
    load: (u16, u8),
    save: (u16, u8),
    /// The first instruction of the loop that stores the data, once a name (if any) has matched.
    data: (u16, [u8; 2]),
    /// Where the ROM goes when the loop has reached `E_LINE`.
    done: u16,
    /// Where a file's data goes, and where the `E_LINE` variable is in it.
    org: u16,
    e_line: usize,
}

const ZX81_TAPE: TapeEntries = TapeEntries {
    load: (LOAD_ENTRY, CALL_OPCODE),
    save: (SAVE_ENTRY, CALL_OPCODE),
    data: (LOAD_DATA_ENTRY, [0xFD, 0x34]),
    done: LOAD_DONE,
    org: FILE_ORG,
    e_line: 11,
};

const ZX80_TAPE: TapeEntries = TapeEntries {
    // POP DE, the first instruction of both.
    load: (0x0206, 0xD1),
    save: (0x01B6, 0xD1),
    // LD E,8
    data: (0x0220, [0x1E, 0x08]),
    done: 0x0203,
    org: 0x4000,
    e_line: 10,
};

/// What a ZX80 program must leave free for the shortest display file and the stack.
const ZX80_WORK_SPACE: usize = 64;

/// How the picture is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    /// From what the CPU fetches, where the beam is: every trick shows, and nothing shows when the program does not draw.
    Beam,
    /// Decoded from the display file at the end of the frame, whatever the program does.
    Memory,
}

/// A ZX81: a Z80 core, an 8K ROM, 1K of RAM, a keyboard matrix, and video
/// output (`render_frame`, decoded from the display file using the real
/// ROM character generator), and a cassette interface (`tape`). `step` fires a real NMI at
/// `NMI_PERIOD_TSTATES` while `Zx81Bus::nmi_generator_running` is set
/// (which the ROM's own `OUT (0xFE)`/`OUT (0xFD)` control, verified against
/// `roms/zx81/zx81.rom`'s actual usage -- see `bus::Zx81Bus`'s doc
/// comment), matching real hardware's continuous line-rate NMI generator.
/// `render_frame` itself still doesn't model real pixel-level video
/// generation (that's a much bigger undertaking -- the NMI's real purpose
/// on hardware is timing the Z80's own instruction-fetch pattern into a
/// picture, which this does not reproduce); it decodes a static snapshot
/// of current display-file state on demand. The NMI *is* what makes that
/// snapshot meaningful over time, though: it's what drives the ROM's
/// cursor-blink counter and its BASIC-execution HALT/NMI runtime loop, so
/// without it the display file was observed to freeze indefinitely (see
/// `TODO.md`'s Interrupts section).
#[derive(Clone)]
pub struct Zx81 {
    cpu: Cpu,
    bus: Zx81Bus,
    model: Model,
    region: Region,
    /// T-states accumulated since the last NMI, while the generator is
    /// running. Not reset when the generator stops -- modeled as a gated
    /// free-running oscillator (its output is gated off, not its counting),
    /// so re-enabling resumes from wherever it left off rather than
    /// restarting a fresh period. No strong evidence either way from real
    /// hardware; this is the simpler of the two reasonable choices.
    beam: beam::Beam,
    /// The generator gave a pulse that the CPU has not answered yet.
    nmi_waits: bool,
    /// Where `render_frame` gets the picture.
    display: Display,
    /// Whether `render_frame` pads the active picture with a border (see
    /// `video::BORDER_PX`). On by default -- `set_border` is how a caller
    /// (e.g. `retroclawd --no-border`) turns it off. Not a `new()`
    /// parameter deliberately: nearly every caller (tests included) wants
    /// the default, and a setter avoids touching every existing call site.
    border: bool,
    /// CPU cycles executed since power-on: the clock that time-stamps the MIC output's edges.
    total_cycles: u64,
    /// The file on the attached tape, kept so the fast-load trap can place it in RAM without playing the pulses.
    tape_file: Option<tape::Recorded>,
    /// Whether that trap may engage (`set_fast_tape_load`). Off by default: the ROM reads the real signal.
    fast_tape_load: bool,
}

/// Where the ROM's `LOAD` starts reading the tape (the `CALL` that follows the name check; `LOAD` itself is at
/// `0x0340`) and where `SAVE` begins, both verified against the real ROM's code. The machine presses Play when
/// execution reaches the first, and starts recording the MIC output at the second -- like the user pressing the
/// recorder's keys when the computer asks. The opcode under each is checked (`CALL`) so a custom ROM that happens to
/// use the address for something else is left alone.
const LOAD_ENTRY: u16 = 0x0347;
const SAVE_ENTRY: u16 = 0x02F6;
const CALL_OPCODE: u8 = 0xCD;
/// The first instruction of the ROM's data loop (`INC (IY+0x15)`, then `LD HL,0x4009` and the byte loop), reached once the
/// name on the tape has matched the one asked for.
const LOAD_DATA_ENTRY: u16 = 0x0375;
/// Where the ROM goes when the data loop has read up to `E_LINE`: the tail of the `LOAD` (display/SLOW-mode fix-up),
/// which pops no further return address -- the one the loop's own `CALL` pushed is discarded at `0x0206`.
const LOAD_DONE: u16 = 0x0207;
/// Where a file's data is stored.
const FILE_ORG: u16 = 0x4009;

impl Zx81 {
    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.bus.write_log
    }

    /// The video and tape circuit's state, for the debugger's dumps.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>); 1] {
        let (nmi_running, mic) = self.bus.debug_state();
        [(
            "ula",
            vec![
                ("nmi_generator", nmi_running.into()),
                ("nmi_cycles", self.beam.clock().into()),
                ("mic", mic.into()),
            ],
        )]
    }

    /// `rom` is the real ZX81 ROM image (8K), supplied externally -- it's
    /// copyrighted and not bundled with this repo. `region` selects the
    /// market variant's clock/frame rate (see `Machine::clock_hz`/
    /// `frame_hz` below).
    pub fn new(rom: Vec<u8>, region: Region) -> Self {
        Self::build(rom, region, 1, Model::Zx81)
    }

    /// Like `new`, with `ram_kb` K of RAM installed: one of `RAM_KB_CHOICES`.
    pub fn with_ram_kb(rom: Vec<u8>, region: Region, ram_kb: usize) -> Result<Self, String> {
        if !RAM_KB_CHOICES.contains(&ram_kb) {
            return Err(format!(
                "unsupported ZX81 RAM size {ram_kb}K (choose one of {RAM_KB_CHOICES:?})"
            ));
        }
        Ok(Self::build(rom, region, ram_kb, Model::Zx81))
    }

    /// A ZX80 with its 4K ROM.
    pub fn zx80(rom: Vec<u8>, region: Region, ram_kb: usize) -> Result<Self, String> {
        if !ZX80_RAM_KB_CHOICES.contains(&ram_kb) {
            return Err(format!(
                "unsupported ZX80 RAM size {ram_kb}K (choose one of {ZX80_RAM_KB_CHOICES:?})"
            ));
        }
        Ok(Self::build(rom, region, ram_kb, Model::Zx80))
    }

    fn tape_entries(&self) -> &'static TapeEntries {
        match self.model {
            Model::Zx80 => &ZX80_TAPE,
            Model::Zx81 => &ZX81_TAPE,
        }
    }

    fn build(rom: Vec<u8>, region: Region, ram_kb: usize, model: Model) -> Self {
        Self {
            cpu: Cpu::new(),
            bus: Zx81Bus::new(rom, ram_kb, model == Model::Zx81),
            model,
            region,
            beam: beam::Beam::default(),
            nmi_waits: false,
            display: Display::Beam,
            border: true,
            total_cycles: 0,
            tape_file: None,
            fast_tape_load: false,
        }
        .with_region_bits()
    }

    /// The machine's 50/60 Hz bit (port `0xFE` bit 6) follows its region.
    fn with_region_bits(mut self) -> Self {
        self.bus.set_refresh_50hz(self.region == Region::Pal);
        self
    }

    /// Installs a tape for `LOAD`, replacing any other. It starts playing when the ROM's `LOAD` asks for it.
    pub fn load_tape(&mut self, tape: zx_tape::Tape) {
        self.bus.load_tape(tape);
    }

    /// Installs the tape a real `SAVE` of `data` under `name` would make, and remembers the file for the fast-load
    /// trap (`set_fast_tape_load`).
    pub fn load_tape_file(&mut self, name: &[u8], data: &[u8]) {
        self.bus.load_tape(tape::encode(name, data));
        self.tape_file = Some(tape::Recorded {
            name: name.to_vec(),
            data: data.to_vec(),
        });
    }

    pub fn eject_tape(&mut self) {
        self.bus.eject_tape();
        self.tape_file = None;
    }

    /// Lets `LOAD` take the data of an attached tape file straight into RAM instead of reading every pulse (a 16K
    /// program is minutes of signal at the real 307 bit/s). The ROM still plays the leader and matches the name from the
    /// real signal; only the data bytes are skipped. Off by default.
    pub fn set_fast_tape_load(&mut self, on: bool) {
        self.fast_tape_load = on;
    }

    /// The trap: at the ROM's data loop, with the tape file at hand, store the file at 0x4009 (as many bytes as the file's
    /// own `E_LINE` says, which is where the ROM's loop would stop), finish the way the loop does and rewind the "tape".
    fn try_fast_tape_load(&mut self) {
        let entries = self.tape_entries();
        let (entry, opcode) = entries.data;
        if !self.fast_tape_load
            || self.cpu.pc != entry
            || [self.bus.peek(entry), self.bus.peek(entry + 1)] != opcode
        {
            return;
        }
        let Some(file) = &self.tape_file else {
            return;
        };
        let data = &file.data;
        let e_line = match data.get(entries.e_line..entries.e_line + 2) {
            Some(&[lo, hi]) => u16::from_le_bytes([lo, hi]),
            _ => return,
        };
        let Some(len) = e_line.checked_sub(entries.org).map(usize::from) else {
            return;
        };
        // Only when the whole file fits the installed RAM and the tape holds all of it.
        if len == 0
            || len > data.len()
            || usize::from(entries.org) + len > usize::from(self.bus.ram_end()) + 1
        {
            return;
        }
        let bytes = data[..len].to_vec();
        self.bus.load(entries.org, &bytes);
        self.cpu.pc = entries.done;
        self.bus.eject_tape();
        self.tape_file = None;
    }

    /// The file the last `SAVE` put on the MIC output (name and data), read back from the recorded pulses;
    /// `None` when no complete file was recorded.
    pub fn recorded_tape_file(&self) -> Option<tape::Recorded> {
        tape::decode(self.bus.mic_edges(), self.model == Model::Zx81)
    }

    pub fn set_display(&mut self, display: Display) {
        self.display = display;
    }

    /// See the `border` field's doc comment.
    pub fn set_border(&mut self, enabled: bool) {
        self.border = enabled;
    }
    /// Sets one CPU register by name (`PC`, `AF`, `BC`, `DE`, `HL`, `IX`,
    /// `IY`, `SP`, `I`, `R`, `IM`, `IFF1`, `IFF2`, shadow pairs, and
    /// 8-bit aliases). Names are case-insensitive.
    pub fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.cpu.set_register(name, value)
    }

    /// Performs an `OUT (port),value` on the I/O bus between instructions
    /// (the debugger's `write-port`), decoded exactly like a CPU `OUT` --
    /// including the ZX81's own side effects (an `OUT` to the NMI-generator
    /// ports switches the display's NMI source on or off).
    pub fn write_port(&mut self, port: u16, value: u8) {
        use machine::Bus;
        self.bus.write_io(port, value);
    }

    /// Presses a key, holding it down until `release_key` is called.
    pub fn press_key(&mut self, key: Zx81Key) {
        self.bus.press_key(key);
    }

    /// Releases a previously pressed key. Releasing an already-released key
    /// is a no-op.
    pub fn release_key(&mut self, key: Zx81Key) {
        self.bus.release_key(key);
    }

    /// Installs a parsed `.p`/`.p81` snapshot (`zx81_snapshot::parse_p`/
    /// `parse_p81`). Unlike `.z80` (see `zx_spectrum::ZxSpectrum::
    /// load_snapshot`), neither ZX81 file format encodes any register
    /// state -- they're a raw memory dump only, always meant to be loaded
    /// starting at `0x4009`. Real ZX81 hardware synthesizes a fixed
    /// register/system-variable state around that dump so `BASIC` can
    /// resume cleanly, derived from `RAMTOP`; the constants below (the
    /// 9-byte system-variable header, the 4-byte stack patch, and every
    /// register value) are taken from ZEsarUX's `new_load_zx81_set_common_
    /// registers` (`src/snap/snap_zx8081.c`,
    /// <https://github.com/chernandezba/zesarux>, GPLv3, Cesar Hernandez
    /// Bano -- see `CREDITS.md`), with `RAMTOP` at the top of this
    /// machine's own RAM (`0x43FF` for the stock 1K, `0x7FFF` with a 16K pack).
    ///
    /// Real `.p`/`.p81` files are routinely several KB (a `BASIC` program
    /// plus variables plus workspace, saved from a machine with a 16K+
    /// rampack): load one into a machine built with a matching `ram_kb`,
    /// or it is truncated at the end of the installed RAM.
    pub fn load_p_snapshot(&mut self, snapshot: zx81_snapshot::Snapshot) {
        let ramtop = self.bus.ram_end();
        let sp_value = ramtop - 3;
        let ramtop_plus_one = ramtop.wrapping_add(1);

        self.bus.load(0x4009, &snapshot.data);

        let [sp_lo, sp_hi] = sp_value.to_le_bytes();
        let [top_lo, top_hi] = ramtop_plus_one.to_le_bytes();
        self.bus.load(
            0x4000,
            &[0xFF, 0x80, sp_lo, sp_hi, top_lo, top_hi, 0x00, 0xFE, 0xFF],
        );
        self.bus.load(sp_value, &[0x76, 0x06, 0x00, 0x3E]);

        self.cpu = Cpu::new();
        self.cpu.af = 0x0B85;
        self.cpu.bc = 0x00FF;
        self.cpu.de = 0x4399;
        self.cpu.hl = 0xC399;
        self.cpu.af_ = 0xE2A1;
        self.cpu.bc_ = 0x8102;
        self.cpu.de_ = 0x002B;
        self.cpu.hl_ = 0x0000;
        self.cpu.i = 0x1E;
        self.cpu.iff1 = false;
        self.cpu.iff2 = false;
        self.cpu.r = 0xDD;
        self.cpu.ix = 0x0281;
        self.cpu.iy = 0x4000;
        self.cpu.sp = sp_value;
        self.cpu.pc = 0x0207;

        // Real hardware is always mid-SLOW (NMI generator running) by the
        // time a program has loaded and is sitting in BASIC.
        self.bus.set_nmi_generator_running(true);
        self.beam = beam::Beam::default();
    }

    /// Puts a ZX80 `.o` file (the memory from `0x4000` up to `E_LINE`) in place, with the registers as the ROM's start-up
    /// leaves them, and goes on where its `LOAD` ends.
    pub fn load_o(&mut self, program: &zx81_snapshot::Zx80Program) -> Result<(), String> {
        let ram = usize::from(self.bus.ram_end() - ZX80_TAPE.org) + 1;
        if program.data.len() + ZX80_WORK_SPACE > ram {
            return Err(format!(
                "the program needs more than the {}K of RAM installed (--ram-kb 16)",
                ram / 1024
            ));
        }
        self.bus.load(ZX80_TAPE.org, &program.data);
        self.cpu = Cpu::new();
        self.cpu.i = 0x0E;
        self.cpu.im = 1;
        self.cpu.iy = ZX80_TAPE.org;
        self.cpu.sp = self.bus.ram_end().wrapping_add(1).wrapping_sub(2);
        self.bus.load(self.cpu.sp, &[0, 0x3F]);
        self.cpu.pc = ZX80_TAPE.done;
        self.beam = beam::Beam::default();
        Ok(())
    }

    /// A ZX80's program as an `.o` file.
    pub fn save_o(&self) -> Result<Vec<u8>, String> {
        let e_line = u16::from_le_bytes([self.bus.peek(0x400A), self.bus.peek(0x400B)]);
        if e_line <= 0x4028 || e_line > self.bus.ram_end() {
            return Err(format!(
                "cannot save an .o: E_LINE is 0x{e_line:04X} (the ROM has not set up the system variables)"
            ));
        }
        Ok((ZX80_TAPE.org..e_line).map(|a| self.bus.peek(a)).collect())
    }

    /// The machine as a `.p`/`.81` file: memory from `0x4009` up to `E_LINE`-1
    /// (`E_LINE` is the word at `0x4014`), exactly what the ROM's `SAVE` writes.
    /// Fails when `E_LINE` does not point into the installed RAM, i.e. the
    /// system variables are not set up (before the ROM has run).
    pub fn save_p_snapshot(&self) -> Result<zx81_snapshot::Snapshot, String> {
        const E_LINE: u16 = 0x4014;
        const START: u16 = 0x4009;
        let e_line = u16::from_le_bytes([
            self.read_memory(E_LINE.into()),
            self.read_memory((E_LINE + 1).into()),
        ]);
        let ram_end = self.bus.ram_end();
        if e_line <= START || e_line > ram_end {
            return Err(format!(
                "cannot save a .p: E_LINE is 0x{e_line:04X}, outside 0x{START:04X}-0x{ram_end:04X} \
                 (the ROM has not set up the system variables)"
            ));
        }
        Ok(zx81_snapshot::Snapshot {
            program_name_raw: None,
            data: (START..e_line)
                .map(|a| self.read_memory(a.into()))
                .collect(),
        })
    }

    pub(crate) fn save_state(&self) -> save_state::SaveState {
        save_state::SaveState {
            cpu: self.cpu,
            ram: self.bus.flat_ram(),
            keyboard: self.bus.keyboard(),
            nmi_generator_running: self.bus.nmi_generator_running(),
            nmi_cycles: self.beam.clock(),
            border: self.border,
            total_cycles: self.total_cycles,
            mic: self.bus.mic(),
            tape: self.bus.tape_position(),
        }
    }

    pub(crate) fn load_state(&mut self, state: save_state::SaveState) {
        self.cpu = state.cpu;
        self.bus.load(self.bus.ram_start(), &state.ram);
        self.bus.set_keyboard(state.keyboard);
        self.bus
            .set_nmi_generator_running(state.nmi_generator_running);
        self.border = state.border;
        self.total_cycles = state.total_cycles;
        self.bus.restore_mic(state.mic);
        if let Some(position) = state.tape {
            self.bus.restore_tape_position(position);
        }
    }
}

impl Machine for Zx81 {
    fn clock_hz(&self) -> u64 {
        match self.region {
            Region::Pal => 3_250_000,
            // Placeholder: real NTSC ZX81 / Timex Sinclair 1000 crystal not
            // yet verified against a hardware reference -- tracked as an
            // open question in the design spec.
            Region::Ntsc | Region::Japan => 3_250_000,
        }
    }

    fn frame_hz(&self) -> u64 {
        match self.region {
            Region::Pal => 50,
            Region::Ntsc | Region::Japan => 60,
        }
    }

    /// One TV frame of 207-T-state lines exactly (see `PAL_FRAME_LINES`).
    fn frame_rate(&self) -> machine::FrameRate {
        let lines = match self.region {
            Region::Pal => PAL_FRAME_LINES,
            Region::Ntsc | Region::Japan => NTSC_FRAME_LINES,
        };
        machine::FrameRate {
            num: u32::try_from(self.clock_hz()).unwrap_or(u32::MAX),
            den: lines * NMI_PERIOD_TSTATES,
        }
    }

    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> RunStats {
        Clock::new(self.frame_hz()).run(self, running)
    }

    /// Times real NMIs off the generator's rate (see `NMI_PERIOD_TSTATES`
    /// and the struct's own doc comment) in addition to stepping the CPU --
    /// this lives here rather than going through `Machine::request_interrupt`
    /// (called once per `frame_hz()` tick by `Clock::run`/the Bevy GUI loop)
    /// because the real NMI rate is far finer-grained than once a frame.
    fn step(&mut self) -> u32 {
        // The maskable interrupt is asserted while bit 6 of the refresh register is zero ("ZX80/ZX81 Video
        // Interrupts", <https://problemkaputt.de/zxdocs.htm>: INT is wired to A6 of the refresh address). The
        // ROM sets R before it runs a line of the display file so that the interrupt arrives when the line
        // has been drawn; the CPU accepts it only while its interrupts are enabled, as on hardware.
        if self.cpu.r & 0x40 == 0 {
            self.cpu.request_interrupt();
        }
        self.bus.set_now(self.total_cycles);
        self.try_fast_tape_load();
        let pc = self.cpu.pc;
        let entries = self.tape_entries();
        if (pc, self.bus.peek(pc)) == entries.load {
            self.bus.start_tape();
        } else if (pc, self.bus.peek(pc)) == entries.save {
            self.bus.begin_recording();
        }
        let ir = u16::from(self.cpu.i) << 8 | u16::from(self.cpu.r);
        let interrupts_on = self.cpu.iff1 && ir & 0x40 == 0;
        // The CPU waits for the end of the sync pulse before it answers an NMI, which puts the display routine in step with
        // the line to the cycle (D6).
        let mut cycles = 0;
        if std::mem::take(&mut self.nmi_waits) {
            cycles = beam::RETRACE.saturating_sub(self.beam.clock());
            self.beam.tick(cycles);
        }
        let taken = u32::from(self.cpu.step(&mut self.bus));
        if let Some(code) = self.bus.take_character() {
            self.beam.character(&self.bus, code, ir);
        }
        if interrupts_on && !self.cpu.iff1 {
            self.beam.interrupt();
        }
        let line_ended = self.beam.tick(taken);
        match self.bus.take_sync_edge() {
            Some(true) => self.beam.sync_on(),
            Some(false) => self.beam.sync_off(),
            None => {}
        }
        cycles += taken;
        self.total_cycles += u64::from(cycles);
        self.bus.tick_tape(cycles);
        if line_ended && self.bus.nmi_generator_running() {
            self.cpu.request_nmi();
            self.nmi_waits = true;
        }
        cycles
    }

    fn halted(&self) -> bool {
        self.cpu.halted
    }

    // No `request_interrupt` (maskable) override -- uses the `Machine`
    // trait's default no-op, because the ZX81 has no once-per-frame
    // interrupt: its INT comes from the refresh counter and is raised in
    // `step` (see there), and the NMI comes from the line generator. A
    // once-per-frame `INT` like the Spectrum's was tried and was wrong: it
    // landed in the middle of the ROM's line-counting code at `0x0038` at
    // moments the display routine never expects, corrupting the stack.

    fn registers(&self) -> Vec<(&'static str, u64)> {
        self.cpu.registers()
    }

    fn pc(&self) -> machine::Addr {
        u64::from(self.cpu.pc)
    }

    fn read_memory(&self, addr: machine::Addr) -> u8 {
        let addr = addr as u16;
        self.bus.peek(addr)
    }

    fn load(&mut self, addr: machine::Addr, bytes: &[u8]) -> usize {
        let addr = addr as u16;
        self.bus.load(addr, bytes)
    }

    fn set_pc(&mut self, addr: machine::Addr) {
        let addr = addr as u16;
        self.cpu.pc = addr;
    }

    fn reset(&mut self) {
        self.cpu = Cpu::new();
        self.beam = beam::Beam::default();
        self.nmi_waits = false;
    }

    fn render_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        Some(match self.display {
            Display::Memory => video::render_frame(&self.bus, self.border),
            Display::Beam => self.beam.render(
                self.model,
                self.region == Region::Pal,
                if self.border {
                    video::BORDER_PX as usize
                } else {
                    0
                },
            ),
        })
    }

    fn set_port_watches(&mut self, watches: Vec<machine::PortWatch>) -> bool {
        self.bus.port_watch.set_watches(watches);
        true
    }

    fn take_port_hit(&mut self) -> Option<machine::PortHit> {
        self.bus.port_watch.take_hit()
    }

    fn save_state(&self) -> Vec<u8> {
        // The beam follows as a second value, so that a state from before it still loads.
        let config = bincode::config::standard();
        let mut bytes = bincode::serde::encode_to_vec(self.save_state(), config)
            .expect("SaveState has no types bincode can fail to encode");
        bytes.extend(
            bincode::serde::encode_to_vec((&self.beam, self.nmi_waits), config)
                .expect("Beam has no types bincode can fail to encode"),
        );
        bytes
    }

    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let config = bincode::config::standard();
        let (state, used): (save_state::SaveState, usize) =
            bincode::serde::decode_from_slice(bytes, config)
                .map_err(|e| format!("failed to decode save state: {e}"))?;
        let (beam, nmi_waits) = if used == bytes.len() {
            (beam::Beam::default(), false)
        } else {
            let ((beam, waits), _): ((beam::Beam, bool), usize) =
                bincode::serde::decode_from_slice(&bytes[used..], config)
                    .map_err(|e| format!("failed to decode the state's picture: {e}"))?;
            if !beam.is_valid() {
                return Err("the state holds an impossible picture".to_string());
            }
            (beam, waits)
        };
        self.load_state(state);
        self.beam = beam;
        self.nmi_waits = nmi_waits;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "debug")]
    fn port_watches_latch_the_cpus_own_out() {
        use machine::{PortHit, PortWatch};
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        // LD A,0 ; OUT (0xFE),A ; HALT
        zx81.load(RAM_BASE.into(), &[0x3E, 0x00, 0xD3, 0xFE, 0x76]);
        zx81.set_pc(RAM_BASE.into());
        assert!(zx81.set_port_watches(vec![PortWatch {
            port: 0x00FE,
            mask: 0x00FF,
            on_read: true,
            on_write: true,
        }]));
        zx81.step();
        assert_eq!(zx81.take_port_hit(), None);
        zx81.step();
        assert_eq!(
            zx81.take_port_hit(),
            Some(PortHit {
                port: 0x00FE,
                value: 0,
                write: true
            })
        );
    }

    #[cfg(feature = "debug")]
    fn write_port_is_decoded_like_a_cpu_out() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        assert!(!zx81.bus.nmi_generator_running());
        // The ROM's own ports: OUT (0xFE) starts the NMI generator, OUT (0xFD)
        // stops it.
        zx81.write_port(0x00FE, 0);
        assert!(zx81.bus.nmi_generator_running());
        zx81.write_port(0x00FD, 0);
        assert!(!zx81.bus.nmi_generator_running());
    }
    /// Merged (every check kept): `port_watches_latch_the_cpus_own_out`, `write_port_is_decoded_like_a_cpu_out`.
    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn port_watch_cases() {
        port_watches_latch_the_cpus_own_out();
        write_port_is_decoded_like_a_cpu_out();
    }

    /// INT is asserted while bit 6 of R is zero ("ZX80/ZX81 Video Interrupts",
    /// <https://problemkaputt.de/zxdocs.htm>); the CPU takes it only with interrupts enabled.
    #[test]
    fn the_maskable_interrupt_follows_bit_6_of_r() {
        let run = |r: u64, iff1: u64| {
            let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
            zx81.load(RAM_BASE.into(), &[0x00; 8]);
            zx81.set_pc(RAM_BASE.into());
            zx81.set_register("IM", 1).unwrap();
            zx81.set_register("IFF1", iff1).unwrap();
            zx81.set_register("R", r).unwrap();
            zx81.step();
            pc_of(&zx81)
        };
        assert_eq!(run(0x00, 1), 0x0038, "bit 6 clear, interrupts on: RST 38h");
        assert_eq!(run(0x40, 1), RAM_BASE as u64 + 1, "bit 6 set: no interrupt");
        assert_eq!(
            run(0x00, 0),
            RAM_BASE as u64 + 1,
            "interrupts off: not taken"
        );
    }

    fn pc_of(zx81: &Zx81) -> u64 {
        zx81.registers()
            .into_iter()
            .find(|(name, _)| *name == "PC")
            .unwrap()
            .1
    }

    fn nmi_does_not_fire_while_generator_is_stopped() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        zx81.load(RAM_BASE.into(), &[0x00; 100]); // 100 NOPs
        zx81.set_pc(RAM_BASE.into());

        for _ in 0..100 {
            zx81.step();
        }

        // Plain sequential execution the whole way -- no NMI ever
        // redirected PC to 0x0066.
        assert_eq!(pc_of(&zx81), RAM_BASE as u64 + 100);
    }

    fn nmi_fires_after_enough_cycles_once_generator_is_started() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        // OUT (0xFE),A starts the generator (real ROM's own opcode), then
        // enough NOPs to cross NMI_PERIOD_TSTATES (207).
        let mut program = vec![0xD3, 0xFE];
        program.extend(std::iter::repeat_n(0x00u8, 100));
        zx81.load(RAM_BASE.into(), &program);
        zx81.set_pc(RAM_BASE.into());

        let fired = (0..60).any(|_| {
            zx81.step();
            pc_of(&zx81) == 0x0066
        });

        assert!(fired, "NMI should have fired and vectored to 0x0066");
        // NMI pushed a 2-byte return address -- SP (default 0) wrapped
        // down by 2.
        assert_eq!(
            zx81.registers()
                .into_iter()
                .find(|(name, _)| *name == "SP")
                .unwrap()
                .1,
            0xFFFE
        );
    }
    /// Merged (every check kept): `nmi_does_not_fire_while_generator_is_stopped`, `nmi_fires_after_enough_cycles_once_generator_is_started`.
    #[test]
    fn nmi_generator_timing() {
        nmi_does_not_fire_while_generator_is_stopped();
        nmi_fires_after_enough_cycles_once_generator_is_started();
    }

    fn black_dots(zx81: &Zx81) -> Vec<(usize, usize)> {
        let (width, _, rgb) = zx81.beam.render(Model::Zx81, true, 32);
        (0..rgb.len() / 3)
            .filter(|i| rgb[i * 3] == 0)
            .map(|i| (i % width as usize, i / width as usize))
            .collect()
    }

    /// The CPU answers the generator's pulse at the same place of the line whatever it was doing in its `HALT` (D6), so a
    /// picture stands still; and it stays halted for the whole line.
    #[test]
    fn an_nmi_out_of_a_halt_comes_in_step_with_the_line() {
        for nops in 0..8u8 {
            let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
            // OUT (FE),A; INC BC (6 T-states) and NOPs to shift the phase; HALT; and after the NMI's RETN another.
            let mut program = vec![0xD3, 0xFE];
            program.extend(std::iter::repeat_n(0x03, nops.into()));
            program.extend([0x76, 0x18, 0xFD]);
            zx81.load(RAM_BASE.into(), &program);
            zx81.set_pc(RAM_BASE.into());
            for _ in 0..5 {
                let mut line = 0;
                while pc_of(&zx81) != 0x66 {
                    line += zx81.step();
                    assert!(line < 2 * beam::LINE, "no NMI came");
                }
                assert_eq!(zx81.beam.clock(), beam::RETRACE + 11, "{nops} NOPs");
                zx81.set_pc((RAM_BASE as usize + 2 + usize::from(nops)) as u64);
            }
        }
    }

    /// Two lines of the same byte with its pattern changed in between: the picture has both, which a decoder of the memory at
    /// the end of the frame cannot show. The pattern comes from RAM by the refresh address, the "true hi-res" way (D4).
    #[test]
    fn a_change_between_two_lines_shows_from_the_second_on() {
        let mut zx81 = Zx81::with_ram_kb(vec![0; ROM_SIZE], Region::Pal, 16).unwrap();
        let at_first_line = |zx81: &mut Zx81, line: u32, pattern: u8| {
            zx81.load(0x5000, &[pattern; 256]);
            zx81.beam.tick(line);
            zx81.beam.tick(71);
            zx81.cpu.i = 0x50;
            zx81.cpu.r = 0x40;
            zx81.set_pc(0xC100);
            zx81.step();
            let clock = zx81.beam.clock();
            zx81.beam.tick(beam::LINE - clock);
        };
        zx81.load(0x4100, &[0x00, 0x80]);
        zx81.beam.sync_on();
        zx81.beam.tick(5 * beam::LINE);
        zx81.beam.sync_off();
        at_first_line(&mut zx81, 56 * beam::LINE, 0x80);
        at_first_line(&mut zx81, 0, 0x01);
        zx81.beam.tick(230 * beam::LINE);
        zx81.beam.sync_on();
        zx81.beam.tick(5 * beam::LINE);
        zx81.beam.sync_off();
        assert_eq!(black_dots(&zx81), [(32, 32), (39, 33)]);
    }

    /// The real ROMs, when `RC_ROMS` says where they are: with the standard display, what the beam draws is what the display
    /// file holds, on both machines and at both rates.
    #[test]
    fn the_beam_draws_the_standard_display_as_the_decoder_does() {
        let Ok(roms) = std::env::var("RC_ROMS") else {
            return;
        };
        for (file, model) in [("zx81.rom", Model::Zx81), ("zx80.rom", Model::Zx80)] {
            let Ok(rom) = std::fs::read(format!("{roms}/sinclair/roms/zx81/{file}")) else {
                continue;
            };
            for region in [Region::Pal, Region::Ntsc] {
                let mut zx81 = Zx81::build(rom.clone(), region, 16, model);
                let run = |zx81: &mut Zx81, tstates: u64| {
                    let end = zx81.total_cycles + tstates;
                    while zx81.total_cycles < end {
                        zx81.step();
                    }
                };
                run(&mut zx81, 3_250_000 * 6);
                let start = u16::from_le_bytes([zx81.bus.peek(0x400C), zx81.bus.peek(0x400D)]) + 1;
                for i in 0..792u16 {
                    let code = (i * 11) as u8;
                    // The ZX80's display file is as short as its text, so its own message stays.
                    if model == Model::Zx81 && zx81.bus.peek(start + i) != 0x76 {
                        zx81.load((start + i).into(), &[code & 0x3F | (code & 0x40) << 1]);
                    }
                }
                run(&mut zx81, 200_000);
                let beam = zx81.render_frame().unwrap();
                zx81.set_display(Display::Memory);
                assert!(beam == zx81.render_frame().unwrap(), "{model:?} {region:?}");
            }
        }
    }

    #[test]
    fn load_p_snapshot_installs_data_registers_and_starts_nmi_generator() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        let snapshot = zx81_snapshot::Snapshot {
            program_name_raw: None,
            data: vec![0xAA, 0xBB],
        };

        zx81.load_p_snapshot(snapshot);

        assert_eq!(zx81.read_memory(0x4009), 0xAA);
        assert_eq!(zx81.read_memory(0x400A), 0xBB);
        assert_eq!(pc_of(&zx81), 0x0207);
        assert_eq!(
            zx81.registers()
                .into_iter()
                .find(|(n, _)| *n == "SP")
                .unwrap()
                .1,
            0x43FC
        );
        assert!(zx81.bus.nmi_generator_running());
    }

    #[test]
    fn save_p_snapshot_returns_memory_from_0x4009_to_e_line() {
        // A file whose E_LINE (system variable at 0x4014 = file offset 11) is 0x4090.
        let mut data = vec![0x11u8; 0x4090 - 0x4009];
        data[11..13].copy_from_slice(&0x4090u16.to_le_bytes());
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        zx81.load_p_snapshot(zx81_snapshot::Snapshot {
            program_name_raw: None,
            data: data.clone(),
        });

        let saved = zx81.save_p_snapshot().unwrap();

        assert_eq!(saved.data, data);
        assert_eq!(saved.program_name_raw, None);
    }

    #[test]
    fn save_p_snapshot_refuses_a_machine_whose_system_variables_are_unset() {
        let zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        assert!(zx81.save_p_snapshot().unwrap_err().contains("E_LINE"));
    }

    /// A ROM with just the data loop's first instruction where the trap looks for it.
    fn rom_with_load_data_entry() -> Vec<u8> {
        let mut rom = vec![0; ROM_SIZE];
        rom[usize::from(LOAD_DATA_ENTRY)..usize::from(LOAD_DATA_ENTRY) + 3]
            .copy_from_slice(&[0xFD, 0x34, 0x15]);
        rom
    }

    /// A file of `len` bytes whose own `E_LINE` (offset 11) says so.
    fn tape_file(len: usize) -> Vec<u8> {
        let mut data: Vec<u8> = (0..len).map(|i| (i * 5 + 1) as u8).collect();
        data[11..13].copy_from_slice(&(0x4009 + len as u16).to_le_bytes());
        data
    }

    fn the_fast_load_trap_stores_the_file_and_jumps_to_the_loads_tail() {
        let mut zx81 = Zx81::with_ram_kb(rom_with_load_data_entry(), Region::Pal, 16).unwrap();
        let data = tape_file(300);
        zx81.load_tape_file(&[0x26 | 0x80], &data);
        zx81.set_fast_tape_load(true);
        zx81.set_pc(LOAD_DATA_ENTRY.into());

        zx81.step();

        for (i, byte) in data.iter().enumerate() {
            assert_eq!(
                zx81.read_memory((0x4009 + i as u16).into()),
                *byte,
                "byte {i}"
            );
        }
        // The stub ROM has a NOP at the tail, so the step ran it and moved on.
        assert_eq!(pc_of(&zx81), u64::from(LOAD_DONE + 1));
        // The "tape" is consumed: a second pass through the loop does nothing.
        zx81.load(0x4009, &[0; 4]);
        zx81.set_pc(LOAD_DATA_ENTRY.into());
        zx81.step();
        assert_eq!(zx81.read_memory(0x4009), 0);
    }

    fn the_fast_load_trap_stays_out_when_off_or_when_the_file_does_not_fit() {
        let off = |fast: bool, ram_kb: usize, len: usize| {
            let mut zx81 =
                Zx81::with_ram_kb(rom_with_load_data_entry(), Region::Pal, ram_kb).unwrap();
            zx81.load_tape_file(&[0x26 | 0x80], &tape_file(len));
            zx81.set_fast_tape_load(fast);
            zx81.set_pc(LOAD_DATA_ENTRY.into());
            zx81.step();
            zx81.read_memory(0x4009)
        };
        assert_eq!(off(false, 16, 300), 0, "off by default");
        assert_eq!(
            off(true, 1, 3000),
            0,
            "3000 bytes do not fit the 1K machine"
        );
        assert_ne!(off(true, 16, 3000), 0, "but they fit a 16K pack");
    }
    /// Merged (every check kept): `the_fast_load_trap_stores_the_file_and_jumps_to_the_loads_tail`, `the_fast_load_trap_stays_out_when_off_or_when_the_file_does_not_fit`.
    #[test]
    fn fast_load_trap() {
        the_fast_load_trap_stores_the_file_and_jumps_to_the_loads_tail();
        the_fast_load_trap_stays_out_when_off_or_when_the_file_does_not_fit();
    }

    #[test]
    fn a_save_state_puts_the_tape_back_where_it_was() {
        let file = tape_file(200);
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        zx81.load_tape_file(&[0x26 | 0x80], &file);
        zx81.bus.start_tape();
        zx81.bus.tick_tape(500_000);
        let position = zx81.bus.tape_position().unwrap();
        let bytes = Machine::save_state(&zx81);

        let mut restored = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        restored.load_tape_file(&[0x26 | 0x80], &file);
        Machine::load_state(&mut restored, &bytes).unwrap();

        let encode = |p: &zx_tape::TapePosition| {
            bincode::serde::encode_to_vec(p, bincode::config::standard()).unwrap()
        };
        assert_eq!(
            encode(&restored.bus.tape_position().unwrap()),
            encode(&position)
        );
    }

    #[test]
    fn save_state_then_load_state_round_trips_state() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        zx81.load(RAM_BASE.into(), &[0x11, 0x22, 0x33]);
        zx81.set_pc(0x4010);
        zx81.press_key(Zx81Key::Q);
        zx81.bus.set_nmi_generator_running(true);

        let bytes = Machine::save_state(&zx81);
        let mut restored = Zx81::new(vec![0; ROM_SIZE], Region::Pal);
        Machine::load_state(&mut restored, &bytes).unwrap();

        assert_eq!(restored.registers(), zx81.registers());
        assert_eq!(restored.read_memory(RAM_BASE.into()), 0x11);
        assert!(restored.bus.nmi_generator_running());
        assert_eq!(scan_row(&mut restored, 0b1111_1011), 0b0111_1110);
    }

    #[test]
    fn load_state_rejects_garbage_bytes() {
        let mut zx81 = Zx81::new(vec![0; ROM_SIZE], Region::Pal);

        assert!(Machine::load_state(&mut zx81, &[0xFF; 4]).is_err());
    }

    /// Runs `LD A,<row_mask>` / `IN A,(0xFE)` / `HALT` through the real CPU
    /// and returns the resulting `A` register -- the same path the ROM's
    /// own keyboard scan uses, so this exercises `Zx81Bus::read_io` and
    /// `KeyboardMatrix` together rather than testing either in isolation.
    fn scan_row(zx81: &mut Zx81, row_mask: u8) -> u8 {
        zx81.load(RAM_BASE.into(), &[0x3E, row_mask, 0xDB, 0xFE, 0x76]);
        zx81.set_pc(RAM_BASE.into());
        zx81.run(&mut |m| !m.halted());
        (zx81.registers()[0].1 >> 8) as u8
    }
}
