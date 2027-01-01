//! The 68000 boards with Atlus' 038 tile chips and 013 sprite chip (facts V1-V58 in
//! `machines/arcade/docs/hardware-facts.md`): a 68000 at 16 MHz, three tile layers, a sprite picture, and as the sound
//! side either a YMZ280B or a Z80 with a Yamaha music chip and M6295 sample chips.
//!
//! Time is counted in clocks of the 68000.
#![forbid(unsafe_code)]

mod bus;
mod config;
mod sound;
mod sprites;
mod state;
mod video;
mod wait;

pub use bus::Bus;
pub use config::{Cabinet, Controls};
pub use eeprom_93c46::Eeprom93c46;
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;

use m68k::m68000::RunState;
use m68000_irq::{FIRST_INSTRUCTION_AT, e_clock_wait};
use sound::Sound;

pub const CPU_HZ: u64 = 16_000_000;
/// 68000 clocks in a frame: 271.5 lines of 64 microseconds.
pub const FRAME: u64 = 278_016;
/// How long the 68000 stands still after it sent a command to the sound CPU (V36).
const COMMAND_WAIT: u32 = 50 * 16;
/// The interrupt's level.
const LEVEL: u8 = 1;

pub type M68000 = m68k::m68000::Cpu;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 4] = ["sprites", "layer0", "layer1", "layer2"];

#[cfg(feature = "debug")]
const YMZ_LOG_CHIPS: [&str; 6] = ["sprites", "layer0", "layer1", "layer2", "eeprom", "ymz280b"];
#[cfg(feature = "debug")]
const YM2203_LOG_CHIPS: [&str; 8] = [
    "sprites", "layer0", "layer1", "layer2", "eeprom", "sound-io", "ym2203", "okim6295",
];
#[cfg(feature = "debug")]
const YM2151_LOG_CHIPS: [&str; 9] = [
    "sprites",
    "layer0",
    "layer1",
    "layer2",
    "eeprom",
    "sound-io",
    "ym2151",
    "okim6295",
    "okim6295-2",
];
#[cfg(feature = "debug")]
pub(crate) const LOG_SPRITES: u8 = 0;
#[cfg(feature = "debug")]
pub(crate) const LOG_LAYER: u8 = 1;
#[cfg(feature = "debug")]
pub(crate) const LOG_EEPROM: u8 = 4;
/// Clocks of a raster line, for the log.
#[cfg(feature = "debug")]
const LINE: u64 = 1024;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cave {
    pub cpu: M68000,
    pub bus: Bus,
    /// The game's graphics; a state goes back only into its own game, so they are not in one.
    #[serde(skip)]
    fixed: Option<video::Video>,
    /// The sprite chip's picture, a word a pixel.
    sprites: Vec<u16>,
    /// 68000 clocks since power-on.
    clock: u64,
    frame_ends: u64,
    /// When the sprite chip draws next, as the vertical blank starts.
    sprites_at: u64,
    /// The second reset, still to come.
    reset_at: Option<u64>,
    /// The address of the last instruction run.
    last_pc: u32,
    #[serde(skip)]
    round: wait::Round,
    /// Rounds of a wait are left out.
    #[serde(skip)]
    hurry: bool,
}

