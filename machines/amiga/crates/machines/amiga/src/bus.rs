//! The 68000's bus: memory map, overlay, CIAs, custom registers (facts G1-G12).

use crate::autoconfig::Zorro2Ram;
use crate::config::{Config, Model};
use agnus::{Beam, Bitplane, Copper, Dmacon};
use cia_8520::Cia;
use denise::Denise;
use m68k::{Bus as M68kBus, BusFault, FunctionCode, IackResponse, Size};
use paula::Interrupts;

const CHIP_WINDOW: u32 = 0x20_0000;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 9] = [
    "plane1", "plane2", "plane3", "plane4", "plane5", "plane6", "plane7", "plane8", "sprites",
];

/// The machine's memory and devices as the 68000 sees them.
/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 4] = ["custom", "cia-a", "cia-b", "akiko"];
#[cfg(feature = "debug")]
pub(crate) const LOG_CUSTOM: u8 = 0;
#[cfg(feature = "debug")]
const LOG_CIA_A: u8 = 1;
#[cfg(feature = "debug")]
const LOG_CIA_B: u8 = 2;
#[cfg(feature = "debug")]
const LOG_AKIKO: u8 = 3;

#[derive(Clone)]
pub struct Bus {
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
    pub(crate) model: Model,
    /// `Execution::Fast` (fact Z1).
    pub(crate) fast_mode: bool,
    /// The A1200's Gayle: the position in its identification byte (fact X15).
    pub(crate) gayle_id_pos: u8,
    pub(crate) rom: Vec<u8>,
    /// The CD32's own parts.
    pub(crate) cd32: Option<Box<crate::cd32::Cd32>>,
    pub(crate) chip: Vec<u8>,
    pub(crate) slow: Vec<u8>,
    pub(crate) fast: Vec<u8>,
    pub(crate) zorro: Zorro2Ram,
    pub(crate) cia_a: Cia,
    pub(crate) cia_b: Cia,
    pub(crate) ints: Interrupts,
    pub(crate) drives: crate::drive::Drives,
    pub(crate) beam: Beam,
    pub(crate) copper: Copper,
    pub(crate) blitter: crate::blitter::Blitter,
    /// Colour clocks since reset, and the one at which the running blit ends.
    pub(crate) cc_total: u64,
    pub(crate) blit_end: Option<u64>,
    pub(crate) bitplane: Bitplane,
    pub(crate) denise: Denise,
    pub(crate) sprite_dma: agnus::SpriteDma,
    pub(crate) audio: paula::audio::Audio,
    pub(crate) diskdma: crate::diskdma::DiskDma,
    pub(crate) uart: paula::serial::Uart,
    pub(crate) mixer: crate::mixer::Mixer,
    /// Registers that are only stored for now (audio, disk, serial, pot, blitter, sprites): the last word written, by word offset / 2 (facts R1-R3).
    pub(crate) shadow: [u16; 256],
    pub(crate) adkcon: u16,
    pub(crate) potgo: u16,
    pub(crate) keyboard: crate::keyboard::Keyboard,
    pub(crate) rtc: crate::rtc::Rtc,
    /// The controller ports: 0 is the mouse port, 1 the joystick port.
    pub(crate) ports: [crate::input::Port; 2],
    /// The raw raster: 4 hires pixels per colour clock, 227 colour clocks, 313 lines (0x00RRGGBB).
    pub(crate) raster: Vec<u32>,
    /// Colour clocks a line of the rasters holds: 227, more in a programmable screen mode (fact V25).
    pub(crate) raster_clocks: usize,
    /// The field before the one in `raster`, and whether the picture is interlaced (BPLCON0 LACE when the last field began; fact V9).
    pub(crate) raster_prev: Vec<u32>,
    /// Super-hires lines at twice the width, and which lines of the field (and of the one before) are in them. The rasters are empty
    /// until a program uses super-hires; none of this is saved.
    pub(crate) raster_shres: Vec<u32>,
    pub(crate) raster_shres_prev: Vec<u32>,
    pub(crate) shres_lines: Vec<bool>,
    pub(crate) shres_lines_prev: Vec<bool>,
    pub(crate) interlaced: bool,
    pub(crate) dmacon: Dmacon,
    /// Colour clocks DMA took, a bit each, for the line being run and the one before (`slot_line` picks the current one).
    pub(crate) slots: [[u64; 4]; 2],
    pub(crate) slot_line: u8,
    /// The E clock's phase at the start of the instruction, in 68EC020 clocks (set before each step, not saved).
    pub(crate) e_phase: u32,
    /// Machine time: 68000 clocks run, the E clock and colour clock remainders, and frames counted.
    pub(crate) clocks: u64,
    pub(crate) e_acc: u32,
    pub(crate) cc_acc: u32,
    pub(crate) frames: u64,
    /// 68000 only: clocks the running instruction has taken so far, and how many of them the chip side has already been advanced by.
    pub(crate) instr_clk: u32,
    pub(crate) instr_done: u32,
    /// The half 68000 clock the instructions before left over (68EC020).
    pub(crate) half: i32,
    /// Clocks the running instruction has waited for the chip bus (A500; the processor core does not know of them).
    pub(crate) stall: u32,
    /// Whether DMA used the colour clock run last.
    pub(crate) cc_taken: bool,
    /// Colour clocks the access being made has waited so far: after three a blit without priority gives one up.
    pub(crate) cpu_waited: u32,
    /// Whether a read of INTREQR brings the chip side up to the access first (the 68000 only: its clocks are known inside the instruction).
    pub(crate) catch_up: bool,
    /// The interrupt level the CPU takes at its next instruction boundary.
    pub(crate) ipl_seen: u8,
    /// The level to give the CPU at the end of this instruction when the instruction itself raised the request.
    pub(crate) ipl_hold: Option<u8>,
    /// The last word that crossed the data bus: what a read of an address no device answers returns (fact G9).
    last_word: u16,
    /// A report that stopped the machine (an access without a fact row).
    pub(crate) stop: Option<String>,
    /// Reads of unmapped addresses, for the diagnostic report (never silent).
    pub(crate) unmapped_reads: u64,
    pub(crate) unmapped_writes: u64,
    /// The program counter of the access that stopped the machine, for the report.
    pub(crate) pc_hint: u32,
    /// Development aid (never in the player): unknown custom registers are logged here instead of stopping the machine.
    pub trace_cia: bool,
    pub lax: Option<std::collections::BTreeMap<String, u64>>,
}

