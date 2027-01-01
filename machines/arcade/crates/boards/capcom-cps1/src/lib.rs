//! Capcom's CPS1 arcade board (facts C1-C59 in `machines/arcade/docs/hardware-facts.md`): a 68000 at 10 or 12 MHz runs
//! the game and the CPS-A and CPS-B video chips; a Z80 runs the sound, FM and samples or, on the last boards, the QSound
//! chip. Time is counted in 68000 clocks.
#![forbid(unsafe_code)]

mod bus;
mod config;
mod controls;
mod kabuki;
mod sound;
mod state;
mod timekeeper;
mod video;

pub use bus::Bus;
pub use config::Title;
pub use controls::Controls;
pub use cps_video::{HEIGHT, WIDTH};
pub use eeprom_93c46::Eeprom93c46;
pub use okim6295::Okim6295;
pub use sound::{RATE, Sound, Z80_HZ};
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;
use std::sync::Arc;

use bus::{Device, RASTER, VERTICAL_BLANK};
use config::SoundBoard;
use cps_video::cps_a;
use m68k::m68000::RunState;
use m68000_irq::{FIRST_INSTRUCTION_AT, e_clock_wait};

/// The 68000's clock (C1).
pub const MASTER_HZ: u64 = 10_000_000;
/// A line is 512 pixel clocks of 8 MHz (C2).
pub const LINE_CLOCKS: u64 = 640;
pub const LINES: u64 = 262;
pub const FRAME_CLOCKS: u64 = LINE_CLOCKS * LINES;
/// The line at which the vertical blank starts (C7).
const VBLANK: u16 = 240;
/// The Z80 is brought up to the 68000 once in this many lines; the vertical blank starts at a multiple of it.
const AUDIO_LINES: u16 = 16;
const _: () = assert!(VBLANK.is_multiple_of(AUDIO_LINES));
/// The line at which it ends, where the QSound side's Z80 is brought up to the 68000 again.
const VBLANK_END: u16 = 16;
/// The interrupt level bit of each of `Bus::requests`.
const LEVEL: [u8; 2] = [2, 4];
/// Ticks of the QSound side's clock in a clock of the 68000: at 24 MHz the 68000's clock and the Z80's are both whole.
const QSOUND_TICKS: u64 = 2;
const QSOUND_Z80_HZ: u64 = 8_000_000;

/// What a game's board fixes and the running machine does not change.
#[derive(Clone, Copy, Default)]
struct Cabinet {
    title: Title,
    clock_hz: u64,
    vertical: bool,
}

impl Cabinet {
    /// A line is 64 us.
    fn line_clocks(&self) -> u64 {
        self.clock_hz * 64 / 1_000_000
    }
}

/// The sound side, one of two.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum SoundSide {
    /// A YM2151 and an OKI M6295.
    Fm(Box<Sound>),
    QSound(Box<cps_qsound::Sound>),
}

/// Pang! 3's program from its second 512 KB on: every low byte is encrypted (C58).
fn decrypt_pang3(rom: &mut [u8]) {
    for byte in rom.iter_mut().skip(0x8_0001).step_by(2) {
        *byte = [0x04, 0x21, 0x01, 0, 0x40, 0x06, 0x08, 0]
            .iter()
            .enumerate()
            .filter(|&(bit, _)| *byte >> bit & 1 != 0)
            .fold(
                if *byte & 0x08 == 0 { 0x50 } else { 0 } ^ if *byte & 0x80 == 0 { 0x88 } else { 0 },
                |plain, (_, bits)| plain ^ bits,
            );
    }
}

pub type M68000 = m68k::m68000::Cpu;

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 5] = ["sprites", "scroll1", "scroll2", "scroll3", "stars"];