/// What a debugger sees of a sound side.
pub enum SoundView<'a> {
    Ymz(&'a ymz280b::Ymz280b),
    Z80 {
        cpu: &'a Z80,
        /// The music chip's name, status and registers.
        music: (&'static str, u8, &'a [u8]),
        /// The sample chips and their two banks.
        okis: Vec<(&'a okim6295::Okim6295, [u8; 2])>,
        bank: u8,
        command: u16,
        answers: usize,
    },
}

impl Cave {
    /// The board of the game `name` with its ROM regions; an unknown game or a region that is missing or too short is
    /// an error.
    pub fn new(name: &str, regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let cabinet = config::cabinet(name)
            .ok_or_else(|| format!("{name} is not a game this Cave board knows"))?;
        let screen = &cabinet.screen;
        let vblank_starts = 2 * FRAME - cabinet.vblank;
        let mut machine = Cave {
            cpu: M68000::new(),
            bus: Bus::new(cabinet, regions)?,
            fixed: Some(video::Video::new(cabinet, regions)?),
            sprites: vec![0; screen.width * screen.height],
            clock: FIRST_INSTRUCTION_AT,
            frame_ends: FRAME,
            sprites_at: vblank_starts,
            reset_at: cabinet.second_reset,
            last_pc: 0,
            round: Default::default(),
            // a debugger wants to see every instruction
            hurry: cfg!(not(feature = "debug")),
        };
        machine.bus.vblank_starts = vblank_starts;
        machine.cpu.reset(&mut machine.bus);
        Ok(machine)
    }

    pub fn cabinet(&self) -> &'static Cabinet {
        self.bus.cabinet()
    }

    fn next_event(&self) -> u64 {
        self.frame_ends
            .min(self.sprites_at)
            .min(self.reset_at.unwrap_or(u64::MAX))
    }

    /// Does what the clock has reached, in order; `true` when a frame ended.
    fn run_events(&mut self) -> bool {
        let mut frame = false;
        loop {
            let next = self.next_event();
            if next > self.clock {
                self.bus.finish_writes();
                return frame;
            }
            if next == self.frame_ends {
                self.frame_ends += FRAME;
                self.bus.sound.run(next);
                if let Some(video) = &mut self.fixed {
                    video.compose(&self.bus, &self.sprites);
                }
                frame = true;
            } else if next == self.sprites_at {
                self.sprites_at += FRAME;
                self.bus.update_vblank(next);
                self.draw_sprites();
            } else {
                self.reset_at = None;
                self.cpu.reset(&mut self.bus);
                // it cuts off the instruction being run
                self.clock = next + FIRST_INSTRUCTION_AT;
            }
        }
    }

    fn draw_sprites(&mut self) {
        if let Some(video) = &self.fixed {
            let Bus {
                sprite_registers,
                sprite_ram,
                ..
            } = &self.bus;
            video.draw_sprites(sprite_registers, sprite_ram, &mut self.sprites);
        }
    }

    /// Whether rounds of a loop that waits are left out. The machine does the same either way, but a step is then not
    /// always one instruction.
    pub fn set_hurry(&mut self, on: bool) {
        self.hurry = on;
        self.round = Default::default();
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
        let asked = self.bus.interrupt().is_some_and(|at| at <= sampled);
        self.cpu.set_ipl(if asked { LEVEL } else { 0 });
        self.last_pc = self.cpu.pc;
        self.bus.cycles.begin(self.clock);
        self.bus.next_drawing = self.frame_ends.min(self.sprites_at);
        let mut cycles = self.cpu.step(&mut self.bus);
        if std::mem::take(&mut self.bus.acknowledged) {
            cycles += e_clock_wait(self.clock);
        }
        if std::mem::take(&mut self.bus.sent) {
            cycles += COMMAND_WAIT;
        }
        self.clock += u64::from(cycles);
        if self.cpu.pc <= self.last_pc && self.hurry {
            cycles += self.leave_out_rounds();
        }
        if self.clock >= self.bus.sound.quiet_until() {
            self.bus.sound.run(self.clock);
        }
        (cycles, self.clock >= self.next_event() && self.run_events())
    }

    /// A byte of the 68000's address space, without side effects.
    pub fn peek(&self, addr: u32) -> u8 {
        self.bus.word(addr).to_be_bytes()[(addr & 1) as usize]
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else, where a write would be lost or would drive the
    /// hardware.
    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        self.bus.poke(addr, value)
    }

    /// A byte of the Z80's address space, without side effects; `None` on a board without one.
    pub fn audio_peek(&self, addr: u16) -> Option<u8> {
        match &self.bus.sound {
            Sound::Ymz(_) => None,
            Sound::Z80(side) => Some(side.hardware.peek(addr)),
        }
    }

    pub fn has_sound_cpu(&self) -> bool {
        matches!(self.bus.sound, Sound::Z80(_))
    }

    pub fn sound(&self) -> SoundView<'_> {
        match &self.bus.sound {
            Sound::Ymz(side) => SoundView::Ymz(&side.chip),
            Sound::Z80(side) => {
                let hardware = &side.hardware;
                let name = match hardware.music {
                    sound::Music::Opn(_) => "ym2203",
                    sound::Music::Opm(_) => "ym2151",
                };
                SoundView::Z80 {
                    cpu: &side.cpu,
                    music: (name, hardware.music.status(), hardware.music.registers()),
                    okis: hardware.okis.iter().map(|o| (&o.chip, o.banks)).collect(),
                    bank: hardware.bank,
                    command: hardware.command,
                    answers: hardware.answers.len(),
                }
            }
        }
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

    /// The DIP switches, 0 for one that is on; only the cabinets with [`Controls::has_dips`] have any.
    pub fn set_dips(&mut self, dips: u16) {
        self.bus.dips = dips;
    }

    /// The test switch in the cabinet.
    pub fn set_test_switch(&mut self, on: bool) {
        self.set_key("Test", on);
    }

    /// Width and height of a pixel on the 4:3 monitor, which may stand on its side.
    pub fn pixel_aspect(&self) -> (u16, u16) {
        let screen = &self.cabinet().screen;
        let (wide, high) = (3 * screen.shown.len() as u16, 4 * screen.lines as u16);
        match screen.turn {
            config::Turn::None => (high, wide),
            _ => (wide, high),
        }
    }

    /// The sprite chip's registers and those of the three tile chips, for a debugger.
    pub fn video_registers(&self) -> (&[u16], &[[u16; 3]; 3]) {
        (&self.bus.sprite_registers, &self.bus.tile_registers)
    }

    /// The EEPROM with the game's settings and high scores, on the boards that have one.
    pub fn eeprom(&self) -> Option<&Eeprom93c46> {
        self.cabinet().eeprom.then_some(&self.bus.eeprom)
    }

    pub fn eeprom_mut(&mut self) -> Option<&mut Eeprom93c46> {
        self.cabinet().eeprom.then_some(&mut self.bus.eeprom)
    }

    /// The picture as the monitor shows it: width, height and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        let video = self.fixed.as_ref();
        video
            .expect("only a state being read has none")
            .render_rgb()
    }

    /// Output samples a second of [`Cave::drain_audio`].
    pub fn audio_rate(&self) -> u32 {
        self.bus.sound.rate()
    }

    /// The sound since the last call, on one channel.
    pub fn drain_audio(&mut self) -> Vec<f32> {
        self.bus.sound.drain()
    }

    /// The address of the last instruction run.
    pub fn last_pc(&self) -> u32 {
        self.last_pc
    }
}