/// Everything of the bus that changes while the machine runs (the Kickstart image and the configuration are not in it).
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct BusState {
    gayle_id_pos: u8,
    chip: Vec<u8>,
    slow: Vec<u8>,
    fast: Vec<u8>,
    zorro: Zorro2Ram,
    cia_a: Cia,
    cia_b: Cia,
    ints: Interrupts,
    drives: crate::drive::Drives,
    beam: Beam,
    copper: Copper,
    blitter: crate::blitter::Blitter,
    pub(crate) cc_total: u64,
    blit_end: Option<u64>,
    bitplane: Bitplane,
    denise: Denise,
    sprite_dma: agnus::SpriteDma,
    audio: paula::audio::Audio,
    diskdma: crate::diskdma::DiskDma,
    uart: paula::serial::Uart,
    mixer: crate::mixer::Mixer,
    shadow: Vec<u16>,
    adkcon: u16,
    potgo: u16,
    keyboard: crate::keyboard::Keyboard,
    rtc: crate::rtc::Rtc,
    ports: [crate::input::Port; 2],
    raster: Vec<u32>,
    raster_prev: Vec<u32>,
    interlaced: bool,
    dmacon: Dmacon,
    slots: [[u64; 4]; 2],
    slot_line: u8,
    last_word: u16,
}

impl Bus {
    /// The line is the beam's, the cycle its colour clock.
    #[cfg(feature = "debug")]
    pub(crate) fn log_write(&mut self, chip: u8, address: u32, value: u32) {
        self.write_log.push(
            chip,
            self.beam.vpos(),
            Some(self.beam.hpos().into()),
            address,
            value,
        );
    }

    pub(crate) fn snapshot(&self) -> BusState {
        BusState {
            gayle_id_pos: self.gayle_id_pos,
            chip: self.chip.clone(),
            slow: self.slow.clone(),
            fast: self.fast.clone(),
            zorro: self.zorro.clone(),
            cia_a: self.cia_a.clone(),
            cia_b: self.cia_b.clone(),
            ints: self.ints.clone(),
            drives: self.drives.clone(),
            beam: self.beam.clone(),
            copper: self.copper.clone(),
            blitter: self.blitter.clone(),
            cc_total: self.cc_total,
            blit_end: self.blit_end,
            bitplane: self.bitplane.clone(),
            denise: self.denise.clone(),
            sprite_dma: self.sprite_dma.clone(),
            audio: self.audio.clone(),
            diskdma: self.diskdma.clone(),
            uart: self.uart.clone(),
            mixer: self.mixer.clone(),
            shadow: self.shadow.to_vec(),
            adkcon: self.adkcon,
            potgo: self.potgo,
            keyboard: self.keyboard.clone(),
            rtc: self.rtc.clone(),
            ports: self.ports,
            raster: self.raster.clone(),
            raster_prev: self.raster_prev.clone(),
            interlaced: self.interlaced,
            dmacon: self.dmacon.clone(),
            slots: self.slots,
            slot_line: self.slot_line,
            last_word: self.last_word,
        }
    }

    /// Puts a state read from outside in place of the running one. Nothing changes when it does not fit this machine.
    pub(crate) fn restore(&mut self, s: BusState) -> Result<(), String> {
        let size = |what: &str, got: usize, want: usize| {
            if got == want {
                Ok(())
            } else {
                Err(format!("{what} is {got} bytes, this machine has {want}"))
            }
        };
        size("chip RAM", s.chip.len(), self.chip.len())?;
        size("slow RAM", s.slow.len(), self.slow.len())?;
        size("fast RAM", s.fast.len(), self.fast.len())?;
        if s.shadow.len() != self.shadow.len() {
            return Err("the register file has the wrong size".into());
        }
        let (clocks, lines) = crate::custom::raster_size(self.model, &s.shadow);
        let pixels = clocks * 4 * lines;
        size("the picture", s.raster.len(), pixels)?;
        size("the previous field", s.raster_prev.len(), pixels)?;
        if s.zorro.size_kib() != self.zorro.size_kib() {
            return Err("the fast RAM board differs".into());
        }
        s.drives.validate()?;
        s.keyboard.validate()?;
        s.diskdma.validate()?;
        s.denise.validate()?;
        s.bitplane.validate()?;
        s.sprite_dma.validate()?;
        self.gayle_id_pos = s.gayle_id_pos;
        self.chip = s.chip;
        self.slow = s.slow;
        self.fast = s.fast;
        self.zorro = s.zorro;
        self.cia_a = s.cia_a;
        self.cia_b = s.cia_b;
        self.ints = s.ints;
        self.drives = s.drives;
        self.beam = s.beam;
        self.copper = s.copper;
        self.blitter = s.blitter;
        self.cc_total = s.cc_total;
        self.blit_end = s.blit_end;
        self.bitplane = s.bitplane;
        self.denise = s.denise;
        self.sprite_dma = s.sprite_dma;
        self.audio = s.audio;
        self.diskdma = s.diskdma;
        self.uart = s.uart;
        self.mixer = s.mixer;
        self.shadow.copy_from_slice(&s.shadow);
        self.adkcon = s.adkcon;
        self.potgo = s.potgo;
        self.keyboard = s.keyboard;
        self.rtc = s.rtc;
        self.ports = s.ports;
        self.raster = s.raster;
        self.raster_prev = s.raster_prev;
        self.interlaced = s.interlaced;
        // what the saved parts do not carry: the chips' generation and the timing BEAMCON0 chose
        self.raster_clocks = clocks;
        self.shres_lines = vec![false; lines];
        self.shres_lines_prev = vec![false; lines];
        self.raster_shres.clear();
        self.raster_shres_prev.clear();
        let ecs = self.model != Model::A500;
        self.bitplane.set_ecs(ecs);
        self.beam_registers();
        if self.model.is_aga() {
            let fmode = self.shadow[0x1FC / 2];
            self.bitplane.write_fmode(fmode);
            self.denise.write_fmode(fmode);
            self.sprite_dma
                .restore_scan(fmode, self.denise.sprite_positions());
        }
        self.dmacon = s.dmacon;
        self.slots = s.slots;
        self.slot_line = s.slot_line & 1;
        self.last_word = s.last_word;
        self.stop = None;
        Ok(())
    }
}

/// Where an address lands.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Rom(u32),
    Chip(u32),
    Slow(u32),
    Fast(u32),
    Cia,
    /// The RP5C01 clock `$DC0000-$DCFFFF` (facts I13-I17).
    Rtc(u32),
    Custom(u32),
    Autoconfig(u32),
    /// The A1200's Gayle window `$D80000-$DEFFFF` (observed in PUAE, probes p24 and p25).
    Gayle(u32),
    /// The CD32's Akiko (the offset in its 64 bytes) and extended ROM (facts AK1, AK12).
    Akiko(u32),
    Extended(u32),
    /// Reads as all ones (fact G10).
    Ones,
    /// Reads as zeros (the CD32's empty windows, fact AK12).
    Zeros,
    Floating,
}

impl Bus {
    /// # Errors
    /// The configuration's refusal message.
    pub fn new(cfg: &Config) -> Result<Self, String> {
        cfg.validate()?;
        Ok(Self::build(cfg))
    }

