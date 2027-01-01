//! Capcom's CPS2 arcade board (facts P1-P43 and C10-C19 in `machines/arcade/docs/hardware-facts.md`): a 68000 at
//! 11.8 MHz runs an encrypted program and the CPS-A and CPS-B video chips; a Z80 at 8 MHz drives the QSound chip.
//!
//! Time is counted in master clocks of 472 MHz, the lowest rate in which the 68000's clock, the Z80's clock and a pixel
//! are all whole.
#![forbid(unsafe_code)]

mod bus;
mod config;
mod state;
mod video;

pub use bus::Bus;
pub use config::{Cabinet, Controls};
pub use cps_qsound::Sound;
pub use cps_video::{HEIGHT, WIDTH};
pub use eeprom_93c46::Eeprom93c46;
pub use qsound::RATE;
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;
use std::sync::Arc;

use m68k::m68000::RunState;
use m68000_irq::{FIRST_INSTRUCTION_AT, e_clock_wait};

pub const MASTER_HZ: u64 = 472_000_000;
/// Master clocks in a clock of the 68000 (11.8 MHz), of the Z80 (8 MHz) and in a pixel (8 MHz).
pub const CLOCK: u64 = 40;
const Z80_CLOCK: u64 = 59;
pub(crate) const PIXEL: u64 = 59;
pub const LINE: u64 = 512 * PIXEL;
pub const LINES: u64 = 262;
/// Master clocks in a frame.
pub const FRAME: u64 = LINE * LINES;
/// The line at which the vertical blank starts.
const VBLANK: u16 = 240;
/// The interrupts, as indices of `Bus::requests`, and the level bit of each (P3).
const VERTICAL_BLANK: usize = 0;
const RASTER: usize = 1;
const LEVEL: [u8; 2] = [2, 4];

pub type M68000 = m68k::m68000::Cpu;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 4] = ["sprites", "scroll1", "scroll2", "scroll3"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 7] = [
    "qsound", "sound-io", "cps-a", "cps-b", "io", "eeprom", "objects",
];
#[cfg(feature = "debug")]
pub(crate) const LOG_CPS_A: u8 = 2;
#[cfg(feature = "debug")]
pub(crate) const LOG_CPS_B: u8 = 3;
#[cfg(feature = "debug")]
pub(crate) const LOG_IO: u8 = 4;
#[cfg(feature = "debug")]
pub(crate) const LOG_EEPROM: u8 = 5;
#[cfg(feature = "debug")]
pub(crate) const LOG_OBJECTS: u8 = 6;
#[cfg(feature = "debug")]
const _: () = assert!(cps_qsound::LOG_QSOUND == 0 && cps_qsound::LOG_SOUND_IO == 1);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cps2 {
    pub cpu: M68000,
    pub audio_cpu: z80::Cpu,
    pub bus: Bus,
    pub sound: Sound,
    /// The game's own parts; a state goes back only into its own game, so they are not in one.
    #[serde(skip)]
    fixed: Option<Fixed>,
    latched: video::Latched,
    /// 68000 clocks since power-on.
    clock: u64,
    /// The master clock at which the next scan line starts.
    next_line: u64,
    line: u16,
    /// The master clock of the raster interrupt on its way.
    raster_at: Option<u64>,
    /// The address of the last instruction run.
    last_pc: u32,
}

#[derive(Clone)]
struct Fixed {
    cabinet: &'static Cabinet,
    video: video::Video,
}

impl Cps2 {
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

