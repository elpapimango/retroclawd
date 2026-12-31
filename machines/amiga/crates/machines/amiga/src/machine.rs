//! The machine: the 68000 on the bus, the CIAs' clock and the stop report.

use crate::bus::Bus;
use crate::config::Config;
use crate::config::Model;

/// What `save_state` stores besides the envelope.
#[derive(serde::Serialize, serde::Deserialize)]
struct MachineState {
    cpu: Cpu,
    half: i32,
    clocks: u64,
    e_acc: u32,
    cc_acc: u32,
    frames: u64,
    bus: crate::bus::BusState,
}

/// The processor: the bus-cycle exact 68000 of the A500, or `rc-m68k`'s 68EC020 of the A1200 (instruction exact, clocks estimated, the
/// address bus 24 bits wide).
pub(crate) type Cpu = m68k::Processor;

fn new_cpu(model: Model, accurate: bool, bus: &mut Bus) -> Cpu {
    match model {
        Model::A500 | Model::A500Plus => {
            let mut cpu = Cpu::new(m68k::Model::M68000);
            cpu.reset(bus);
            cpu
        }
        Model::A1200 | Model::Cd32 => {
            let mut cpu = m68k::Cpu::new(m68k::Model::M68020);
            cpu.address_mask = 0x00FF_FFFF;
            // `accurate`: the cache, execution costs and the bus's price for each access; `fast`: the flat estimate.
            cpu.timing = accurate;
            cpu.reset(bus);
            Cpu::M68k(Box::new(cpu))
        }
    }
}

/// Runs one instruction; the clocks it took in 68000 clocks (7.09 MHz; the 68EC020 runs at twice that: `half` carries the difference,
/// negative when a step was rounded up).
fn step_cpu(cpu: &mut Cpu, bus: &mut Bus, half: &mut i32) -> u32 {
    cpu.set_ipl(bus.ipl_seen);
    let n = cpu.step(bus);
    match cpu {
        Cpu::M68000(_) => n,
        Cpu::M68k(_) => {
            let n = n as i32 + *half;
            let charged = (n / 2).max(1);
            *half = n - 2 * charged;
            charged as u32
        }
    }
}

#[derive(Clone)]
pub struct Amiga {
    pub(crate) cpu: Cpu,
    half: i32,
    pub(crate) bus: Bus,
    cfg: Config,
    hashed: bool,
}

/// The reference canvas (fact D1): 720 x 287 raster pixels starting at raster pixel 218 of line 26.
pub const CANVAS_W: usize = 720;
/// The canvas height.
pub const CANVAS_H: usize = 287;
/// The shortest frame the host is told of, in 68000 clocks (some 200 frames a second).
const MIN_FRAME: u32 = 35_000;

/// The visible part of a programmable mode's raster: colour clocks of a line, the first one shown and how many, the first line and how many.
struct View {
    line: usize,
    x0: usize,
    clocks: usize,
    y0: usize,
    lines: usize,
}
pub const CANVAS_X0: usize = 218;
pub const CANVAS_Y0: usize = 26;
/// The NTSC canvas (fact I18, [O] probe p38): 720 x 242 from raster line 21.
pub const CANVAS_H_NTSC: usize = 242;
pub const CANVAS_Y0_NTSC: usize = 21;