    /// `new` with the firmware hash check off (the memory options are still validated): for tests with a made-up ROM.
    #[doc(hidden)]
    pub fn new_unhashed(cfg: &Config) -> Result<Self, String> {
        cfg.validate_with(false)?;
        Ok(Self::build(cfg))
    }

    /// A bus without the firmware hash check: for tests that map a made-up ROM image.
    #[doc(hidden)]
    #[must_use]
    pub fn unchecked(cfg: &Config) -> Self {
        Self::build(cfg)
    }

    fn build(cfg: &Config) -> Self {
        let mut cia_a = Cia::new();
        // The overlay line (PA0) has a pull-up: the overlay is on until the system drives it low (fact G2).
        cia_a.set_port_inputs(0xFF, 0xFF);
        let cia_b = Cia::new();
        // Colour clocks per second: PAL 3.546895 MHz, NTSC 3.579545 MHz (fact I19)
        let cc_hz = match cfg.region {
            agnus::Region::Pal => 3_546_895,
            agnus::Region::Ntsc => 3_579_545,
        };
        let aga = cfg.model.is_aga();
        let cd32 = cfg.model == Model::Cd32;
        let mut bitplane = Bitplane::new();
        bitplane.set_aga(aga);
        bitplane.set_ecs(cfg.model != Model::A500);
        let mut denise = Denise::new();
        denise.set_aga(aga);
        denise.set_sprite_window_clip(true);
        Self {
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
            model: cfg.model,
            fast_mode: cfg.execution == crate::config::Execution::Fast,
            gayle_id_pos: 0,
            rom: cfg.kickstart.clone(),
            cd32: cd32.then(|| {
                let double = cfg.cd_double || cfg.execution == crate::config::Execution::Fast;
                Box::new(crate::cd32::Cd32::new(
                    cfg.extended_rom.clone(),
                    cc_hz,
                    double,
                ))
            }),
            chip: vec![0; cfg.chip_kib as usize * 1024],
            slow: vec![0; cfg.slow_kib as usize * 1024],
            fast: vec![0; cfg.fast_kib as usize * 1024],
            zorro: Zorro2Ram::new(cfg.fast_kib),
            cia_a,
            cia_b,
            ints: Interrupts::new(),
            drives: if cd32 {
                crate::drive::Drives::none()
            } else {
                crate::drive::Drives::new()
            },
            beam: Beam::new(cfg.region),
            copper: Copper::new(),
            blitter: crate::blitter::Blitter::new(),
            cc_total: 0,
            blit_end: None,
            bitplane,
            denise,
            sprite_dma: agnus::SpriteDma::new(),
            audio: paula::audio::Audio::new(),
            diskdma: crate::diskdma::DiskDma::new(),
            uart: paula::serial::Uart::new(),
            mixer: crate::mixer::Mixer::new(cc_hz),
            shadow: [0; 256],
            adkcon: 0,
            potgo: 0,
            keyboard: crate::keyboard::Keyboard::new(),
            rtc: crate::rtc::Rtc::new(cfg.rtc_time).with_clock(cc_hz),
            ports: [crate::input::Port::default(); 2],
            raster: vec![0; crate::custom::RASTER_W * crate::custom::RASTER_H],
            raster_clocks: crate::custom::RASTER_W / 4,
            raster_prev: vec![0; crate::custom::RASTER_W * crate::custom::RASTER_H],
            raster_shres: Vec::new(),
            raster_shres_prev: Vec::new(),
            shres_lines: vec![false; crate::custom::RASTER_H],
            shres_lines_prev: vec![false; crate::custom::RASTER_H],
            interlaced: false,
            dmacon: Dmacon::new(),
            slots: [[0; 4]; 2],
            slot_line: 0,
            e_phase: 0,
            clocks: 0,
            e_acc: 0,
            cc_acc: 0,
            frames: 0,
            instr_clk: 0,
            instr_done: 0,
            half: 0,
            stall: 0,
            cc_taken: false,
            cpu_waited: 0,
            catch_up: !aga,
            ipl_seen: 0,
            ipl_hold: None,
            last_word: 0,
            stop: None,
            unmapped_reads: 0,
            unmapped_writes: 0,
            pc_hint: 0,
            trace_cia: false,
            lax: None,
        }
    }

    /// Test aid: runs the chip set for `n` colour clocks without the CPU.
    #[doc(hidden)]
    pub fn run_colour_clocks(&mut self, n: u64) {
        for _ in 0..n {
            self.chip_cycle();
        }
    }

    /// Test aid: a disk in DF0 as if it had been there since power-on.
    #[doc(hidden)]
    pub fn insert_disk_loaded(&mut self, unit: usize, bytes: Vec<u8>) -> Result<(), String> {
        let adf = crate::adf::Adf::from_bytes(bytes)?;
        self.drives.fit(unit);
        self.drives.insert_loaded(unit, adf);
        Ok(())
    }

    /// Test aid: the image in a drive.
    #[doc(hidden)]
    #[must_use]
    pub fn disk_image(&self, unit: usize) -> Option<Vec<u8>> {
        self.drives.image(unit).map(<[u8]>::to_vec)
    }

    /// Test aid: write protect the disk in a drive.
    #[doc(hidden)]
    pub fn protect_disk(&mut self, unit: usize, on: bool) {
        self.drives.set_protected(unit, on);
    }

    /// A key goes down or up (raw Amiga key code, fact I1).
    #[doc(hidden)]
    pub fn key_event(&mut self, code: u8, down: bool) {
        self.keyboard.push(code, down);
    }