/// The chips whose register writes can be logged, on the boards with a YM2151 and on those with a QSound chip; the
/// positions are the `LOG_*` numbers.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 7] = [
    "ym2151", "sound-io", "cps-a", "cps-b", "io", "eeprom", "okim6295",
];
#[cfg(feature = "debug")]
pub const LOG_CHIPS_QSOUND: [&str; 6] = ["qsound", "sound-io", "cps-a", "cps-b", "io", "eeprom"];
#[cfg(feature = "debug")]
pub(crate) const LOG_YM2151: u8 = 0;
#[cfg(feature = "debug")]
pub(crate) const LOG_SOUND_IO: u8 = 1;
#[cfg(feature = "debug")]
pub(crate) const LOG_CPS_A: u8 = 2;
#[cfg(feature = "debug")]
pub(crate) const LOG_CPS_B: u8 = 3;
#[cfg(feature = "debug")]
pub(crate) const LOG_IO: u8 = 4;
#[cfg(feature = "debug")]
pub(crate) const LOG_EEPROM: u8 = 5;
#[cfg(feature = "debug")]
pub(crate) const LOG_OKI: u8 = 6;
#[cfg(feature = "debug")]
const _: () =
    assert!(cps_qsound::LOG_QSOUND == LOG_YM2151 && cps_qsound::LOG_SOUND_IO == LOG_SOUND_IO);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cps1 {
    pub cpu: M68000,
    pub audio_cpu: z80::Cpu,
    pub bus: Bus,
    pub sound: SoundSide,
    #[serde(skip)]
    video: Option<video::Video>,
    /// Which cabinet this is; a state goes back only into its own game, so it is not part of one.
    #[serde(skip)]
    cabinet: Cabinet,
    /// 68000 clocks since power-on.
    clock: u64,
    /// The clock at which the next scan line starts.
    next_line_at: u64,
    line: u16,
    /// The clock of the raster interrupt on its way.
    raster_at: Option<u64>,
    /// The address of the last instruction run.
    last_pc: u32,
    /// How far the Z80 is behind, in 68000 clocks times `Z80_HZ`; not above 0 when it has just been brought up.
    audio_owed: i64,
    /// The loop the Z80 is in, to leave out the rounds of a wait.
    #[serde(skip)]
    round: sound::Round,
}