impl Amiga {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.bus.denise.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.bus.write_log
    }

    /// The chips for the debugger's dumps. `registers` of `custom` are the last words written to the stored-only registers, by
    /// word offset.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> Vec<(&'static str, Vec<(&'static str, u64)>, Vec<u8>)> {
        let bus = &self.bus;
        let mut chips = vec![
            (
                "custom",
                vec![
                    ("vpos", bus.beam.vpos().into()),
                    ("hpos", bus.beam.hpos().into()),
                    ("dmacon", bus.dmacon.raw().into()),
                    ("intena", bus.ints.intenar().into()),
                    ("intreq", bus.ints.intreqr().into()),
                    ("adkcon", bus.adkcon.into()),
                    ("copper_pc", bus.copper.pc().into()),
                ],
                bus.shadow.iter().flat_map(|w| w.to_be_bytes()).collect(),
            ),
            ("cia-a", bus.cia_a.debug_fields(), Vec::new()),
            ("cia-b", bus.cia_b.debug_fields(), Vec::new()),
        ];
        if let Some(c) = &bus.cd32 {
            chips.push(("akiko", c.akiko.debug_fields(), Vec::new()));
        }
        chips
    }

    /// # Errors
    /// The configuration's refusal message.
    pub fn new(cfg: Config) -> Result<Self, String> {
        Self::build(cfg, true)
    }

    /// `new` without the Kickstart hash check, for tests that run a made-up ROM.
    ///
    /// # Errors
    /// The configuration's refusal message (the memory options are still checked).
    #[doc(hidden)]
    pub fn new_unhashed(cfg: Config) -> Result<Self, String> {
        Self::build(cfg, false)
    }

    fn build(cfg: Config, hashed: bool) -> Result<Self, String> {
        let mut bus = if hashed {
            Bus::new(&cfg)?
        } else {
            Bus::new_unhashed(&cfg)?
        };
        let accurate = cfg.execution == crate::config::Execution::Accurate;
        let cpu = new_cpu(cfg.model, accurate, &mut bus);
        Ok(Self {
            cpu,
            half: 0,
            bus,
            cfg,
            hashed,
        })
    }

    /// Power-on reset: the same configuration, all state back to its start.
    ///
    /// # Errors
    /// Never in practice (the configuration was accepted by `new`).
    pub fn reset(&mut self) -> Result<(), String> {
        // The disks stay in their drives through a reset; everything else starts again.
        let mut drives = std::mem::take(&mut self.bus.drives);
        let cd32 = self.bus.cd32.take();
        *self = Self::build(self.cfg.clone(), self.hashed)?;
        drives.power_cycle();
        self.bus.drives = drives;
        if let (Some(new), Some(mut old)) = (self.bus.cd32.as_mut(), cd32) {
            old.akiko.power_cycle();
            new.akiko = old.akiko;
            new.pads[0].present = old.pads[0].present;
        }
        Ok(())
    }

    /// Writes a byte of RAM (chip, slow or fast) without bus side effects, for tools and the debugger. False when no RAM is mapped there.
    pub fn poke8(&mut self, addr: u32, v: u8) -> bool {
        self.bus.poke8(addr, v)
    }

    /// The CPU registers: D0-D7, A0-A7, SR, PC.
    #[must_use]
    pub fn registers(&self) -> ([u32; 8], [u32; 8], u16, u32) {
        let (d, a) = self.cpu.registers();
        (d, a, self.cpu.sr(), self.cpu.pc())
    }

    pub fn set_pc(&mut self, pc: u32) {
        self.cpu.set_pc(pc);
    }

    /// Test and probe aid: copies `code` into RAM at `addr` and starts it there as the boot block would run (user mode, A6 = SysBase,
    /// interrupts masked, USP at `usp`). Only the 68000 model; the Kickstart should have finished its start-up (a couple of hundred frames).
    pub fn inject_program(&mut self, addr: u32, code: &[u8], usp: u32) {
        // Kickstart idles in STOP; the program would never start while the processor waits for an interrupt its new mask blocks.
        for _ in 0..1_000_000 {
            let stopped = matches!(&self.cpu, Cpu::M68000(c) if c.run_state() == m68k::m68000::RunState::Stopped);
            if !stopped || self.bus.stop.is_some() {
                break;
            }
            self.step();
        }
        for (i, b) in code.iter().enumerate() {
            self.bus.poke8(addr + i as u32, *b);
        }
        let sys = (0..4).fold(0u32, |v, i| v << 8 | u32::from(self.bus.peek8(4 + i)));
        if let Cpu::M68000(c) = &mut self.cpu {
            c.a[6] = sys;
            c.usp = usp;
            c.set_sr(0x0700);
            c.pc = addr;
            let w = |bus: &Bus, a: u32| u16::from(bus.peek8(a)) << 8 | u16::from(bus.peek8(a + 1));
            c.set_prefetch([w(&self.bus, addr), w(&self.bus, addr + 2)]);
        }
    }

    /// Puts an ADF in a drive as a user does (the disk change line is asserted until the next step). DF1-DF3 are fitted by this call.
    ///
    /// # Errors
    /// The image is not 901 120 bytes; the message names the size.
    pub fn insert_disk(&mut self, unit: usize, bytes: Vec<u8>) -> Result<(), String> {
        if unit > 3 {
            return Err(format!("there is no drive DF{unit}"));
        }
        let adf = crate::adf::Adf::from_bytes(bytes)?;
        self.bus.drives.fit(unit);
        self.bus.drives.insert(unit, adf);
        Ok(())
    }

    /// Puts an ADF in a drive as if it had been there since power-on (no disk change).
    ///
    /// # Errors
    /// The image is not 901 120 bytes; the message names the size.
    pub fn insert_disk_loaded(&mut self, unit: usize, bytes: Vec<u8>) -> Result<(), String> {
        if unit > 3 {
            return Err(format!("there is no drive DF{unit}"));
        }
        let adf = crate::adf::Adf::from_bytes(bytes)?;
        self.bus.drives.fit(unit);
        self.bus.drives.insert_loaded(unit, adf);
        Ok(())
    }

    /// Takes the disk out of a drive; returns its image.
    pub fn eject_disk(&mut self, unit: usize) -> Option<Vec<u8>> {
        if unit > 3 {
            return None;
        }
        self.bus.drives.eject(unit).map(|a| a.bytes().to_vec())
    }

    /// The disk in a drive when the guest has written to it since it was put in or last taken; the disk is then clean again.
    pub fn take_disk(&mut self, unit: usize) -> Option<Vec<u8>> {
        if unit > 3 {
            return None;
        }
        let img = self.bus.drives.dirty_image(unit)?.to_vec();
        self.bus.drives.clear_dirty(unit);
        Some(img)
    }

    /// The disk in a drive, when the guest has written to it since it was put in or last saved (the disk stays marked as modified).
    #[must_use]
    pub fn peek_dirty_disk(&self, unit: usize) -> Option<Vec<u8>> {
        self.bus.drives.dirty_image(unit).map(<[u8]>::to_vec)
    }

    /// The disk in a drive.
    #[must_use]
    pub fn disk_image(&self, unit: usize) -> Option<Vec<u8>> {
        self.bus.drives.image(unit).map(<[u8]>::to_vec)
    }

    /// The host has saved the disk's changes: it is clean again.
    pub fn mark_disk_saved(&mut self, unit: usize) {
        if unit < 4 {
            self.bus.drives.clear_dirty(unit);
        }
    }

    /// Write protects the disk in a drive.
    pub fn set_disk_protected(&mut self, unit: usize, protect: bool) {
        if unit < 4 {
            self.bus.drives.set_protected(unit, protect);
        }
    }

    fn identity(&self) -> crate::state::Identity {
        crate::state::Identity {
            model: match self.cfg.model {
                Model::A500 => 0,
                Model::A500Plus => 1,
                Model::A1200 => 2,
                Model::Cd32 => 3,
            },
            region: u8::from(self.cfg.region == crate::Region::Ntsc),
            fast_mode: u8::from(self.cfg.execution == crate::config::Execution::Fast),
            chip_kib: self.cfg.chip_kib,
            kickstart_sha1: crate::state::sha1_of(&self.cfg.kickstart),
        }
    }

    /// The machine's state as an `RCST` envelope (docs: `state.rs`).
    ///
    /// # Errors
    /// The machine has stopped at an access that is not emulated: there is nothing to resume.
    pub fn save_state(&self) -> Result<Vec<u8>, crate::state::StateError> {
        if self.bus.stop.is_some() {
            return Err(crate::state::StateError::Stopped);
        }
        let state = MachineState {
            cpu: self.cpu.clone(),
            half: self.half,
            clocks: self.bus.clocks,
            e_acc: self.bus.e_acc,
            cc_acc: self.bus.cc_acc,
            frames: self.bus.frames,
            bus: self.bus.snapshot(),
        };
        // the CD32's payload has its own parts after the rest; the other models' is as it always was
        let payload = match &self.bus.cd32 {
            Some(c) => crate::state::encode_payload(&(state, c.snapshot())),
            None => crate::state::encode_payload(&state),
        };
        Ok(crate::state::encode(&self.identity(), &payload))
    }

    /// Replaces the running machine with a saved state. Nothing changes when the state is refused.
    ///
    /// # Errors
    /// The first thing that does not fit, by name (`StateError`).
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), crate::state::StateError> {
        let payload = crate::state::decode(bytes, &self.identity())?;
        let (s, cd32): (MachineState, _) = match &self.bus.cd32 {
            Some(c) => {
                let (s, extra): (MachineState, crate::cd32::Cd32State) =
                    crate::state::decode_payload(payload)?;
                let c = c
                    .restored(extra, s.bus.cc_total)
                    .map_err(crate::state::StateError::Payload)?;
                (s, Some(Box::new(c)))
            }
            None => (crate::state::decode_payload(payload)?, None),
        };
        if !self.cpu.same_kind(&s.cpu) {
            return Err(crate::state::StateError::Payload(
                "the processor differs".into(),
            ));
        }
        self.bus
            .restore(s.bus)
            .map_err(crate::state::StateError::Payload)?;
        self.bus.cd32 = cd32;
        self.cpu = s.cpu;
        self.half = s.half;
        self.bus.clocks = s.clocks;
        self.bus.e_acc = s.e_acc;
        self.bus.cc_acc = s.cc_acc;
        self.bus.frames = s.frames;
        // the interrupt sample and the clocks run inside an instruction are not part of a state (it is taken between instructions)
        self.bus.ipl_seen = self.bus.ints.level();
        self.bus.ipl_hold = None;
        self.bus.instr_clk = 0;
        self.bus.instr_done = 0;
        Ok(())
    }

    /// The audio produced since the last call: interleaved stereo 16-bit at `mixer::RATE`.
    pub fn drain_audio(&mut self) -> Vec<i16> {
        self.bus.mixer.drain()
    }

    /// What is held on a joystick port: the adapter resumes its own record from this after a state load.
    #[must_use]
    pub fn joystick_bits(&self, port: usize) -> crate::JoyBits {
        self.bus.ports[port & 1].joy
    }

    /// A key goes down or up (raw Amiga key code; the keyboard queue holds ten codes, fact I4).
    pub fn key_event(&mut self, raw: u8, down: bool) {
        self.bus.key_event(raw, down);
    }

    /// The mouse moves by (dx, dy) counts.
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.bus.mouse_move(dx, dy);
    }

    /// A mouse button (0 left, 1 right, 2 middle).
    pub fn mouse_button(&mut self, button: u8, down: bool) {
        self.bus.mouse_button(button, down);
    }

    /// The joystick on a controller port (0 = mouse port, 1 = joystick port).
    pub fn joystick(&mut self, port: u8, bits: crate::input::JoyBits) {
        self.bus.joystick(port, bits);
    }

    /// Puts a disc in the CD32's drive, or takes it out. Nothing happens on the other models.
    pub fn set_disc(&mut self, disc: Option<crate::Disc>) {
        if let Some(c) = self.bus.cd32.as_mut() {
            c.akiko.drive.set_disc(disc);
        }
    }

    #[must_use]
    pub fn has_disc(&self) -> bool {
        self.bus
            .cd32
            .as_ref()
            .is_some_and(|c| c.akiko.drive.has_disc())
    }

    /// The CD32's save memory (1024 bytes).
    #[must_use]
    pub fn nvram(&self) -> Option<&[u8]> {
        self.bus.cd32.as_ref().map(|c| c.akiko.nvram())
    }

    /// Fills the CD32's save memory from a file.
    ///
    /// # Errors
    /// The file is not 1024 bytes, or the machine has no such memory.
    pub fn load_nvram(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self.bus.cd32.as_mut() {
            Some(c) => c.akiko.load_nvram(bytes),
            None => Err("only the CD32 has a save memory".into()),
        }
    }

    /// The guest has written to the save memory since it was loaded or last saved.
    #[must_use]
    pub fn nvram_changed(&self) -> bool {
        self.bus
            .cd32
            .as_ref()
            .is_some_and(|c| c.akiko.nvram_changed())
    }

    pub fn mark_nvram_saved(&mut self) {
        if let Some(c) = self.bus.cd32.as_mut() {
            c.akiko.mark_nvram_saved();
        }
    }

    /// The CD32 pad on a controller port (0 or 1): its directions, and its buttons as `cd32::pad` names them. Using a pad plugs it in.
    pub fn pad(&mut self, port: u8, directions: crate::input::JoyBits, buttons: u8) {
        let n = usize::from(port & 1);
        self.bus.joystick(port, directions);
        if let Some(c) = self.bus.cd32.as_mut() {
            c.pads[n].present = true;
            c.pads[n].buttons = buttons;
        }
    }

    /// Takes the pad out of the first port, which is then a mouse port.
    pub fn unplug_pad(&mut self) {
        if let Some(c) = self.bus.cd32.as_mut() {
            c.pads[0] = crate::cd32::Pad::default();
        }
    }

    /// The buttons held on a pad.
    #[must_use]
    pub fn pad_buttons(&self, port: usize) -> u8 {
        self.bus
            .cd32
            .as_ref()
            .map_or(0, |c| c.pads[port & 1].buttons)
    }

    /// Sets the clock (Unix seconds, UTC).
    pub fn set_rtc_time(&mut self, unix: i64) {
        self.bus.rtc.set(unix);
    }

    /// The bytes the program sent through the serial port since the last call (nothing is connected to the line).
    pub fn take_serial_out(&mut self) -> Vec<u8> {
        self.bus.uart.take_sent()
    }

    /// Runs one instruction; returns the 68000 clocks it took (0 when the machine is stopped).
    pub fn step(&mut self) -> u32 {
        if self.bus.stop.is_some() {
            return 0;
        }
        let pc0 = self.cpu.pc();
        // where in the E clock's 20 68EC020 clocks this instruction starts, for CIA accesses
        self.bus.e_phase = (2 * self.bus.e_acc as i32 + self.half).rem_euclid(20) as u32;
        self.bus.half = self.half;
        let c = step_cpu(&mut self.cpu, &mut self.bus, &mut self.half)
            + std::mem::take(&mut self.bus.stall);
        self.advance(c);
        if self.bus.stop.is_some() && self.bus.pc_hint == 0 {
            self.bus.pc_hint = pc0;
        }
        c
    }

    /// Brings the rest of the chip side up to the end of the instruction that took `c` clocks (the part before an INTREQR read is already done:
    /// `Bus::catch_up`) and gives the CPU the interrupt level it takes at its next instruction boundary.
    fn advance(&mut self, c: u32) {
        let rest = c.saturating_sub(self.bus.instr_done);
        self.bus.instr_done = 0;
        self.bus.instr_clk = 0;
        if self.bus.catch_up {
            self.bus.ipl_seen = self.bus.advance(rest, true);
            if let Some(l) = self.bus.ipl_hold.take() {
                self.bus.ipl_seen = l;
            }
        } else {
            self.bus.advance(rest, false);
            self.bus.ipl_seen = self.bus.ints.level();
        }
    }

    /// Runs until the next frame boundary (or the machine stops).
    pub fn run_frame(&mut self) {
        let target = self.bus.frames + 1;
        while self.bus.frames < target && self.bus.stop.is_none() {
            if self.step() == 0 {
                break;
            }
        }
    }

    #[must_use]
    pub fn chip_ram(&self) -> &[u8] {
        &self.bus.chip
    }

    /// Reads a byte of the 24-bit address space without side effects (chip, slow and fast RAM and the ROM), for tools.
    #[must_use]
    pub fn peek8(&self, addr: u32) -> u8 {
        self.bus.peek8(addr)
    }

    #[must_use]
    pub fn pc(&self) -> u32 {
        self.cpu.pc()
    }

    /// Development aid: log unknown custom register accesses instead of stopping.
    pub fn set_lax(&mut self) {
        self.bus.lax = Some(std::collections::BTreeMap::new());
    }

    /// The accesses logged in lax mode: what would have stopped the machine, with a count.
    #[must_use]
    pub fn lax_log(&self) -> Option<&std::collections::BTreeMap<String, u64>> {
        self.bus.lax.as_ref()
    }

    /// The raw raster of the last frame drawn: `RASTER_W` x `RASTER_H` pixels of 0x00RRGGBB.
    #[must_use]
    pub fn raster(&self) -> &[u32] {
        &self.bus.raster
    }

    /// The video standard.
    #[must_use]
    pub fn model(&self) -> Model {
        self.bus.model
    }

    #[must_use]
    pub fn region(&self) -> crate::Region {
        self.bus.beam.region()
    }

    /// The canvas size: 720 x 287 (PAL) or 720 x 242 (NTSC).
    #[must_use]
    pub fn frame_size(&self) -> (usize, usize) {
        if let Some(v) = self.programmed_view() {
            let scale = if self.shres_shown() { 2 } else { 1 };
            let fields = if self.bus.interlaced { 2 } else { 1 };
            return (scale * 4 * v.clocks, fields * v.lines);
        }
        let (w, h) = match self.bus.beam.region() {
            crate::Region::Pal => (CANVAS_W, CANVAS_H),
            crate::Region::Ntsc => (CANVAS_W, CANVAS_H_NTSC),
        };
        // An interlaced picture is woven from the two fields: twice the lines (fact V9).
        let w = if self.shres_shown() { 2 * w } else { w };
        (w, if self.bus.interlaced { 2 * h } else { h })
    }

    /// Whether the program set up a screen mode of its own (BEAMCON0 VARBEAMEN, fact V25).
    #[must_use]
    pub fn programmable_mode(&self) -> bool {
        self.bus.beam.programmed().is_some()
    }

    /// The part of a programmable mode's raster outside the blanking the program set (fact V27); `None` in the standard modes.
    fn programmed_view(&self) -> Option<View> {
        let p = self.bus.beam.programmed()?;
        let reg = |o: usize| usize::from(self.bus.shadow[o / 2]);
        let line = usize::from(p.htotal) + 1;
        // HBSTOP to HBSTRT, which may be on the next line; the standard modes' left edge when they make no sense
        let (start, stop) = (reg(0x1C6) & 0xFF, reg(0x1C4) & 0xFF);
        let clocks = (stop + line).saturating_sub(start) % line;
        let (x0, clocks) = if start < line && clocks >= (line / 2).max(1) {
            (start, clocks)
        } else {
            let x0 = 0x1E.min(line / 4);
            (x0, line - x0)
        };
        // VBSTOP to VBSTRT, likewise, when BEAMCON0's VARVBEN (bit 12) says so
        let frame = usize::from(p.vtotal) + 1;
        let (start, stop) = (reg(0x1CE) & 0x7FF, reg(0x1CC) & 0x7FF);
        let stop = if stop > start { stop.min(frame) } else { frame };
        let own = self.bus.shadow[0x1DC / 2] & 0x1000 != 0;
        let (y0, lines) = if own && start < stop && stop - start >= frame / 2 {
            (start, stop - start)
        } else {
            let y0 = CANVAS_Y0.min(frame / 8);
            (y0, frame - y0)
        };
        Some(View {
            line,
            x0,
            clocks,
            y0,
            lines,
        })
    }

    /// The picture of a programmable mode: the raster inside `v`, the fields of an interlaced one woven.
    fn programmed_frame(&self, v: &View) -> Vec<u32> {
        let b = &self.bus;
        let scale = if self.shres_shown() { 2 } else { 1 };
        let fields = if b.interlaced { 2 } else { 1 };
        let mut out = Vec::with_capacity(scale * 4 * v.clocks * fields * v.lines);
        for y in 0..fields * v.lines {
            let latest = fields == 1 || (y % 2 == 0) == b.beam.lof();
            let (r, wide, wide_lines) = if latest {
                (&b.raster, &b.raster_shres, &b.shres_lines)
            } else {
                (&b.raster_prev, &b.raster_shres_prev, &b.shres_lines_prev)
            };
            let row = v.y0 + y / fields;
            for c in v.x0..v.x0 + v.clocks {
                // past the end of the line the picture goes on on the next one (fact D4)
                let (row, c) = (row + c / v.line, c % v.line);
                let at = (row * b.raster_clocks + c) * 4;
                for sx in 0..4 * scale {
                    out.push(if scale == 2 && wide_lines.get(row) == Some(&true) {
                        wide.get(2 * at + sx).copied().unwrap_or(0)
                    } else {
                        r.get(at + sx / scale).copied().unwrap_or(0)
                    });
                }
            }
        }
        out
    }

    /// Whether the picture has super-hires lines, and so is twice as wide.
    fn shres_shown(&self) -> bool {
        self.bus.shres_lines.contains(&true)
            || (self.bus.interlaced && self.bus.shres_lines_prev.contains(&true))
    }

    /// The 68000 clock in Hz (PAL 7 093 790, NTSC 7 159 090: twice the colour clock) and the clocks of one frame (PAL 142 102, NTSC 119 664: 263 lines, fact I17).
    #[must_use]
    pub fn clock_and_frame(&self) -> (u32, u32) {
        // the clock is the board's; the frame follows the beam's timing, which BEAMCON0 can change
        let clock = match self.bus.beam.region() {
            crate::Region::Pal => 7_093_790,
            crate::Region::Ntsc => 7_159_090,
        };
        let frame = match (self.bus.beam.programmed(), self.bus.beam.timing()) {
            // two 68000 clocks a colour clock; the bound keeps a senseless setting from asking the host for thousands of frames a second
            (Some(p), _) => {
                let halves = 4 * (u32::from(p.htotal) + 1) + 2 * u32::from(p.long_lines);
                (halves / 2 * (u32::from(p.vtotal) + 1 + u32::from(self.bus.beam.lof())))
                    .max(MIN_FRAME)
            }
            (None, crate::Region::Pal) => 142_102,
            (None, crate::Region::Ntsc) => 119_664,
        };
        (clock, frame)
    }

    /// The picture as the reference core's canvas shows it (facts D1-D3): `CANVAS_W` x `CANVAS_H` pixels of 0x00RRGGBB, the raster cut at
    /// (`CANVAS_X0`, `CANVAS_Y0`) with the line wrapping at the right edge.
    #[must_use]
    pub fn frame(&self) -> Vec<u32> {
        use crate::custom::{RASTER_H, RASTER_W};
        if let Some(v) = self.programmed_view() {
            return self.programmed_frame(&v);
        }
        let (_, h) = self.frame_size();
        let y0 = match self.bus.beam.region() {
            crate::Region::Pal => CANVAS_Y0,
            crate::Region::Ntsc => CANVAS_Y0_NTSC,
        };
        let lace = self.bus.interlaced;
        let scale = if self.shres_shown() { 2 } else { 1 };
        let mut out = Vec::with_capacity(scale * CANVAS_W * h);
        let short_lines = match self.bus.beam.region() {
            crate::Region::Pal => 312,
            crate::Region::Ntsc => 262,
        };
        for y_out in 0..h {
            let y = y_out;
            // The field in `raster` is the one the beam's LOF describes: the long field fills the even output lines.
            let latest = !lace || (y % 2 == 0) == self.bus.beam.lof();
            let (r, wide, wide_lines) = if latest {
                (
                    &self.bus.raster,
                    &self.bus.raster_shres,
                    &self.bus.shres_lines,
                )
            } else {
                (
                    &self.bus.raster_prev,
                    &self.bus.raster_shres_prev,
                    &self.bus.shres_lines_prev,
                )
            };
            let y = if lace { y / 2 } else { y };
            let ry = (y + y0) % RASTER_H;
            // The short field has one line less: the last canvas line of the field is blank (fact V9).
            let blank = lace && ry == short_lines && y_out % 2 == 1;
            // NTSC timing on a PAL chip draws fewer lines than the canvas has: the rest stay blank.
            let past = self.bus.beam.timing() != self.bus.beam.region()
                && ry >= usize::from(self.bus.beam.frame_lines());
            let blank = blank || past;
            for sx in 0..scale * CANVAS_W {
                let x = sx / scale;
                // The reference's OCS A500 shows two black right-most columns (fact D3, [O]; its cause is not known); the ECS A500 Plus does not.
                out.push(
                    if blank || (x >= CANVAS_W - 2 && self.bus.model == crate::config::Model::A500)
                    {
                        0
                    } else {
                        let at = ry * RASTER_W + x + CANVAS_X0;
                        // Past the end of the line the A1200's picture continues on the next line (fact D4); the others wrap on the same line (D1).
                        let at = if self.bus.model.is_aga() {
                            at % (RASTER_W * RASTER_H)
                        } else {
                            ry * RASTER_W + (x + CANVAS_X0) % RASTER_W
                        };
                        if scale == 2 && wide_lines[at / RASTER_W] {
                            wide[2 * at + sx % 2]
                        } else {
                            r[at]
                        }
                    },
                );
            }
        }
        out
    }

    #[must_use]
    pub fn cia_dump(&self) -> String {
        format!(
            "A: {}
B: {}",
            self.bus.cia_a.dump(),
            self.bus.cia_b.dump()
        )
    }

    pub fn set_trace_cia(&mut self) {
        self.bus.trace_cia = true;
    }

    /// A one-line summary of the display state, for debugging.
    #[must_use]
    pub fn debug_state(&self) -> String {
        let b = &self.bus;
        format!(
            "DMACON ${:04X} BPLCON0 ${:04X} BPU {} DIW ${:04X}/${:04X} DDF ${:04X}/${:04X} BPL1PT ${:05X} COPPC ${:05X} copper halted {} COLOR00 ${:03X} COLOR01 ${:03X} INTENA ${:04X} INTREQ ${:04X} ipl {} sr ${:04X} BPLCON3 ${:04X} BPLCON4 ${:04X} FMODE ${:04X} PT ${:05X} ${:05X} ${:05X} MOD {}/{}",
            b.dmacon.raw(),
            b.bitplane.bplcon0,
            b.bitplane.planes(),
            b.bitplane.diwstrt,
            b.bitplane.diwstop,
            b.bitplane.ddfstrt,
            b.bitplane.ddfstop,
            b.bitplane.pointer(0),
            b.copper.pc(),
            b.copper.halted(),
            b.denise.color(0),
            b.denise.color(1),
            b.ints.intenar(),
            b.ints.intreqr(),
            b.ints.level(),
            self.cpu.sr(),
            b.shadow[0x106 / 2],
            b.shadow[0x10C / 2],
            b.shadow[0x1FC / 2],
            b.bitplane.pointer(0),
            b.bitplane.pointer(1),
            b.bitplane.pointer(2),
            b.bitplane.modulos().0,
            b.bitplane.modulos().1
        )
    }

    #[must_use]
    pub fn frames(&self) -> u64 {
        self.bus.frames
    }

    #[must_use]
    pub fn stopped(&self) -> Option<&str> {
        self.bus.stop.as_deref()
    }

    /// A bounded report for the stop, if any.
    #[must_use]
    pub fn take_stop_report(&mut self) -> Option<String> {
        let what = self.bus.stop.clone()?;
        Some(format!(
            "amiga stopped: {what}\n  pc ${:06X} (the instruction that stopped it), frame {}, cpu clocks {}\n  unmapped reads {}, writes {}\n  INTENA ${:04X} INTREQ ${:04X} overlay {}",
            self.bus.pc_hint,
            self.bus.frames,
            self.bus.clocks,
            self.bus.unmapped_reads,
            self.bus.unmapped_writes,
            self.bus.ints.intenar(),
            self.bus.ints.intreqr(),
            self.bus.overlay()
        ))
    }
}
