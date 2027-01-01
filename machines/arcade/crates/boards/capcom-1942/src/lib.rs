//! The Capcom 1942 arcade board (facts A1-A26 in `machines/arcade/docs/hardware-facts.md`): two Z80s at 3 MHz, two
//! AY-3-8910s, and interrupts that a PROM raises on fixed scan lines. Time is counted in main CPU clocks.
#![forbid(unsafe_code)]

mod bus;
mod sound;
mod state;
mod video;

pub use bus::Bus;
pub use sound::{RATE, Sound};
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;

/// The clock of each Z80 (A1).
pub const MASTER_HZ: u64 = 3_000_000;
pub const LINE_CLOCKS: u64 = 192;
pub const LINES: u64 = 262;
pub const FRAME_CLOCKS: u64 = LINE_CLOCKS * LINES;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 3] = ["background", "sprites", "text"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 4] = ["video", "latch", "ay1", "ay2"];
#[cfg(feature = "debug")]
pub(crate) const LOG_VIDEO: u8 = 0;
#[cfg(feature = "debug")]
pub(crate) const LOG_LATCH: u8 = 1;
#[cfg(feature = "debug")]
pub(crate) const LOG_AY1: u8 = 2;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Capcom1942 {
    pub cpu: z80::Cpu,
    pub audio_cpu: z80::Cpu,
    pub bus: Bus,
    pub sound: Sound,
    #[serde(skip)]
    video: video::Video,
    /// Main CPU clocks since power-on.
    clock: u64,
    /// The clock at which the next scan line starts.
    next_line_at: u64,
    line: u16,
}

impl Capcom1942 {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.video.hidden_layers = hidden;
    }

    /// The chips whose register writes this board can log.
    #[cfg(feature = "debug")]
    pub fn log_chips(&self) -> &'static [&'static str] {
        &LOG_CHIPS
    }

    /// The write logs of the two sides.
    #[cfg(feature = "debug")]
    fn write_logs(&mut self) -> [&mut write_log::ClockLog; 2] {
        [&mut self.bus.write_log, &mut self.sound.write_log]
    }

    /// Logs the register writes of these chips from now on; none switches it off.
    #[cfg(feature = "debug")]
    pub fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
        let chips = self.log_chips();
        self.write_logs()
            .into_iter()
            .try_for_each(|log| log.enable(chips, wanted))
    }

    /// The writes since the last call, in order of time. The position in a line is in clocks of the main CPU.
    #[cfg(feature = "debug")]
    pub fn take_write_log(&mut self) -> Vec<write_log::Entry> {
        let beam = write_log::Beam {
            line: self.line,
            start: self.next_line_at - LINE_CLOCKS,
            line_clocks: LINE_CLOCKS,
            lines: LINES,
        };
        write_log::ClockLog::merge(&mut self.write_logs(), beam)
    }

    /// A board with the game's regions; a region that is missing or too short is an error.
    pub fn new(regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let region = |name: &str, len: usize| -> Result<std::sync::Arc<Vec<u8>>, String> {
            match regions.get(name) {
                Some(r) if r.len() >= len => Ok(std::sync::Arc::new(r.clone())),
                _ => Err(format!("the game has no {len:#X} byte region \"{name}\"")),
            }
        };
        let mut machine = Capcom1942 {
            cpu: z80::Cpu::new(),
            audio_cpu: z80::Cpu::new(),
            bus: Bus::new(region("maincpu", 0x20000)?, region("irqprom", 0x100)?),
            sound: Sound::new(region("audiocpu", 0x4000)?),
            video: video::Video::new(
                region("gfx1", 0x2000)?,
                region("gfx2", 0xC000)?,
                region("gfx3", 0x10000)?,
                &region("palproms", 0x300)?,
                region("charprom", 0x100)?,
                region("tileprom", 0x100)?,
                region("sprprom", 0x100)?,
            ),
            clock: 0,
            next_line_at: 0,
            line: (LINES - 1) as u16,
        };
        machine.start_lines();
        Ok(machine)
    }

    /// Starts every line the clock has reached; `true` when line 0 was one of them.
    fn start_lines(&mut self) -> bool {
        let mut frame = false;
        while self.clock >= self.next_line_at {
            self.line = (self.line + 1) % LINES as u16;
            self.next_line_at += LINE_CLOCKS;
            frame |= self.line == 0;
            if usize::from(self.line) == video::BLANK {
                self.video.draw(&self.bus);
            }
            let irq = self.bus.irq_prom(self.line);
            if irq & 8 != 0 {
                self.bus.raise_irq(0xC7 | ((irq << 3) & 0x18));
            }
            if irq & 4 != 0 {
                self.sound.raise_irq();
            }
        }
        frame
    }

    /// One main CPU instruction, with the sound CPU and the chips brought up to it. Returns its clocks and whether a
    /// frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        if self.bus.irq_pending() {
            self.cpu.request_interrupt();
        }
        #[cfg(feature = "debug")]
        {
            self.bus.log_at = self.clock;
        }
        let cycles = u64::from(self.cpu.step(&mut self.bus));
        self.clock += cycles;
        for (latch, value) in self.bus.take_latch_writes() {
            self.sound.latches[latch] = value;
        }
        let held = self.bus.sound_held();
        self.sound.run_to(&mut self.audio_cpu, self.clock, held);
        (cycles as u32, self.start_lines())
    }

    /// The scan line being drawn, 0-261.
    pub fn line(&self) -> u16 {
        self.line
    }

    /// A byte of the main CPU's address space, without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }

    /// Writes a byte of video, sprite or work RAM for a debugger; `false` anywhere else, where a write would be lost or
    /// would drive the hardware.
    pub fn poke(&mut self, addr: u16, value: u8) -> bool {
        self.bus.poke(addr, value)
    }

    /// A byte of the sound CPU's address space, without side effects.
    pub fn audio_peek(&self, addr: u16) -> u8 {
        self.sound.peek(addr)
    }

    /// Presses or releases a cabinet control; `false` for a name the board does not have.
    pub fn set_key(&mut self, key: &str, down: bool) -> bool {
        self.bus.set_key(key, down)
    }

    /// The picture: width, height and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        self.video.render_rgb()
    }

    pub fn set_dips(&mut self, a: u8, b: u8) {
        self.bus.dips = [a, b];
    }

    /// The mono sound since the last call, at [`sound::RATE`].
    pub fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.sound.samples)
    }
}