#[cfg(feature = "debug")]
impl Cave {
    /// The chips whose register writes this board can log.
    pub fn log_chips(&self) -> &'static [&'static str] {
        match &self.bus.sound {
            Sound::Ymz(_) => &YMZ_LOG_CHIPS,
            Sound::Z80(side) => match side.hardware.music {
                sound::Music::Opn(_) => &YM2203_LOG_CHIPS,
                sound::Music::Opm(_) => &YM2151_LOG_CHIPS,
            },
        }
    }

    /// The write logs of the board's sides.
    fn write_logs(&mut self) -> Vec<&mut write_log::ClockLog> {
        let mut logs = vec![&mut self.bus.write_log];
        if let Sound::Z80(side) = &mut self.bus.sound {
            logs.push(&mut side.hardware.write_log);
        }
        logs
    }

    /// Logs the register writes of these chips from now on; none switches it off.
    pub fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
        let chips = self.log_chips();
        self.write_logs()
            .into_iter()
            .try_for_each(|log| log.enable(chips, wanted))
    }

    /// The writes since the last call, in order of time. The position in a line is in 68000 clocks.
    pub fn take_write_log(&mut self) -> Vec<write_log::Entry> {
        // a frame ends in the middle of a line, so the clock in the frame comes first and the line from that
        let frame = write_log::Beam {
            line: 0,
            start: self.frame_ends,
            line_clocks: FRAME,
            lines: 1,
        };
        let mut entries = write_log::ClockLog::merge(&mut self.write_logs(), frame);
        for entry in &mut entries {
            let clock = entry.cycle.unwrap_or(0);
            entry.line = Some((clock / LINE as u32) as u16);
            entry.cycle = Some(clock % LINE as u32);
        }
        entries
    }

    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    pub fn hide_layers(&mut self, hidden: u32) {
        if let Some(video) = &mut self.fixed {
            video.hidden = hidden;
        }
    }
}
