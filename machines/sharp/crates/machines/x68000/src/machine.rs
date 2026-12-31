//! The machine: the processor on the bus, disks, input, picture and states.

use crate::bus::Bus;
use crate::config::{Config, Execution, Model};
use crate::state::{self, Identity, StateError};
use m68k::Processor;
use x68k_floppy::Floppy;

#[cfg(feature = "debug")]
pub use crate::io::LAYERS;
pub use crate::io::LOG_CHIPS;

#[derive(serde::Serialize)]
struct SavedRef<'a> {
    cpu: &'a Processor,
    turn: u32,
    bus: &'a Bus,
}

#[derive(serde::Deserialize)]
struct Saved {
    cpu: Processor,
    turn: u32,
    bus: Bus,
}

/// What is held on a joystick port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Joystick {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub a: bool,
    pub b: bool,
}

#[derive(Clone)]
pub struct X68000 {
    cpu: Processor,
    bus: Bus,
    cfg: Config,
    /// Instructions run, for DMA that takes a share of the bus.
    turn: u32,
}

fn new_cpu(cfg: &Config, bus: &mut Bus) -> Processor {
    let mut cpu = match cfg.model {
        Model::X68000 => Processor::new(m68k::Model::M68000),
        Model::X68030 => {
            // the 68EC030: no memory management, and the machine decodes 24 address lines (fact C2)
            let mut c = m68k::Cpu::new(m68k::Model::M68030);
            c.address_mask = 0x00FF_FFFF;
            Processor::M68k(Box::new(c))
        }
    };
    bus.booting = true;
    cpu.reset(bus);
    bus.booting = false;
    cpu
}

impl X68000 {
    /// # Errors
    /// What in the configuration does not fit.
    pub fn new(cfg: Config) -> Result<Self, String> {
        cfg.check()?;
        let mut bus = Bus::new(&cfg);
        let cpu = new_cpu(&cfg, &mut bus);
        Ok(Self {
            cpu,
            bus,
            cfg,
            turn: 0,
        })
    }

    /// Power off and on. The disks stay in their drives and the battery-backed memory keeps its contents.
    pub fn power_cycle(&mut self) {
        self.cfg.sram = Some(self.bus.sram.clone());
        let mut bus = Bus::new(&self.cfg);
        bus.sram_dirty = self.bus.sram_dirty;
        std::mem::swap(&mut bus.fdc, &mut self.bus.fdc);
        std::mem::swap(&mut bus.ejected, &mut self.bus.ejected);
        bus.fdc.reset();
        let seconds = self
            .bus
            .rtc
            .seconds(self.bus.now, u64::from(self.bus.cpu_hz));
        bus.rtc.set_time(seconds, 0, true);
        #[cfg(feature = "debug")]
        {
            bus.write_log = std::mem::take(&mut self.bus.write_log);
        }
        self.bus = bus;
        self.bus.update_ready();
        self.cpu = new_cpu(&self.cfg, &mut self.bus);
    }

    #[must_use]
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Runs one instruction, or one DMA operand that keeps the processor off the bus. Returns the processor clocks it took.
    pub fn step(&mut self) -> u32 {
        let start = self.bus.now;
        self.turn = self.turn.wrapping_add(1);
        if !self.bus.own_dma(self.turn) {
            self.cpu.set_ipl(self.bus.interrupt_level());
            if let Processor::M68k(c) = &self.cpu {
                self.bus.clock030.begin(c.cacr);
            }
            let n = self.cpu.step(&mut self.bus);
            if let Processor::M68k(c) = &self.cpu {
                self.bus.now += u64::from(if !c.stopped && !c.halted {
                    self.bus.clock030.finish(c.pc)
                } else {
                    n
                });
            }
        }
        if self.bus.now == start {
            // a halted processor still lets time pass
            self.bus.now += 4;
        }
        self.bus.catch_up();
        (self.bus.now - start) as u32
    }

    /// The display period ended since the last call.
    pub fn take_frame_end(&mut self) -> bool {
        self.bus.take_frame_end()
    }

    pub fn run_frame(&mut self) {
        loop {
            self.step();
            if self.take_frame_end() {
                return;
            }
        }
    }

    #[must_use]
    pub fn frames(&self) -> u64 {
        self.bus.frames
    }

    #[must_use]
    pub fn clock_hz(&self) -> u32 {
        self.bus.cpu_hz
    }

    /// The last frame's length in processor clocks.
    #[must_use]
    pub fn frame_clocks(&self) -> u32 {
        self.bus.frame_clocks.clamp(1, u64::from(u32::MAX)) as u32
    }