    /// The writes since the last call, in order of time. The position in a line is in master clocks.
    #[cfg(feature = "debug")]
    pub fn take_write_log(&mut self) -> Vec<write_log::Entry> {
        let beam = write_log::Beam {
            line: self.line,
            start: self.bus.line_start,
            line_clocks: LINE,
            lines: LINES,
        };
        write_log::ClockLog::merge(&mut self.write_logs(), beam)
    }

    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        if let Some(part) = &mut self.fixed {
            part.video.hidden_layers = hidden;
        }
    }

    /// The board of the game `name` with its ROM regions; an unknown game or a region that is missing or too short is
    /// an error.
    pub fn new(name: &str, regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let cabinet = config::cabinet(name)
            .ok_or_else(|| format!("{name} is not a game this CPS2 board knows"))?;
        let region = |name: &str, len: usize| -> Result<&Vec<u8>, String> {
            match regions.get(name) {
                Some(r) if r.len() >= len => Ok(r),
                _ => Err(format!("the game has no {len:#X} byte region \"{name}\"")),
            }
        };
        let key: &[u8; cps2_crypt::KEY_BYTES] = region("key", cps2_crypt::KEY_BYTES)?
            .first_chunk()
            .expect("the length was checked");
        let rom = region("maincpu", 0x10_0000)?;
        let program = cps2_crypt::Key::new(key).decrypt(rom);
        let chip = qsound::QSound::new(
            region("dsp", qsound::ROM_BYTES)?,
            Arc::new(region("qsound", 1)?.clone()),
        )?;
        let gfx = region("gfx", video::SHUFFLED)?;
        let mut machine = Cps2 {
            cpu: M68000::new(),
            audio_cpu: z80::Cpu::new(),
            bus: Bus::new(Arc::new(rom.clone()), Arc::new(program), cabinet.controls),
            sound: Sound::new(
                Arc::new(region("audiocpu", 1)?.clone()),
                None,
                chip,
                cps_qsound::Timing {
                    master_hz: MASTER_HZ,
                    z80_clock: Z80_CLOCK,
                },
            )?,
            fixed: Some(Fixed {
                cabinet,
                video: video::Video::new(gfx, cabinet),
            }),
            latched: video::Latched::new(),
            clock: FIRST_INSTRUCTION_AT,
            next_line: LINE,
            line: VBLANK,
            raster_at: None,
            last_pc: 0,
        };
        machine.cpu.reset(&mut machine.bus);
        Ok(machine)
    }

    pub fn cabinet(&self) -> &'static Cabinet {
        self.fixed
            .as_ref()
            .expect("only a state being read has none")
            .cabinet
    }

    /// The master clock the 68000 has reached.
    fn now(&self) -> u64 {
        self.clock * CLOCK
    }

    /// Asks for an interrupt at the master clock `at`.
    fn request(&mut self, interrupt: usize, at: u64) {
        self.bus.requests[interrupt].get_or_insert(at.div_ceil(CLOCK));
    }

    fn draw_to(&mut self, line: u16) {
        if let Some(fixed) = &mut self.fixed {
            fixed
                .video
                .draw_to(usize::from(line), &self.bus, &self.latched);
        }
    }

    /// Starts the next scan line; `true` when the vertical blank began, which is where a frame ends.
    fn start_line(&mut self) -> bool {
        let start = self.next_line;
        self.bus.line_start = start;
        self.next_line += LINE;
        self.line = (self.line + 1) % LINES as u16;
        let raster = &mut self.bus.raster;
        if self.line == 0 {
            raster.counters = raster.reloads;
        } else {
            raster.counters = raster.counters.map(|c| c.wrapping_sub(1) & 0x1FF);
        }
        if raster.counters.contains(&0) {
            self.raster_at = Some(start + u64::from(raster.x) * 2 * PIXEL);
        }
        if self.line != VBLANK {
            return false;
        }
        self.draw_to(VBLANK);
        if let Some(fixed) = &mut self.fixed {
            fixed.video.finish(&self.bus.chips);
        }
        // the sprites of the next picture and their order against the layers (P33)
        self.latched
            .objects
            .copy_from_slice(self.bus.shown_objects());
        self.latched.priority = self.bus.output[bus::output::PRIORITY];
        self.request(VERTICAL_BLANK, start);
        self.sound.run_chip(start);
        true
    }

    /// Does what the clock has reached, in order, with the Z80 brought up to each event first (P43). `true` when a
    /// frame ended.
    fn run_events(&mut self) -> bool {
        let mut frame = false;
        loop {
            let raster = self.raster_at.unwrap_or(u64::MAX);
            let next = self.next_line.min(self.sound.next_interrupt).min(raster);
            if next > self.now() {
                return frame;
            }
            self.sound
                .run(&mut self.audio_cpu, &mut self.bus.shared, next);
            if next == raster {
                self.raster_at = None;
                self.draw_to(self.line + 1);
                self.request(RASTER, next);
            } else if next == self.next_line {
                frame |= self.start_line();
            } else {
                self.sound.raise_interrupt();
            }
        }
    }

    /// One 68000 instruction, with the rest of the board brought up to it. Returns its clocks and whether a frame ended
    /// in it.
    pub fn step(&mut self) -> (u32, bool) {
        // a stopped CPU makes no bus cycles and samples all the time
        let sampled = if self.cpu.run_state() == RunState::Stopped {
            u64::MAX
        } else {
            self.bus.cycles.sampled_at()
        };
        let level = std::iter::zip(self.bus.requests, LEVEL)
            .filter(|(request, _)| request.is_some_and(|at| at <= sampled))
            .fold(0, |level, (_, bit)| level | bit);
        self.cpu.set_ipl(level);
        self.last_pc = self.cpu.pc;
        self.bus.cycles.begin(self.clock);
        let requested = self.bus.requests != [None; 2];
        let z80_ran = self.bus.z80_runs;
        let mut cycles = self.cpu.step(&mut self.bus);
        if requested && self.bus.requests == [None; 2] {
            cycles += e_clock_wait(self.clock);
        }
        self.clock += u64::from(cycles);
        let frame = self.now() >= self.next_event() && self.run_events();
        if self.bus.z80_runs != z80_ran {
            let now = self.now();
            self.sound
                .run(&mut self.audio_cpu, &mut self.bus.shared, now);
            self.sound
                .set_running(&mut self.audio_cpu, self.bus.z80_runs, now);
        }
        (cycles, frame)
    }

    fn next_event(&self) -> u64 {
        self.next_line
            .min(self.sound.next_interrupt)
            .min(self.raster_at.unwrap_or(u64::MAX))
    }

    /// A byte of the 68000's address space as a data access reads it, without side effects.
    pub fn peek(&self, addr: u32) -> u8 {
        self.bus.word(addr).to_be_bytes()[(addr & 1) as usize]
    }

    /// A byte as a program fetch reads it: the ROM decrypted.
    pub fn peek_program(&self, addr: u32) -> u8 {
        self.bus.program_word(addr).to_be_bytes()[(addr & 1) as usize]
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else, where a write would be lost or would drive the
    /// hardware.
    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        self.bus.poke(addr, value)
    }

    /// A byte of the Z80's address space, without side effects.
    pub fn audio_peek(&self, addr: u16) -> u8 {
        self.sound.peek(&self.bus.shared, addr)
    }

    /// Presses or releases a cabinet control; `false` for a name the cabinet does not have.
    pub fn set_key(&mut self, key: &str, down: bool) -> bool {
        let Some((port, bit)) = self.cabinet().controls.find(key) else {
            return false;
        };
        let held = &mut self.bus.held[port];
        *held = *held & !(1 << bit) | u16::from(down) << bit;
        true
    }

    /// The cabinet's test switch.
    pub fn set_test_switch(&mut self, on: bool) {
        self.bus.held[2] = self.bus.held[2] & !2 | u16::from(on) << 1;
    }

    /// The CPS-A and CPS-B registers and the object output registers, for a debugger.
    pub fn video_registers(&self) -> (&[u16; 32], &[u16; 32], &[u16; 6]) {
        (
            &self.bus.chips.cps_a,
            &self.bus.chips.cps_b,
            &self.bus.output,
        )
    }

    /// The EEPROM with the game's settings and high scores.
    pub fn eeprom(&self) -> &Eeprom93c46 {
        &self.bus.eeprom
    }

    pub fn eeprom_mut(&mut self) -> &mut Eeprom93c46 {
        &mut self.bus.eeprom
    }

    /// The picture: width, height and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        match &self.fixed {
            Some(fixed) => fixed.video.render_rgb(),
            None => (WIDTH as u32, HEIGHT as u32, vec![0; WIDTH * HEIGHT * 3]),
        }
    }

    /// The stereo sound since the last call, left and right in turn, at [`RATE`].
    pub fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.sound.samples)
    }

    /// The address of the last instruction run.
    pub fn last_pc(&self) -> u32 {
        self.last_pc
    }
}