    /// The mouse moves (port 0, fact I8): the counters wrap at 256.
    #[doc(hidden)]
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        let p = &mut self.ports[0];
        p.x = p.x.wrapping_add(dx as u8);
        p.y = p.y.wrapping_add(dy as u8);
    }

    /// A mouse button on port 0: 0 left, 1 right, 2 middle.
    #[doc(hidden)]
    pub fn mouse_button(&mut self, button: u8, down: bool) {
        if let Some(b) = self.ports[0].mouse_buttons.get_mut(usize::from(button)) {
            *b = down;
        }
    }

    /// The joystick on a port (0 or 1): what is pressed now.
    #[doc(hidden)]
    pub fn joystick(&mut self, port: u8, bits: crate::input::JoyBits) {
        if let Some(p) = self.ports.get_mut(usize::from(port)) {
            p.joy = bits;
        }
    }

    /// CIA-A port A as the pins show it: the fire buttons (low when pressed, PA6 port 0, PA7 port 1) and the drive status lines (facts C17, D1-D3, I10).
    fn pra_inputs(&self) -> u8 {
        let mut v = 0xC3 | self.drives.status_pins();
        for n in 0..2 {
            if self.pad_pins(n).map_or(self.ports[n].fire(), |p| p.0) {
                v &= !(0x40 << n);
            }
        }
        v
    }

    /// The level of the overlay pin: PA0 of CIA-A, an output driven by the system or the pull-up (fact G2).
    #[must_use]
    pub fn overlay(&self) -> bool {
        if self.cd32.as_ref().is_some_and(|c| c.overlay_done) {
            return false;
        }
        let (level, driven) = self.cia_a.port_a_output();
        if driven & 1 != 0 {
            level & 1 != 0
        } else {
            true
        }
    }

    fn decode(&self, a: u32) -> Target {
        let a = a & 0xFF_FFFF;
        if a < CHIP_WINDOW && self.overlay() {
            return Target::Rom(a);
        }
        if self.model == Model::A1200 {
            match a {
                // The PCMCIA windows read ones here (fact X15: PUAE shows the opcode in the instruction register, which this core's missing
                // prefetch cannot produce, and a ones answer keeps the boot code's card check false); the diagnostic cartridge window reads ones (X16: PUAE shows its own
                // boot ROM there, an artefact, the hardware has nothing).
                0xA0_0000..=0xBE_FFFF => return Target::Ones,
                0xF0_0000..=0xF7_FFFF => return Target::Ones,
                0xD8_0000..=0xDB_FFFF | 0xDD_0000..=0xDE_FFFF => return Target::Gayle(a),
                _ => {}
            }
        }
        if self.model == Model::Cd32 {
            match a {
                0xB8_0000..=0xB8_7FFF => return Target::Akiko(a & 0x3F),
                0xA8_0000..=0xB7_FFFF | 0xE0_0000..=0xE7_FFFF => {
                    return Target::Extended(a & 0x7_FFFF);
                }
                0xE8_0000..=0xE8_FFFF if self.fast.is_empty() => return Target::Ones,
                0xA0_0000..=0xA7_FFFF
                | 0xB8_8000..=0xBE_FFFF
                | 0xC0_0000..=0xDE_FFFF
                | 0xF0_0000..=0xF7_FFFF => return Target::Zeros,
                _ => {}
            }
        }
        match a {
            0..=0x1F_FFFF => Target::Chip(a),
            0x20_0000..=0x9F_FFFF => match self.zorro.base() {
                Some(base) if a >= base && a - base < self.fast.len() as u32 => {
                    Target::Fast(a - base)
                }
                _ => Target::Floating,
            },
            0xA0_0000..=0xBE_FFFF => Target::Ones,
            0xBF_0000..=0xBF_FFFF => Target::Cia,
            0xC0_0000..=0xD7_FFFF => {
                if ((a - 0xC0_0000) as usize) < self.slow.len() {
                    Target::Slow(a - 0xC0_0000)
                } else {
                    Target::Ones
                }
            }
            0xDC_0000..=0xDC_FFFF => Target::Rtc(a & 0xFF),
            0xDF_F000..=0xDF_FFFF => Target::Custom(a & 0x1FF),
            0xE0_0000..=0xE7_FFFF | 0xF8_0000..=0xFF_FFFF => Target::Rom(a),
            0xE8_0000..=0xE8_FFFF => Target::Autoconfig(a & 0xFFFF),
            _ => Target::Floating,
        }
    }

    /// A read of the clock: registers sit on odd bytes, one every four bytes (and mirrored on the byte two above); the other bytes float (fact I13, [O] p37).
    fn rtc_read(&mut self, o: u32, size: Size) -> u32 {
        if !self.rtc.present {
            self.unmapped_reads += 1;
            return self.floating(size);
        }
        let reg = (o >> 2) as u8;
        let nib = u32::from(self.rtc.read(reg));
        match size {
            Size::Byte if o & 1 == 1 => nib,
            Size::Byte => self.floating(size),
            Size::Word => (self.floating(size) & 0xFF00) | nib,
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    fn rom_read(&self, a: u32, size: Size) -> u32 {
        // A 256 KiB image repeats through every window it is mapped into; a 512 KiB image fills $F80000-$FFFFFF (fact G6).
        let n = self.rom.len() as u32;
        let i = (a & (n - 1)) as usize;
        match size {
            Size::Byte => u32::from(self.rom[i]),
            Size::Word => {
                u32::from(self.rom[i]) << 8 | u32::from(self.rom[(i + 1) % self.rom.len()])
            }
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    fn ram_read(buf: &[u8], i: u32, size: Size) -> u32 {
        let i = i as usize;
        match size {
            Size::Byte => u32::from(buf[i]),
            Size::Word => u32::from(buf[i]) << 8 | u32::from(buf[i + 1]),
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    fn ram_write(buf: &mut [u8], i: u32, size: Size, v: u32) {
        let i = i as usize;
        match size {
            Size::Byte => buf[i] = v as u8,
            Size::Word => {
                buf[i] = (v >> 8) as u8;
                buf[i + 1] = v as u8;
            }
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    pub(crate) fn stop_with(&mut self, what: String) {
        if let Some(log) = self.lax.as_mut() {
            *log.entry(what).or_insert(0) += 1;
            return;
        }
        if self.stop.is_none() {
            self.stop = Some(what);
        }
    }

    /// Which CIA answers an address in `$BF0000-$BFFFFF` on which byte lane (fact G4): CIA-A on the odd byte with A12 low, CIA-B on the
    /// even byte with A13 low; the register is A11-A8.
    fn cia_select(a: u32, size: Size) -> (Option<u8>, Option<u8>) {
        let reg = ((a >> 8) & 0xF) as u8;
        let odd_lane = size == Size::Word || a & 1 == 1;
        let even_lane = size == Size::Word || a & 1 == 0;
        let ca = (a & 0x1000 == 0 && odd_lane).then_some(reg);
        let cb = (a & 0x2000 == 0 && even_lane).then_some(reg);
        (ca, cb)
    }
}

impl Bus {
    /// Runs the chip side for `c` 68000 clocks. With `early` it returns the interrupt level before the last colour clock (fact P8), what the processor
    /// samples for its next instruction boundary; without it the result is 0.
    pub(crate) fn advance(&mut self, c: u32, early: bool) -> u8 {
        self.clocks += u64::from(c);
        // The E clock is a tenth of the 68000 clock (fact C0, [H]).
        self.e_acc += c;
        let e = self.e_acc / 10;
        self.e_acc %= 10;
        if e > 0 {
            self.cia_a.tick(e);
            self.cia_b.tick(e);
        }
        // The beam: two 68000 clocks to the colour clock (fact B5, [H]). CIA-A's TOD counts vertical syncs, CIA-B's horizontal syncs (fact C8);
        // VERTB is requested at the start of line 0 (fact P4).
        self.cc_acc += c;
        let cc = self.cc_acc / 2;
        self.cc_acc %= 2;
        let mut seen = if early { self.ints.level() } else { 0 };
        for i in 0..cc {
            if early && i + 1 == cc {
                seen = self.ints.level();
            }
            self.chip_cycle();
            let ev = self.beam.advance(1);
            if ev.new_line > 0 {
                self.cia_b.tod_pulse();
                if let Some(c) = self.cd32.as_mut() {
                    c.line(self.cc_total, &mut self.chip);
                }
            }
            if ev.frame_start > 0 {
                self.frames += 1;
                self.cia_a.tod_pulse();
                self.ints.raise(paula::bit::VERTB);
            }
        }
        // The CIA interrupt pins are level sensitive: INT2 (CIA-A) and INT6 (CIA-B) (fact C18).
        if self.cia_a.irq() || self.cd32.as_ref().is_some_and(|c| c.akiko.irq()) {
            self.ints.raise(paula::bit::PORTS);
        }
        if self.cia_b.irq() {
            self.ints.raise(paula::bit::EXTER);
        }
        seen
    }

    /// The A500's processor shares the chip bus (chip and slow RAM, custom registers) with the chips, which go first (facts CW1-CW4):
    /// runs the chip side up to the access and on to the first colour clock DMA leaves free, which is the processor's.
    fn wait_for_slot(&mut self) {
        if !self.catch_up || self.fast_mode {
            return;
        }
        if self.instr_clk > self.instr_done {
            self.advance(self.instr_clk - self.instr_done, false);
            self.instr_done = self.instr_clk;
        }
        loop {
            self.advance(2, false);
            self.instr_done += 2;
            // The bound keeps one instruction from holding the machine (a damaged state's endless blit).
            if !self.cc_taken || self.cpu_waited >= MAX_WAIT {
                break;
            }
            self.instr_clk += 2;
            self.stall += 2;
            self.cpu_waited += 1;
        }
        self.cpu_waited = 0;
    }

    /// Before a read whose result depends on the chip side's time (INTREQR, DMACONR; fact P9): advances it to the clock the access reaches.
    fn catch_up_to_access(&mut self) {
        if self.catch_up {
            let t = self.instr_clk + ACCESS_AT;
            if t > self.instr_done {
                self.advance(t - self.instr_done, false);
                self.instr_done = t;
            }
        }
    }
}

/// The most colour clocks an access waits: a frame.
const MAX_WAIT: u32 = 227 * 313;

/// Clocks into a read cycle at which the data is sampled: its end.
const ACCESS_AT: u32 = 4;

/// Akiko's window on the CD32 (`Bus::decode`).
fn is_akiko(addr: u32) -> bool {
    addr & 0xFF_8000 == 0xB8_0000
}

/// The four bytes at `i`, when all are inside.
fn long_at(buf: &[u8], i: u32) -> Option<u32> {
    let b = buf.get(i as usize..)?.first_chunk::<4>()?;
    Some(u32::from_be_bytes(*b))
}

impl Bus {
    /// A longword from memory as one access, with what the two word cycles leave behind; `None` where they have to be made: on the A500, whose
    /// words wait for the chip bus, for anything that is not memory, and at the end of a 64 KiB block, past which another device may answer.
    fn read_long_at_once(&mut self, a: u32) -> Option<u32> {
        if self.catch_up || a & 0xFFFF > 0xFFFC {
            return None;
        }
        let v = match self.decode(a) {
            Target::Chip(i) => long_at(&self.chip, i & (self.chip.len() as u32 - 1)),
            Target::Fast(i) => long_at(&self.fast, i),
            Target::Rom(a) => long_at(&self.rom, a & (self.rom.len() as u32 - 1)),
            Target::Extended(i) => long_at(&self.cd32.as_ref()?.ext, i),
            _ => None,
        }?;
        self.last_word = v as u16;
        self.instr_clk += 8;
        Some(v)
    }

    /// The same for a write to RAM; false where the two words have to be written.
    fn write_long_at_once(&mut self, a: u32, v: u32) -> bool {
        if self.catch_up || a & 0xFFFF > 0xFFFC {
            return false;
        }
        let (buf, i) = match self.decode(a) {
            Target::Chip(i) => {
                let m = self.chip.len() as u32 - 1;
                (&mut self.chip, i & m)
            }
            Target::Fast(i) => (&mut self.fast, i),
            _ => return false,
        };
        let Some(b) = buf
            .get_mut(i as usize..)
            .and_then(|b| b.first_chunk_mut::<4>())
        else {
            return false;
        };
        *b = v.to_be_bytes();
        self.last_word = v as u16;
        self.instr_clk += 8;
        true
    }
}

impl M68kBus for Bus {
    #[cfg(feature = "debug")]
    write_log::note_program_operands!();

    fn read(&mut self, addr: u32, size: Size, _fc: FunctionCode) -> Result<u32, BusFault> {
        #[cfg(feature = "debug")]
        if _fc.0 & 3 != 2 {
            write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        }
        if self.cd32.is_some() && is_akiko(addr) {
            return Ok(self.akiko_read(addr & 0x3F, size));
        }
        // A long is the 68020's: two word cycles of the same 16-bit decode (the chip RAM of the A1200 is 32 bits wide,
        // its timing is in `access_clocks`; the registers are the same).
        if size == Size::Long {
            if let Some(v) = self.read_long_at_once(addr & 0xFF_FFFF) {
                return Ok(v);
            }
            let hi = self.read(addr, Size::Word, _fc)?;
            let lo = self.read(addr.wrapping_add(2), Size::Word, _fc)?;
            return Ok(hi << 16 | lo);
        }
        let a = addr & 0xFF_FFFF;
        let target = self.decode(a);
        if matches!(
            target,
            Target::Chip(_) | Target::Slow(_) | Target::Custom(_)
        ) {
            self.wait_for_slot();
        }
        if a & 0xFF_F000 == 0xDF_F000 && (a & 0x1FE == 0x01E || a & 0x1FE == 0x002) {
            self.catch_up_to_access();
        }
        let v = match target {
            Target::Rom(i) => self.rom_read(i, size),
            Target::Chip(i) => Self::ram_read(&self.chip, i & (self.chip.len() as u32 - 1), size),
            Target::Slow(i) => Self::ram_read(&self.slow, i, size),
            Target::Fast(i) => Self::ram_read(&self.fast, i, size),
            Target::Cia => {
                let (ca, cb) = Self::cia_select(a, size);
                if ca == Some(cia_8520::reg::PRA) {
                    // Port A's input pins: the fire buttons (released) and the drive status lines (facts C17, D1-D3).
                    self.cia_a.set_port_inputs(self.pra_inputs(), 0xFF);
                }
                let lo = ca.map_or(0xFF, |r| self.cia_a.read(r));
                let hi = cb.map_or(0xFF, |r| self.cia_b.read(r));
                if self.trace_cia {
                    if let Some(r) = ca {
                        eprintln!("A r{r:X} -> {lo:02X}");
                    }
                    if let Some(r) = cb {
                        eprintln!("B r{r:X} -> {hi:02X}");
                    }
                }
                match size {
                    Size::Byte => u32::from(if a & 1 == 1 { lo } else { hi }),
                    Size::Word => u32::from(hi) << 8 | u32::from(lo),
                    Size::Long => unreachable!("a long is split into words before this"),
                }
            }
            Target::Rtc(o) => self.rtc_read(o, size),
            Target::Custom(o) => self.custom_read(o, size),
            Target::Gayle(a) => self.gayle_read(a, size),
            Target::Extended(i) => {
                Self::ram_read(self.cd32.as_ref().map_or(&[], |c| &c.ext), i, size)
            }
            Target::Zeros => {
                self.unmapped_reads += 1;
                0
            }
            Target::Akiko(_) => unreachable!("answered before this"),
            Target::Autoconfig(o) => match self.zorro.read_word(o & 0xFFFE) {
                Some(w) => match size {
                    Size::Word => u32::from(w),
                    Size::Byte => u32::from(if a & 1 == 0 { (w >> 8) as u8 } else { w as u8 }),
                    Size::Long => unreachable!("a long is split into words before this"),
                },
                None => {
                    self.unmapped_reads += 1;
                    self.floating(size)
                }
            },
            Target::Ones => {
                self.unmapped_reads += 1;
                if size == Size::Word { 0xFFFF } else { 0xFF }
            }
            Target::Floating => {
                self.unmapped_reads += 1;
                self.floating(size)
            }
        };
        if size == Size::Word {
            self.last_word = v as u16;
        }
        self.instr_clk += 4;
        Ok(v)
    }

    fn write(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        _fc: FunctionCode,
    ) -> Result<(), BusFault> {
        if self.cd32.is_some() && is_akiko(addr) {
            self.akiko_write(addr & 0x3F, size, value);
            return Ok(());
        }
        if size == Size::Long {
            if self.write_long_at_once(addr & 0xFF_FFFF, value) {
                return Ok(());
            }
            self.write(addr, Size::Word, value >> 16, _fc)?;
            return self.write(addr.wrapping_add(2), Size::Word, value & 0xFFFF, _fc);
        }
        let value = value & size.mask();
        let a = addr & 0xFF_FFFF;
        if size == Size::Word {
            self.last_word = value as u16;
        }
        let target = self.decode(a);
        if matches!(
            target,
            Target::Chip(_) | Target::Slow(_) | Target::Custom(_)
        ) {
            self.wait_for_slot();
        }
        // A write that starts the blitter does so in its own bus cycle (fact T11), not at the start of the instruction.
        if a & 0xFF_F000 == 0xDF_F000 && matches!(a & 0x1FE, 0x058 | 0x05E) {
            self.catch_up_to_access();
        }
        match target {
            Target::Rom(_) | Target::Extended(_) => {}
            Target::Chip(i) => {
                let m = self.chip.len() as u32 - 1;
                Self::ram_write(&mut self.chip, i & m, size, value);
            }
            Target::Slow(i) => Self::ram_write(&mut self.slow, i, size, value),
            Target::Fast(i) => Self::ram_write(&mut self.fast, i, size, value),
            Target::Cia => {
                let (ca, cb) = Self::cia_select(a, size);
                if self.trace_cia {
                    if let Some(r) = ca {
                        eprintln!("A w{r:X} <- {:02X}", value as u8);
                    }
                    if let Some(r) = cb {
                        eprintln!(
                            "B w{r:X} <- {:02X}",
                            if size == Size::Word {
                                (value >> 8) as u8
                            } else {
                                value as u8
                            }
                        );
                    }
                }
                if let Some(r) = ca {
                    #[cfg(feature = "debug")]
                    self.log_write(LOG_CIA_A, r.into(), value & 0xFF);
                    self.cia_a.write(r, value as u8);
                    if self.cd32.is_some() && matches!(r, cia_8520::reg::PRA | cia_8520::reg::DDRA)
                    {
                        self.cd32_lines();
                    }
                }
                if let Some(r) = cb {
                    let b = if size == Size::Word {
                        (value >> 8) as u8
                    } else {
                        value as u8
                    };
                    #[cfg(feature = "debug")]
                    self.log_write(LOG_CIA_B, r.into(), b.into());
                    self.cia_b.write(r, b);
                    if r == cia_8520::reg::PRB || r == cia_8520::reg::DDRB {
                        let (level, driven) = self.cia_b.port_b_output();
                        self.drives.write_prb(level | !driven);
                    }
                }
            }
            Target::Rtc(o) => {
                // a byte write to an odd address sets the register's four bits (fact I14)
                if self.rtc.present && o & 1 == 1 {
                    let v = value as u8;
                    self.rtc.write((o >> 2) as u8, v);
                }
            }
            Target::Custom(o) => self.custom_write(o, size, value),
            Target::Gayle(a) => self.gayle_write(a),
            Target::Autoconfig(o) => {
                let w = if size == Size::Word {
                    value as u16
                } else {
                    (value as u16) << 8
                };
                if let Some(base) = self.zorro.write(o & 0xFFFE, w) {
                    let _ = base;
                }
            }
            Target::Ones | Target::Zeros | Target::Floating => self.unmapped_writes += 1,
            Target::Akiko(_) => unreachable!("taken before this"),
        }
        self.instr_clk += 4;
        Ok(())
    }

    fn sync(&mut self, internal_clocks: u32) {
        self.instr_clk += internal_clocks;
    }

    fn iack(&mut self, _level: u8) -> IackResponse {
        IackResponse::Autovector
    }

    /// 68EC020 clocks of one access (facts CT4): a longword on the 32-bit memories, twice for one that straddles a longword
    /// or goes to the 16-bit chips.
    fn access_clocks(&mut self, addr: u32, size: Size, write: bool, elapsed: u32) -> u32 {
        let long = size == Size::Long;
        let straddles = long && addr & 2 != 0;
        let target = self.decode(addr & 0xFF_FFFF);
        // The chip side is brought up to this access, so that what the processor reads is current and what it writes takes effect
        // where the instruction makes it.
        if matches!(
            target,
            Target::Chip(_) | Target::Slow(_) | Target::Custom(_) | Target::Cia
        ) {
            self.catch_up_020(elapsed);
        }
        match target {
            // Akiko answers as fast as 32-bit RAM (fact AK13)
            Target::Fast(_) | Target::Akiko(_) => FAST_CLOCKS * (1 + u32::from(straddles)),
            Target::Rom(_) | Target::Extended(_) => {
                let one = if self.cd32.is_some() {
                    CD32_ROM_CLOCKS
                } else {
                    ROM_CLOCKS
                };
                one * (1 + u32::from(straddles))
            }
            Target::Chip(_) | Target::Slow(_) => {
                self.blit_yield() + self.dma_wait() + CHIP_CLOCKS * (1 + u32::from(straddles))
            }
            Target::Custom(_) => {
                let first = self.blit_yield() + self.dma_wait() + CHIP_CLOCKS;
                if !write {
                    // a read takes the register at the end of its cycle (fact CT8)
                    self.catch_up_020(elapsed + first);
                }
                first + CHIP_CLOCKS * u32::from(long)
            }
            Target::Cia => {
                // the access ends on an E clock edge, at least `CIA_SYNC` clocks on (fact CT6)
                let start = (self.e_phase + elapsed) % 20;
                (start + CIA_SYNC).div_ceil(20) * 20 - start + 40 * u32::from(long)
            }
            _ => CHIP_CLOCKS * (1 + u32::from(long)),
        }
    }
}

/// 68EC020 clocks of a longword access on the A1200 (facts CT4).
const FAST_CLOCKS: u32 = 3;
const ROM_CLOCKS: u32 = 4;
/// The CD32's ROMs (fact AK13).
const CD32_ROM_CLOCKS: u32 = 6;
const CHIP_CLOCKS: u32 = 8;
const CIA_SYNC: u32 = 30;
/// 68EC020 clocks an access waits before a blit without priority gives up a bus cycle: three colour clocks (fact T12).
const BLIT_YIELD_CLOCKS: u32 = 12;

impl Bus {
    /// Brings the chip side up to `elapsed` 68EC020 clocks into the running instruction.
    fn catch_up_020(&mut self, elapsed: u32) {
        // 68EC020 clocks to 68000 clocks, with the half left from the instructions before
        let at = (elapsed as i32 + self.half).max(0) as u32 / 2;
        if at > self.instr_done {
            self.advance(at - self.instr_done, false);
            self.instr_done = at;
        }
    }

    /// The A1200's processor wants the chip bus while a blit without priority uses every cycle of it (channel A with C or D):
    /// it waits, then takes one, and the blit ends a colour clock later (fact T12). Blits with a cycle to spare lose nothing.
    /// The 68EC020's clocks the wait costs.
    fn blit_yield(&mut self) -> u32 {
        let con0 = self.blitter.con0;
        let full = con0 & 0x0800 != 0 && con0 & 0x0300 != 0 && !self.blitter.line_mode();
        let Some(end) = self.blit_end else {
            return 0;
        };
        if !full || self.fast_mode || self.dmacon.enabled(agnus::dmacon::bit::BLTPRI) {
            return 0;
        }
        self.blit_end = Some(end + 1);
        BLIT_YIELD_CLOCKS
    }

    /// 68EC020 clocks until the chip bus has a colour clock free, from where the beam is (`access_clocks` has brought the chip side to the
    /// access). The line being run is not fetched yet past that point, so the one before stands for it; never more than one line.
    fn dma_wait(&self) -> u32 {
        let taken = &self.slots[usize::from(self.slot_line ^ 1)];
        let start = u32::from(self.beam.hpos());
        let line = u32::from(self.beam.line_length()).min(256);
        let free = (0..line)
            .find(|i| {
                let h = ((start + i) % line) as usize;
                taken[h / 64] >> (h % 64) & 1 == 0
            })
            .unwrap_or(line);
        free * 4
    }
}

/// The part of a longword that an access of `size` at byte `o` covers, and how far left of bit 0 it is.
fn lane(o: u32, size: Size) -> (u32, u32) {
    let shift = match size {
        Size::Long => 0,
        Size::Word => 16 - 8 * (o & 2),
        Size::Byte => 24 - 8 * (o & 3),
    };
    (size.mask() << shift, shift)
}

impl Bus {
    /// Akiko's registers are longwords; a longword access at a multiple of four is one access, others are taken apart.
    fn akiko_read(&mut self, o: u32, size: Size) -> u32 {
        if size == Size::Long && o & 3 != 0 {
            return self.akiko_read(o, Size::Word) << 16
                | self.akiko_read((o + 2) & 0x3F, Size::Word);
        }
        self.instr_clk += 4;
        let (mask, shift) = lane(o, size);
        let c = self.cd32.as_mut().expect("only a CD32 decodes Akiko");
        (c.akiko.read(o, mask) & mask) >> shift
    }

    fn akiko_write(&mut self, o: u32, size: Size, value: u32) {
        if size == Size::Long && o & 3 != 0 {
            self.akiko_write(o, Size::Word, value >> 16);
            self.akiko_write((o + 2) & 0x3F, Size::Word, value);
            return;
        }
        self.instr_clk += 4;
        #[cfg(feature = "debug")]
        self.log_write(LOG_AKIKO, 0xB8_0000 + o, value & size.mask());
        let (mask, shift) = lane(o, size);
        let c = self.cd32.as_mut().expect("only a CD32 decodes Akiko");
        c.akiko.write(o, (value & size.mask()) << shift, mask);
    }

    /// A read in the Gayle window. Observed points (facts X15): `$D80000-$DBFFFF` and `$DD0000` words read ones, bytes at
    /// `$DA0000-$DA3FFF` too; the IDE and PCMCIA register bytes read 0 except `$DAA000` ($6C); `$DE1000` is the identification
    /// byte, one bit a read in bit 7, most significant first ($D1 as PUAE shows it), 0 after the eighth.
    fn gayle_read(&mut self, a: u32, size: Size) -> u32 {
        const ID: u8 = 0xD1;
        let byte = |v: u8| u32::from(v);
        if a & 0xFFF000 == 0xDE1000 {
            let bit = if self.gayle_id_pos < 8 {
                (ID >> (7 - self.gayle_id_pos)) & 1
            } else {
                0
            };
            self.gayle_id_pos = self.gayle_id_pos.saturating_add(1).min(8);
            return match size {
                Size::Byte => byte(bit << 7),
                Size::Word => u32::from(bit) << 15,
                Size::Long => unreachable!("a long is split into words before this"),
            };
        }
        let (word, b): (u32, u8) = match a {
            0xD8_0000..=0xDA_3FFF | 0xDB_0000..=0xDB_FFFF | 0xDD_0000..=0xDD_0FFF => (0xFFFF, 0xFF),
            0xDA_AFFF..=0xDA_AFFF => (0, 0),
            0xDA_A000 => (0x6C00, 0x6C),
            _ => (0, 0),
        };
        match size {
            Size::Word => word,
            Size::Byte => byte(b),
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }

    /// Any write at `$DE1000` restarts the identification byte; the rest of Gayle is not modelled (writes are dropped).
    fn gayle_write(&mut self, a: u32) {
        if a & 0xFFF000 == 0xDE1000 {
            self.gayle_id_pos = 0;
        }
    }

    fn floating(&self, size: Size) -> u32 {
        match size {
            Size::Word => u32::from(self.last_word),
            Size::Byte => u32::from(self.last_word as u8),
            Size::Long => unreachable!("a long is split into words before this"),
        }
    }
}

impl Bus {
    /// The report that stopped the machine, if any.
    #[must_use]
    pub fn stop_report(&self) -> Option<&str> {
        self.stop.as_deref()
    }
}

impl Bus {
    /// Writes a byte of RAM with no side effects; false where no RAM is mapped.
    pub fn poke8(&mut self, addr: u32, v: u8) -> bool {
        let a = addr & 0xFF_FFFF;
        match a {
            0..=0x1F_FFFF => {
                let n = self.chip.len();
                self.chip[a as usize & (n - 1)] = v;
                true
            }
            0x20_0000..=0x9F_FFFF => match self.zorro.base() {
                Some(b) if a >= b && ((a - b) as usize) < self.fast.len() => {
                    self.fast[(a - b) as usize] = v;
                    true
                }
                _ => false,
            },
            0xC0_0000..=0xD7_FFFF if ((a - 0xC0_0000) as usize) < self.slow.len() => {
                self.slow[(a - 0xC0_0000) as usize] = v;
                true
            }
            _ => false,
        }
    }

    /// A byte of the RAM or ROM at an address, with no side effects (0 elsewhere): for tools and tests.
    #[must_use]
    pub fn peek8(&self, addr: u32) -> u8 {
        let a = addr & 0xFF_FFFF;
        match a {
            0..=0x1F_FFFF => self.chip[a as usize & (self.chip.len() - 1)],
            0x20_0000..=0x9F_FFFF => match self.zorro.base() {
                Some(b) if a >= b && ((a - b) as usize) < self.fast.len() => {
                    self.fast[(a - b) as usize]
                }
                _ => 0,
            },
            0xC0_0000..=0xD7_FFFF if ((a - 0xC0_0000) as usize) < self.slow.len() => {
                self.slow[(a - 0xC0_0000) as usize]
            }
            0xA8_0000..=0xB8_7FFF | 0xE0_0000..=0xE7_FFFF if self.cd32.is_some() => {
                let c = self.cd32.as_ref().expect("a CD32");
                if (0xB8_0000..0xE0_0000).contains(&a) {
                    c.akiko.peek(a & 0x3F).to_be_bytes()[a as usize & 3]
                } else {
                    c.ext[a as usize & (c.ext.len() - 1)]
                }
            }
            0xE0_0000..=0xE7_FFFF | 0xF8_0000..=0xFF_FFFF => {
                self.rom[a as usize & (self.rom.len() - 1)]
            }
            _ => 0,
        }
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;

    /// A longword at once gives the value, the last word on the bus, the clocks and the memory of two word accesses, everywhere.
    #[test]
    fn a_longword_equals_its_two_words() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u32
        };
        let rom: Vec<u8> = (0..512 * 1024).map(|_| next() as u8).collect();
        let ext: Vec<u8> = (0..512 * 1024).map(|_| next() as u8).collect();
        let fc = FunctionCode::SUPERVISOR_DATA;
        for cfg in [
            crate::Config::cd32(rom.clone(), ext),
            crate::Config::a1200(rom.clone()),
            crate::Config::a500(rom[..256 * 1024].to_vec()),
        ] {
            let mut a = Bus::new_unhashed(&cfg).unwrap();
            let mut b = Bus::new_unhashed(&cfg).unwrap();
            for bus in [&mut a, &mut b] {
                // the overlay off, and the A1200's fast RAM where Kickstart puts it
                bus.write(0xBF_E201, Size::Byte, 3, fc).unwrap();
                bus.write(0xBF_E001, Size::Byte, 2, fc).unwrap();
                bus.zorro.write(0x48, 0x2000);
                assert!(!bus.overlay());
            }
            for _ in 0..60_000 {
                let block = [
                    0x00, 0x01, 0x1F, 0x20, 0x21, 0x3F, 0xA8, 0xB7, 0xC0, 0xE0, 0xF8, 0xFF,
                ][next() as usize % 12];
                let low = match next() % 4 {
                    0 => 0xFFF8 + next() % 8,
                    _ => next() & 0xFFFF,
                };
                let addr = (block << 16 | low) & !1;
                if next() % 2 == 0 {
                    let v = next();
                    a.write(addr, Size::Long, v, fc).unwrap();
                    b.write(addr, Size::Word, v >> 16, fc).unwrap();
                    b.write(addr + 2, Size::Word, v & 0xFFFF, fc).unwrap();
                }
                let long = a.read(addr, Size::Long, fc).unwrap();
                let hi = b.read(addr, Size::Word, fc).unwrap();
                let lo = b.read(addr + 2, Size::Word, fc).unwrap();
                assert_eq!(long, hi << 16 | lo, "{addr:06X}");
                assert_eq!(
                    (a.last_word, a.instr_clk, a.cc_total),
                    (b.last_word, b.instr_clk, b.cc_total),
                    "{addr:06X}"
                );
            }
            assert!(a.chip == b.chip && a.fast == b.fast && a.slow == b.slow);
            assert_eq!(a.read_long_at_once(0x1000).is_some(), cfg.model.is_aga());
            assert_eq!(a.write_long_at_once(0x1000, 1), cfg.model.is_aga());
        }
    }

    #[test]
    fn a_fully_taken_line_bounds_the_wait() {
        let mut bus = Bus::new_unhashed(&crate::Config::a1200(vec![0; 512 * 1024])).unwrap();
        let free = M68kBus::access_clocks(&mut bus, 0x00DF_F180, Size::Word, true, 0);
        bus.slots = [[u64::MAX; 4]; 2];
        let taken = M68kBus::access_clocks(&mut bus, 0x00DF_F180, Size::Word, true, 0);
        assert!(taken > free && taken <= 228 * 4 + free, "{free} {taken}");
    }

    #[test]
    fn the_processor_takes_cycles_from_a_blit_that_uses_them_all() {
        let mut bus = Bus::new_unhashed(&crate::Config::a1200(vec![0; 512 * 1024])).unwrap();
        let chip = |bus: &mut Bus| M68kBus::access_clocks(bus, 0x00DF_F180, Size::Word, true, 0);
        let free = chip(&mut bus);
        bus.blit_end = Some(100);
        bus.blitter.con0 = 0x09F0; // A to D: no cycle to spare
        assert_eq!(chip(&mut bus), free + BLIT_YIELD_CLOCKS);
        assert_eq!(bus.blit_end, Some(101), "the blit lost that cycle");
        bus.blitter.con0 = 0x03AA; // C to D leaves every third cycle free
        assert_eq!((chip(&mut bus), bus.blit_end), (free, Some(101)));
        bus.blitter.con0 = 0x09F0;
        bus.dmacon
            .write(0x8000 | agnus::dmacon::bit::DMAEN | agnus::dmacon::bit::BLTPRI);
        chip(&mut bus);
        assert_eq!(bus.blit_end, Some(101), "with priority it gives up nothing");
    }
}