    /// The processor has stopped for good (a fault while it handled a fault).
    #[must_use]
    pub fn halted(&self) -> bool {
        match &self.cpu {
            Processor::M68000(c) => c.run_state() == m68k::m68000::RunState::Halted,
            Processor::M68k(c) => c.halted,
        }
    }

    // ---- picture and sound ----

    #[must_use]
    pub fn frame_size(&self) -> (usize, usize) {
        self.bus.video.size()
    }

    /// The last complete picture as RGB bytes: each 5-bit component with the shared lowest bit, under the contrast (fact V10).
    #[must_use]
    pub fn frame_rgb(&self) -> Vec<u8> {
        let (w, h) = self.frame_size();
        let mut level = [0u8; 64];
        for (i, l) in level.iter_mut().enumerate() {
            *l = (i as u32 * 255 * u32::from(self.bus.contrast) / (63 * 15)) as u8;
        }
        let mut out = Vec::with_capacity(3 * w * h);
        for y in 0..h {
            for &c in self.bus.video.line(y) {
                let part = |shift: u16| level[usize::from((c >> shift & 31) << 1 | c & 1)];
                out.extend([part(6), part(11), part(1)]);
            }
        }
        out
    }

    /// The sound since the last call: interleaved stereo at `RATE`.
    pub fn drain_audio(&mut self) -> Vec<i16> {
        self.bus.drain_audio()
    }

    // ---- input ----

    /// A key by its code (`keyboard::KEYS`).
    pub fn key(&mut self, code: u8, down: bool) {
        self.bus.keyboard.key(code, down);
        self.bus.wake();
    }

    pub fn joystick(&mut self, port: usize, j: Joystick) {
        let bits = [j.up, j.down, j.left, j.right, false, j.a, j.b];
        self.bus.joy[port & 1] = bits
            .iter()
            .enumerate()
            .fold(0xFF, |v, (i, on)| v & !(u8::from(*on) << i));
    }