impl Cps1 {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        if let Some(video) = &mut self.video {
            video.hidden_layers = hidden;
        }
    }

    /// The chips whose register writes this board can log.
    #[cfg(feature = "debug")]
    pub fn log_chips(&self) -> &'static [&'static str] {
        match self.sound {
            SoundSide::Fm(_) => &LOG_CHIPS,
            SoundSide::QSound(_) => &LOG_CHIPS_QSOUND,
        }
    }

    /// The write logs of the two sides.
    #[cfg(feature = "debug")]
    fn write_logs(&mut self) -> [&mut write_log::ClockLog; 2] {
        let sound = match &mut self.sound {
            SoundSide::Fm(sound) => &mut sound.write_log,
            SoundSide::QSound(sound) => &mut sound.write_log,
        };
        [&mut self.bus.write_log, sound]
    }

    /// Logs the register writes of these chips from now on; none switches it off.
    #[cfg(feature = "debug")]
    pub fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
        let chips = self.log_chips();
        self.write_logs()
            .into_iter()
            .try_for_each(|log| log.enable(chips, wanted))
    }

    /// The writes since the last call, in order of time. The position in a line is in clocks of the 68000.
    #[cfg(feature = "debug")]
    pub fn take_write_log(&mut self) -> Vec<write_log::Entry> {
        if let SoundSide::QSound(sound) = &mut self.sound {
            sound.write_log.rescale(1, QSOUND_TICKS);
        }
        let beam = write_log::Beam {
            line: self.line,
            start: self.bus.line_start,
            line_clocks: self.cabinet.line_clocks(),
            lines: LINES,
        };
        write_log::ClockLog::merge(&mut self.write_logs(), beam)
    }

    /// The board of the game `name` with its ROM regions; an unknown game or a region that is missing or too short is
    /// an error.
    pub fn new(name: &str, regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let config = config::config(name)
            .ok_or_else(|| format!("{name} is not a game this CPS1 board knows"))?;
        let region = |name: &str, len: usize| -> Result<Arc<Vec<u8>>, String> {
            match regions.get(name) {
                Some(r) if r.len() >= len => Ok(Arc::new(r.clone())),
                _ => Err(format!("the game has no {len:#X} byte region \"{name}\"")),
            }
        };
        let mut program = region("maincpu", 0x4_0000)?.to_vec();
        if config.extra == config::Extra::Pang3 {
            decrypt_pang3(&mut program);
        }
        let mut gfx = region("gfx", 0x10_0000)?.to_vec();
        if config.title == Title::Gulunpa {
            // the first tile's top line is damaged in the only dump
            gfx[6] = 0xFF;
        }
        let mut bus = Bus::new(Arc::new(program), &config);
        if let (Some(Device::Marine { .. }), Some(kept)) = (&bus.device, regions.get("timekeeper"))
        {
            for (at, &byte) in kept.iter().enumerate().take(bus.ram.len() / 2) {
                bus.ram[2 * at + 1] = byte;
            }
        }
        let sound = match config.sound {
            SoundBoard::Fm => SoundSide::Fm(Box::new(Sound::new(
                region("audiocpu", 0x1_0000)?,
                // Ghouls'n Ghosts has the chip and no samples for it
                match regions.get("oki") {
                    Some(samples) => Arc::new(samples.clone()),
                    None => Arc::new(vec![0; 0x4_0000]),
                },
            ))),
            SoundBoard::QSound { key, rom_seen } => {
                let encrypted = region("audiocpu", 0x1_0000)?;
                let mut rom = encrypted.to_vec();
                if rom_seen {
                    bus.show_sound_rom(encrypted);
                }
                let opcodes = Arc::new(key.decrypt(&mut rom));
                let chip =
                    qsound::QSound::new(&region("dsp", qsound::ROM_BYTES)?, region("qsound", 1)?)?;
                let timing = cps_qsound::Timing {
                    master_hz: config.clock_hz * QSOUND_TICKS,
                    z80_clock: config.clock_hz * QSOUND_TICKS / QSOUND_Z80_HZ,
                };
                SoundSide::QSound(Box::new(cps_qsound::Sound::new(
                    Arc::new(rom),
                    Some(opcodes),
                    chip,
                    timing,
                )?))
            }
        };
        let mut machine = Cps1 {
            cabinet: Cabinet {
                title: config.title,
                clock_hz: config.clock_hz,
                vertical: config.vertical,
            },
            cpu: M68000::new(),
            audio_cpu: z80::Cpu::new(),
            bus,
            sound,
            video: Some(video::Video::new(&gfx, config)),
            clock: FIRST_INSTRUCTION_AT,
            next_line_at: config.clock_hz * 64 / 1_000_000,
            line: VBLANK,
            raster_at: None,
            last_pc: 0,
            audio_owed: 0,
            round: sound::Round::default(),
        };
        machine.cpu.reset(&mut machine.bus);
        Ok(machine)
    }

    /// The cabinet of the game.
    pub fn title(&self) -> Title {
        self.cabinet.title
    }

    /// The 68000's clock: 10 MHz, or 12 MHz on later boards.
    pub fn clock_hz(&self) -> u64 {
        self.cabinet.clock_hz
    }

    pub fn frame_clocks(&self) -> u64 {
        self.cabinet.line_clocks() * LINES
    }

    /// The monitor stands on its side.
    pub fn vertical(&self) -> bool {
        self.cabinet.vertical
    }

    /// The switch banks as the game leaves the factory.
    pub fn factory_dips(&self) -> [u8; 3] {
        self.cabinet.title.factory_dips()
    }

    /// Output samples a second, and channels.
    pub fn audio_format(&self) -> (u32, u8) {
        match self.sound {
            SoundSide::Fm(_) => (RATE, 1),
            SoundSide::QSound(_) => (qsound::RATE, 2),
        }
    }

    /// Asks for an interrupt at `clock`.
    fn request(&mut self, interrupt: usize, clock: u64) {
        self.bus.requests[interrupt].get_or_insert(clock);
    }

    /// The clock of the next thing that happens by itself.
    fn next_event(&self) -> u64 {
        let interrupt = match &self.sound {
            SoundSide::Fm(_) => u64::MAX,
            SoundSide::QSound(sound) => sound.next_interrupt / QSOUND_TICKS,
        };
        self.next_line_at
            .min(interrupt)
            .min(self.raster_at.unwrap_or(u64::MAX))
    }

    /// Starts the next scan line; `true` when the vertical blank began, which is where a frame ends.
    fn start_line(&mut self) -> bool {
        let start = self.next_line_at;
        self.next_line_at += self.cabinet.line_clocks();
        self.bus.line_start = start;
        self.line = (self.line + 1) % LINES as u16;
        if let Some(Device::Marine { clock, raster }) = &mut self.bus.device {
            if self.line == 0 {
                raster.counters = raster.reloads;
            } else {
                raster.counters = raster.counters.map(|c| c.wrapping_sub(1) & 0x1FF);
            }
            if raster.counters.contains(&0) {
                // two pixels of 8 MHz are 2.5 clocks
                self.raster_at = Some(start + (u64::from(raster.x) * 5).div_ceil(2));
            }
            let hz = self.cabinet.clock_hz;
            if start / hz != (start - self.cabinet.line_clocks()) / hz {
                clock.tick(&mut self.bus.ram);
            }
        }
        if self.line != VBLANK {
            return false;
        }
        if let Some(video) = &mut self.video {
            let frame = self.cabinet.line_clocks() * LINES;
            // the first picture, at the end of the first frame, is number 0
            video.finish(&self.bus, (start - 1) / frame);
        }
        // the sprites of the next picture (C15)
        let base = self.bus.chips.base(cps_a::OBJ, 0x800);
        for i in 0..bus::OBJECTS {
            self.bus.objects[i] = self.bus.chips.word(base, i);
        }
        self.request(VERTICAL_BLANK, start);
        self.bus.turn_dials();
        true
    }

    /// Does what the clock has reached, in order; `true` when a frame ended.
    fn run_events(&mut self) -> bool {
        let mut frame = false;
        loop {
            let next = self.next_event();
            if next > self.clock {
                return frame;
            }
            if self.raster_at == Some(next) {
                self.raster_at = None;
                if let Some(video) = &mut self.video {
                    video.draw_to(usize::from(self.line + 1), &self.bus);
                }
                self.request(RASTER, next);
                continue;
            }
            let line = next == self.next_line_at;
            match &mut self.sound {
                // once every few scan lines, which is also where a frame ends
                SoundSide::Fm(_) => {
                    if self.line % AUDIO_LINES == AUDIO_LINES - 1 {
                        self.run_audio();
                    }
                }
                SoundSide::QSound(sound) => {
                    let ends = [VBLANK - 1, VBLANK_END - 1].contains(&self.line);
                    if !line || ends {
                        let ticks = next * QSOUND_TICKS;
                        let [low, high] = &mut self.bus.shared;
                        std::mem::swap(&mut sound.ram, high);
                        sound.run(&mut self.audio_cpu, low, ticks);
                        std::mem::swap(&mut sound.ram, high);
                        if !line {
                            sound.raise_interrupt();
                        } else if self.line == VBLANK - 1 {
                            sound.run_chip(ticks);
                        }
                    }
                }
            }
            if line {
                frame |= self.start_line();
            }
        }
    }

    /// One 68000 instruction, with the sound side brought up to it. Returns its clocks and whether a frame ended in
    /// it.
    pub fn step(&mut self) -> (u32, bool) {
        let requested = self.bus.requests != [None; 2];
        let mut level = 0;
        if requested {
            // a stopped CPU makes no bus cycles and samples all the time
            let sampled = if self.cpu.run_state() == RunState::Stopped {
                u64::MAX
            } else {
                self.bus.cycles.sampled_at()
            };
            level = std::iter::zip(self.bus.requests, LEVEL)
                .filter(|(request, _)| request.is_some_and(|at| at <= sampled))
                .fold(0, |level, (_, bit)| level | bit);
        }
        self.last_pc = self.cpu.pc;
        self.cpu.set_ipl(level);
        self.bus.cycles.begin(self.clock);
        let mut cycles = self.cpu.step(&mut self.bus);
        if requested && self.bus.requests == [None; 2] {
            cycles += e_clock_wait(self.clock);
        }
        // The Z80 of an FM side is brought up to the 68000 only where that can be told apart: before a new command
        // reaches it, and every few scan lines. It runs the same instructions either way, and the longer the stretch,
        // the more rounds of its waiting loop can be left out.
        if self.bus.new_command {
            self.bus.new_command = false;
            self.run_audio();
            if let SoundSide::Fm(sound) = &mut self.sound {
                sound.latches = self.bus.latches;
            }
            self.round.forget();
        }
        self.clock += u64::from(cycles);
        if let SoundSide::Fm(_) = self.sound {
            self.audio_owed += i64::from(cycles) * Z80_HZ as i64;
        }
        (cycles, self.clock >= self.next_event() && self.run_events())
    }

    /// Runs the Z80 and the chips of an FM side for the time the 68000 is ahead.
    fn run_audio(&mut self) {
        if let SoundSide::Fm(sound) = &mut self.sound {
            #[cfg(feature = "debug")]
            {
                sound.log_until = self.clock;
            }
            sound.run(
                &mut self.audio_cpu,
                &mut self.round,
                &mut self.audio_owed,
                self.cabinet.clock_hz as i64,
            );
        }
    }

    /// A byte of the 68000's address space, without side effects.
    pub fn peek(&self, addr: u32) -> u8 {
        let word = self.bus.word(addr);
        word.to_be_bytes()[(addr & 1) as usize]
    }

    /// Writes a byte of work or video RAM for a debugger; `false` anywhere else, where a write would be lost or
    /// would drive the hardware.
    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        self.bus.poke(addr, value)
    }

    /// A byte of the Z80's address space, without side effects.
    pub fn audio_peek(&self, addr: u16) -> u8 {
        match &self.sound {
            SoundSide::Fm(sound) => sound.peek(addr),
            // the board has the Z80's memory between its turns
            SoundSide::QSound(_) if addr >= 0xF000 => self.bus.shared[1][usize::from(addr) & 0xFFF],
            SoundSide::QSound(sound) => sound.peek(&self.bus.shared[0], addr),
        }
    }

    /// Presses or releases a cabinet control; `false` for a name the cabinet does not have.
    pub fn set_key(&mut self, key: &str, down: bool) -> bool {
        self.bus.set_key(key, down)
    }

    /// The three switch banks, A to C.
    pub fn set_dips(&mut self, dips: [u8; 3]) {
        self.bus.dips = dips;
    }

    /// The cabinet's test switch: bit 6 of the system inputs (C6).
    pub fn set_test_switch(&mut self, on: bool) {
        self.bus.set_test_switch(on);
    }

    /// The EEPROM of a board that has one.
    pub fn eeprom(&self) -> Option<&Eeprom93c46> {
        match &self.bus.device {
            Some(Device::Eeprom(chip)) => Some(chip),
            _ => None,
        }
    }

    /// What the board keeps with the power off: the EEPROM's words, low byte first, or the battery-backed half of the
    /// work RAM.
    pub fn nvram(&self) -> Option<Vec<u8>> {
        match &self.bus.device {
            Some(Device::Eeprom(chip)) => {
                Some(chip.cells().iter().flat_map(|w| w.to_le_bytes()).collect())
            }
            Some(Device::Marine { .. }) => {
                Some(self.bus.ram.iter().skip(1).step_by(2).copied().collect())
            }
            _ => None,
        }
    }

    /// Puts that back; `false` when it is not this board's.
    pub fn set_nvram(&mut self, bytes: &[u8]) -> bool {
        match &mut self.bus.device {
            Some(Device::Eeprom(chip)) => {
                let (words, rest) = bytes.as_chunks::<2>();
                let cells: Vec<u16> = words.iter().map(|&w| u16::from_le_bytes(w)).collect();
                rest.is_empty() && chip.restore(&cells)
            }
            Some(Device::Marine { .. }) if bytes.len() == self.bus.ram.len() / 2 => {
                for (at, &byte) in bytes.iter().enumerate() {
                    self.bus.ram[2 * at + 1] = byte;
                }
                true
            }
            _ => false,
        }
    }

    /// Whether the board has a clock to set.
    pub fn has_clock(&self) -> bool {
        matches!(self.bus.device, Some(Device::Marine { .. }))
    }

    /// Sets the clock: seconds, minutes, hours, day of the week from 1, date, month and year of the century, in decimal
    /// digits.
    pub fn set_clock(&mut self, time: [u8; 7]) {
        if let Some(Device::Marine { clock, .. }) = &mut self.bus.device {
            clock.set(time);
        }
    }

    /// The CPS-A and CPS-B registers, for a debugger.
    pub fn video_registers(&self) -> (&[u16; 32], &[u16; 32]) {
        (&self.bus.chips.cps_a, &self.bus.chips.cps_b)
    }

    /// The picture: width, height and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        match &self.video {
            Some(video) => video.render_rgb(),
            None => (WIDTH as u32, HEIGHT as u32, vec![0; WIDTH * HEIGHT * 3]),
        }
    }

    /// The sound since the last call, as [`Self::audio_format`] says, left and right in turn.
    pub fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(match &mut self.sound {
            SoundSide::Fm(sound) => &mut sound.samples,
            SoundSide::QSound(sound) => &mut sound.samples,
        })
    }
}