    #[must_use]
    pub fn joystick_held(&self, port: usize) -> Joystick {
        let on = |i: u8| self.bus.joy[port & 1] >> i & 1 == 0;
        Joystick {
            up: on(0),
            down: on(1),
            left: on(2),
            right: on(3),
            a: on(5),
            b: on(6),
        }
    }

    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        self.bus.mouse_move(dx, dy);
    }

    /// Mouse button 0 (left) or 1 (right).
    pub fn mouse_button(&mut self, button: u8, down: bool) {
        let bit = 1 << (button & 1);
        let b = &mut self.bus.mouse.buttons;
        *b = if down { *b | bit } else { *b & !bit };
    }

    /// The INTERRUPT switch on the front.
    pub fn interrupt_switch(&mut self) {
        self.bus.nmi = true;
    }

    /// The program asked the power supply to switch off (a Human68k shut-down).
    #[must_use]
    pub fn powered_off(&self) -> bool {
        self.bus.power_off == 3
    }

    // ---- disks and battery memory ----

    /// Puts a disk in drive `unit` (0-3); `changed` raises the drive interrupt as a hand putting it in does.
    ///
    /// # Errors
    /// The file is no disk image this machine reads.
    pub fn insert_disk(
        &mut self,
        unit: usize,
        name: Option<&str>,
        bytes: &[u8],
        changed: bool,
    ) -> Result<(), String> {
        if unit >= upd72065::UNITS {
            return Err(format!("there is no drive {unit}"));
        }
        let disk = Floppy::parse(name, bytes)?;
        self.bus.insert(unit, disk, changed);
        Ok(())
    }

    /// Takes the disk out.
    pub fn eject_disk(&mut self, unit: usize) {
        if unit < upd72065::UNITS {
            self.bus.eject(unit);
        }
    }

    pub fn protect_disk(&mut self, unit: usize, on: bool) {
        if let Some(d) = self.bus.fdc.disk_mut(unit) {
            d.write_protected = on;
        }
    }

    fn disk(&self, unit: usize) -> Option<&Floppy> {
        self.bus
            .fdc
            .disk(unit)
            .or(self.bus.ejected.get(unit)?.as_ref())
    }

    /// The disk's image as its file would be now.
    ///
    /// # Errors
    /// The image's format cannot hold what the program wrote.
    pub fn disk_image(&self, unit: usize) -> Option<Result<Vec<u8>, String>> {
        self.disk(unit).map(Floppy::to_bytes)
    }

    /// The program wrote to the disk since it went in or was last saved.
    #[must_use]
    pub fn disk_dirty(&self, unit: usize) -> bool {
        unit < upd72065::UNITS && (self.bus.ejected[unit].is_some() || self.bus.fdc.dirty(unit))
    }

    pub fn mark_disk_saved(&mut self, unit: usize) {
        if unit < upd72065::UNITS {
            self.bus.fdc.mark_saved(unit);
            self.bus.ejected[unit] = None;
        }
    }

    /// The battery-backed memory.
    #[must_use]
    pub fn sram(&self) -> &[u8] {
        &self.bus.sram
    }

    /// The battery-backed memory has changed since the last call.
    pub fn take_sram_dirty(&mut self) -> bool {
        std::mem::take(&mut self.bus.sram_dirty)
    }

    // ---- debugger and tests ----

    /// D0-D7, A0-A7, SR, PC.
    #[must_use]
    pub fn registers(&self) -> ([u32; 8], [u32; 8], u16, u32) {
        let (d, a) = self.cpu.registers();
        (d, a, self.cpu.sr(), self.cpu.pc())
    }

    #[must_use]
    pub fn cpu(&self) -> &Processor {
        &self.cpu
    }

    pub fn cpu_mut(&mut self) -> &mut Processor {
        &mut self.cpu
    }

    #[must_use]
    pub fn pc(&self) -> u32 {
        self.cpu.pc()
    }

    /// Jumps; the 68000's two prefetched words are fetched again.
    pub fn set_pc(&mut self, pc: u32) {
        let word = |a: u32| u16::from(self.peek(a)) << 8 | u16::from(self.peek(a.wrapping_add(1)));
        let queue = [word(pc), word(pc.wrapping_add(2))];
        self.cpu.set_pc(pc);
        if let Processor::M68000(c) = &mut self.cpu {
            c.set_prefetch(queue);
        }
    }

    /// Sets a register by its name (D0-D7, A0-A7, PC); false for any other name.
    pub fn set_register(&mut self, name: &str, value: u32) -> bool {
        let name = name.to_ascii_uppercase();
        if name == "PC" {
            self.set_pc(value);
            return true;
        }
        let (kind, n) = match (
            name.get(..1),
            name.get(1..).and_then(|n| n.parse::<usize>().ok()),
        ) {
            (Some(k), Some(n)) if n < 8 => (k, n),
            _ => return false,
        };
        let system = self.cpu.sr() & 0x2000 != 0;
        match (&mut self.cpu, kind) {
            (Processor::M68000(c), "D") => c.d[n] = value,
            (Processor::M68k(c), "D") => c.d[n] = value,
            (Processor::M68000(c), "A") if n < 7 => c.a[n] = value,
            (Processor::M68000(c), "A") if system => c.ssp = value,
            (Processor::M68000(c), "A") => c.usp = value,
            (Processor::M68k(c), "A") => c.a[n] = value,
            _ => return false,
        }
        true
    }

    /// A byte of the address space without side effects; registers that change when read give $FF.
    #[must_use]
    pub fn peek(&self, a: u32) -> u8 {
        let a = a & 0xFF_FFFF;
        let i = a as usize;
        let part = |w: u16| if a & 1 == 0 { (w >> 8) as u8 } else { w as u8 };
        match a {
            0..0xC0_0000 => self.bus.ram.get(i).copied().unwrap_or(0xFF),
            0xC0_0000..0xE0_0000 => part(self.bus.video.read_graphic(i >> 1 & 0xF_FFFF)),
            0xE0_0000..0xE8_0000 => part(self.bus.video.read_text(i >> 1)),
            0xE8_0000..0xE8_0030 => part(self.bus.video.crtc((i & 0x3F) >> 1)),
            0xE8_2000..0xE8_2400 => part(self.bus.video.read_palette((i & 0x3FF) >> 1)),
            0xE8_2400..0xE8_2700 => part(self.bus.video.control((i >> 8 & 7) - 4)),
            0xE8_4000..0xE8_4100 => self.bus.dmac.read(a as u8),
            0xE8_8000..0xE8_8030 if a & 1 == 1 => self.bus.mfp.peek((a >> 1 & 31) as u8),
            0xEB_0000..0xEC_0000 => self
                .bus
                .video
                .read_sprite(i >> 1 & 0x7FFF)
                .map_or(0xFF, part),
            0xED_0000..0xED_4000 => self.bus.sram[i & 0x3FFF],
            0xF0_0000..0xFC_0000 => self.bus.cg[i - 0xF0_0000],
            0xFE_0000.. => self.bus.ipl[i & 0x1_FFFF],
            _ => 0xFF,
        }
    }

    /// Writes a byte of a memory without side effects. False where there is none.
    pub fn poke(&mut self, a: u32, v: u8) -> bool {
        let a = a & 0xFF_FFFF;
        let i = a as usize;
        let (w, lanes) = if a & 1 == 0 {
            (u16::from(v) << 8, 0xFF00)
        } else {
            (u16::from(v), 0xFF)
        };
        match a {
            0..0xC0_0000 => match self.bus.ram.get_mut(i) {
                Some(b) => *b = v,
                None => return false,
            },
            0xC0_0000..0xE0_0000 => self.bus.video.write_graphic(i >> 1 & 0xF_FFFF, w, lanes),
            0xE8_2000..0xE8_2400 => self.bus.video.write_palette((i & 0x3FF) >> 1, w, lanes),
            0xEB_0000..0xEC_0000 => self.bus.video.write_sprite(i >> 1 & 0x7FFF, w, lanes),
            0xED_0000..0xED_4000 => self.bus.sram[i & 0x3FFF] = v,
            _ => return false,
        }
        true
    }

    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.bus.ram
    }

    /// The raster line and the processor clocks into it.
    #[must_use]
    pub fn beam(&self) -> (u32, u32) {
        self.bus.beam()
    }

    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.bus.video.hidden_layers = hidden;
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.bus.write_log
    }

    /// The chips for the debugger's dumps: name, fields, raw registers.
    #[allow(clippy::type_complexity)] // three plain columns
    #[must_use]
    pub fn chip_dumps(&self) -> Vec<(&'static str, Vec<(&'static str, u64)>, Vec<u8>)> {
        let b = &self.bus;
        let words =
            |w: &mut dyn Iterator<Item = u16>| w.flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
        let (w, h) = b.video.size();
        let (line, clock) = b.beam();
        vec![
            (
                "crtc",
                vec![
                    ("line", line.into()),
                    ("clock", clock.into()),
                    ("width", w as u64),
                    ("height", h as u64),
                    ("frame", b.frames),
                ],
                words(&mut (0..24).map(|n| b.video.crtc(n))),
            ),
            (
                "video",
                vec![("contrast", b.contrast.into())],
                words(&mut (0..3).map(|n| b.video.control(n))),
            ),
            (
                "palette",
                Vec::new(),
                words(&mut (0..512).map(|n| b.video.read_palette(n))),
            ),
            (
                "sprites",
                vec![("control", b.video.read_sprite(0x404).unwrap_or(0).into())],
                words(
                    &mut (0..0x200)
                        .chain(0x400..0x409)
                        .map(|n| b.video.read_sprite(n).unwrap_or(0)),
                ),
            ),
            (
                "dmac",
                Vec::new(),
                (0..=255).map(|n| b.dmac.read(n)).collect(),
            ),
            (
                "mfp",
                vec![("irq", b.mfp.irq().into())],
                (0..24).map(|n| b.mfp.peek(n)).collect(),
            ),
            (
                "opm",
                vec![("irq", b.opm.irq().into())],
                b.opm.registers().to_vec(),
            ),
            (
                "adpcm",
                vec![
                    ("playing", b.adpcm.playing().into()),
                    ("level", b.adpcm.output() as i64 as u64),
                ],
                Vec::new(),
            ),
            (
                "fdc",
                vec![
                    ("status", b.fdc.status().into()),
                    ("motor", b.drives.motor.into()),
                    ("cylinder0", b.fdc.cylinder(0).into()),
                    ("cylinder1", b.fdc.cylinder(1).into()),
                ],
                Vec::new(),
            ),
            (
                "ppi",
                Vec::new(),
                vec![b.joy[0], b.joy[1], b.ppi_c, b.ppi_mode],
            ),
        ]
    }

    // ---- states ----

    pub fn identity(&self) -> Identity {
        Identity {
            model: u8::from(self.cfg.model == Model::X68030),
            fast_mode: u8::from(self.cfg.execution == Execution::Fast),
            cpu_hz: self.cfg.cpu_hz,
            ram_mib: self.cfg.ram_mib,
            ipl_sha1: state::sha1_of(&self.cfg.ipl),
        }
    }

    /// The machine as an `RCST` envelope (`state.rs`), disks included.
    #[must_use]
    pub fn save_state(&self) -> Vec<u8> {
        let payload = state::encode_payload(&SavedRef {
            cpu: &self.cpu,
            turn: self.turn,
            bus: &self.bus,
        });
        state::encode(&self.identity(), &payload)
    }

    /// Replaces the running machine with a saved one. Nothing changes when the state is refused.
    ///
    /// # Errors
    /// The first thing that does not fit, by name.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let payload = state::decode(bytes, &self.identity())?;
        let mut s: Saved = state::decode_payload(payload)?;
        if !self.cpu.same_kind(&s.cpu) {
            return Err(StateError::Payload("the processor differs".into()));
        }
        s.bus.adopt(&mut self.bus).map_err(StateError::Payload)?;
        self.cpu = s.cpu;
        self.turn = s.turn;
        self.bus = s.bus;
        Ok(())
    }
}
