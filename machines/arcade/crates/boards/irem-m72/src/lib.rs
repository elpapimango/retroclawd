//! Irem's M72 arcade board and its relatives, the M81, M82, M84 and M85 (facts I1-I49 in
//! `machines/arcade/docs/hardware-facts.md`). They are one design built up differently, so they are one crate: a V30 at
//! 8 MHz (a V35 on some M84 boards) runs the game, two tile layers and the sprites; a Z80 with a YM2151 and a sample
//! converter makes the sound; on the M72 an 8751 guards the program and plays the samples. What differs is in
//! [`config::Config`]. Time is counted in V30 clocks.
#![forbid(unsafe_code)]

mod bus;
mod config;
mod controls;
mod key;
mod mcu;
mod sound;
mod state;
mod video;

pub use bus::{Bus, VideoRam};
pub use config::{Family, Samples, Title};
pub use mcu::Mcu;
pub use sound::{RATE, Sound, Z80_HZ};
pub use v30::Cpu as V30;
pub use video::{HEIGHT, WIDTH};
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;
use std::sync::Arc;

use config::Program;

/// The V30's clock.
pub const MAIN_HZ: u64 = 8_000_000;
/// A line is 512 dots of 8 MHz.
pub const LINE_CLOCKS: u64 = 512;
pub const LINES: u64 = 284;
pub const FRAME_CLOCKS: u64 = LINE_CLOCKS * LINES;
/// The line at which the vertical blank starts, and the raster counts from at power-on.
const VBLANK: u16 = 256;
/// The sound side is brought up to the main processor at least once in this many lines.
const SOUND_LINES: u16 = 16;
/// Inputs of the interrupt controller, or of the V35.
const VBLANK_INPUT: u8 = 0;
const RASTER_INPUT: u8 = 2;

/// What a state does not hold.
#[derive(Clone)]
struct Game {
    title: Title,
    video: video::Video,
}

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 3] = ["sprites", "front", "back"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 5] = ["video", "pic", "io", "sound-io", "ym2151"];
#[cfg(feature = "debug")]
pub(crate) const LOG_VIDEO: u8 = 0;
#[cfg(feature = "debug")]
pub(crate) const LOG_PIC: u8 = 1;
#[cfg(feature = "debug")]
pub(crate) const LOG_IO: u8 = 2;
#[cfg(feature = "debug")]
pub(crate) const LOG_SOUND_IO: u8 = 3;
#[cfg(feature = "debug")]
pub(crate) const LOG_YM2151: u8 = 4;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct M72 {
    pub cpu: V30,
    pub bus: Bus,
    #[serde(skip)]
    game: Option<Game>,
    /// The clock at which the next scan line starts.
    next_line_at: u64,
    line: u16,
    /// The address of the last instruction run.
    last_pc: u32,
}

impl M72 {
    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        if let Some(part) = &mut self.game {
            part.video.hidden_layers = hidden;
        }
    }

    /// The chips whose register writes this board can log.
    #[cfg(feature = "debug")]
    pub fn log_chips(&self) -> &'static [&'static str] {
        &LOG_CHIPS
    }

    /// The write logs of the two sides.
    #[cfg(feature = "debug")]
    fn write_logs(&mut self) -> [&mut write_log::ClockLog; 2] {
        let bus = &mut self.bus;
        [&mut bus.write_log, bus.sound.write_log_mut()]
    }

    /// Logs the register writes of these chips from now on; none switches it off.
    #[cfg(feature = "debug")]
    pub fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
        let chips = self.log_chips();
        self.write_logs()
            .into_iter()
            .try_for_each(|log| log.enable(chips, wanted))
    }

    /// The writes since the last call, in order of time. The position in a line is in clocks of the main processor, at the start of its instruction.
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

    /// The board of the game `name` with its ROM regions; an unknown game or a region that is missing or too short is
    /// an error.
    pub fn new(name: &str, regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let config = config::config(name)
            .ok_or_else(|| format!("{name} is not a game this M72 board knows"))?;
        let region = |name: &str, len: usize| -> Result<&Vec<u8>, String> {
            regions
                .get(name)
                .filter(|r| r.len() >= len)
                .ok_or_else(|| format!("the game has no {len:#X} byte region \"{name}\""))
        };
        let rom = Arc::new(program(region("maincpu", 0x8_0000)?, config.program));
        let mcu = match config.samples {
            Samples::Mcu { .. } => Some(Arc::new(region("mcu", 0x1000)?.clone())),
            _ => None,
        };
        let sound_rom = match config.family {
            Family::M72 => Arc::default(),
            _ => Arc::new(region("soundcpu", 0x1_0000)?.clone()),
        };
        let pcm = match config.samples {
            Samples::None => Arc::default(),
            _ => Arc::new(region("samples", 1)?.clone()),
        };
        let sound = Sound::new(config.family, config.samples, sound_rom, pcm, mcu);
        let mut sprites = region("sprites", 0x8_0000)?.clone();
        if config.small_sprites {
            for plane in sprites.as_chunks_mut::<0x2_0000>().0 {
                plane.copy_within(0x1_0000..0x1_8000, 0x1_8000);
            }
        }
        let tiles1: &[u8] = if config.own_tiles {
            region("tiles1", 0x2_0000)?
        } else {
            &[]
        };
        let sprites2: &[u8] = if config.family == Family::M82 {
            region("sprites2", 0x8_0000)?
        } else {
            &[]
        };
        let video = video::Video::new(
            &config,
            [region("tiles0", 0x2_0000)?, tiles1],
            &sprites,
            sprites2,
        );
        Ok(M72 {
            cpu: if config.v35 {
                V30::new_v35(Some(&key::KENGO))
            } else {
                V30::new()
            },
            bus: Bus::new(rom, &config, sound),
            game: Some(Game {
                title: config.title,
                video,
            }),
            next_line_at: LINE_CLOCKS,
            line: VBLANK,
            last_pc: 0xF_FFF0,
        })
    }

    pub fn title(&self) -> Title {
        self.game.as_ref().map_or(Title::RType, |game| game.title)
    }

    /// The monitor stands on its side.
    pub fn vertical(&self) -> bool {
        self.game.as_ref().is_some_and(|g| g.video.vertical())
    }

    /// The bytes of the program at `addr` as the main processor runs them: a protected one has the first byte of each
    /// instruction encoded, behind any prefixes.
    pub fn program_bytes(&self, addr: u32) -> [u8; 8] {
        let mut bytes = std::array::from_fn(|i| self.bus.peek(addr + i as u32));
        if self.cpu.v35.is_some() {
            for byte in &mut bytes {
                *byte = key::KENGO[usize::from(*byte)];
                // segment prefixes, BUSLOCK and the repetitions
                if !matches!(
                    *byte,
                    0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0xF0 | 0xF2 | 0xF3
                ) {
                    break;
                }
            }
        }
        bytes
    }

    /// Main processor clocks since power-on.
    pub fn clock(&self) -> u64 {
        self.bus.clock
    }

    /// One instruction of the main processor, with the sound side brought up to it where that can be told apart.
    /// Returns its clocks and whether a frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        self.last_pc = self.cpu.pc();
        let left = (self.next_line_at - self.bus.clock) as i32;
        // the V35 divides its 16 MHz by 2, 4 or 8
        let (budget, scale) = match &self.cpu.v35 {
            None => (left, 1),
            Some(v35) => {
                let scale = v35.divider() / 2;
                ((left + scale - 1) / scale, scale)
            }
        };
        let clocks = (self.cpu.step(&mut self.bus, budget) * scale).max(1) as u32;
        if self.bus.lines_changed {
            self.set_lines();
        }
        self.bus.clock += u64::from(clocks);
        let mut frame = false;
        while self.bus.clock >= self.next_line_at {
            frame |= self.start_line();
        }
        (clocks, frame)
    }

    /// Passes the interrupt requests on to the main processor.
    fn set_lines(&mut self) {
        self.bus.lines_changed = false;
        if self.cpu.v35.is_some() {
            self.cpu
                .set_intp(usize::from(RASTER_INPUT), self.bus.raster_active);
        } else {
            self.cpu.set_int(self.bus.pic.output());
        }
    }

    /// Starts the next scan line; `true` when the vertical blank began, which is where a frame ends.
    fn start_line(&mut self) -> bool {
        self.next_line_at += LINE_CLOCKS;
        self.line = (self.line + 1) % LINES as u16;
        let raster = self.line as i16 == self.bus.raster;
        let blank = self.line == VBLANK;
        if raster && let Some(Game { video, .. }) = &mut self.game {
            // the line that begins still has the old values
            video.draw_to(usize::from(self.line) + 1, &self.bus.video);
        }
        self.bus.pic.set_line(RASTER_INPUT, raster);
        self.bus.pic.set_line(VBLANK_INPUT, blank);
        self.bus.raster_active = raster;
        if self.cpu.v35.is_some() {
            self.cpu.set_intp(usize::from(VBLANK_INPUT), blank);
        }
        self.set_lines();
        if self.line.is_multiple_of(SOUND_LINES) {
            self.bus.run_sound();
        }
        if blank && let Some(Game { video, .. }) = &mut self.game {
            video.finish(&self.bus.video);
        }
        blank
    }

    pub fn peek(&self, addr: u32) -> u8 {
        self.bus.peek(addr)
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else.
    pub fn poke(&mut self, addr: u32, value: u8) -> bool {
        self.bus.poke(addr, value)
    }

    /// A byte of the Z80's address space, without side effects.
    pub fn audio_peek(&self, addr: u16) -> u8 {
        self.bus.sound.ram(addr)
    }

    /// Presses or releases a cabinet control; `false` for a name the cabinet does not have.
    pub fn set_key(&mut self, key: &str, down: bool) -> bool {
        let Some((port, bit)) = controls::find(key) else {
            return false;
        };
        let port = &mut self.bus.inputs[port];
        *port = if down {
            *port & !(1 << bit)
        } else {
            *port | 1 << bit
        };
        true
    }

    /// The two switch banks.
    pub fn set_dips(&mut self, dips: [u8; 2]) {
        self.bus.dips = u16::from_le_bytes(dips);
    }

    /// The last picture, turned upright: size and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        match &self.game {
            Some(game) => game.video.render_rgb(),
            None => (0, 0, Vec::new()),
        }
    }

    /// The mono samples made since the last call.
    pub fn drain_audio(&mut self) -> Vec<f32> {
        self.bus.sound.drain()
    }

    /// The address of the last instruction run.
    pub fn last_pc(&self) -> u32 {
        self.last_pc
    }
}

/// The 1 MB the main processor sees of its ROMs: what they hold from 0 on, and their last 16 bytes again at the top,
/// where it starts. The rest reads as 0.
fn program(region: &[u8], layout: Program) -> Vec<u8> {
    let mut rom = vec![0; 0x10_0000];
    let end = match layout {
        Program::Low(len) => {
            rom[..len].copy_from_slice(&region[..len]);
            len
        }
        Program::Split => {
            rom[..0x2_0000].copy_from_slice(&region[..0x2_0000]);
            rom[0x6_0000..0x8_0000].copy_from_slice(&region[0x2_0000..0x4_0000]);
            0x8_0000
        }
    };
    rom.copy_within(end - 16..end, 0xF_FFF0);
    rom
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Empty ROMs for every board. The program is `HALT` at the reset address.
    pub(crate) fn regions() -> BTreeMap<String, Vec<u8>> {
        let mut regions: BTreeMap<String, Vec<u8>> = [
            ("maincpu", 0x10_0000),
            ("soundcpu", 0x1_0000),
            ("mcu", 0x1000),
            ("samples", 0x2_0000),
            ("sprites", 0x8_0000),
            ("sprites2", 0x8_0000),
            ("tiles0", 0x8_0000),
            ("tiles1", 0x8_0000),
        ]
        .map(|(name, len)| (name.to_string(), vec![0; len]))
        .into();
        for end in [0x4_0000, 0x8_0000] {
            regions.get_mut("maincpu").unwrap()[end - 16] = 0xF4;
        }
        regions
    }

    #[test]
    fn frames_last_142_times_1024_clocks_and_the_first_ends_at_the_second_blank() {
        let mut machine = M72::new("hharry", &regions()).unwrap();
        let mut ends = Vec::new();
        while ends.len() < 3 {
            if machine.step().1 {
                ends.push(machine.clock());
            }
        }
        assert_eq!(ends, [1, 2, 3].map(|n| n * FRAME_CLOCKS));
    }

    #[test]
    fn the_sound_side_keeps_up_and_makes_its_samples() {
        let mut machine = M72::new("rtype", &regions()).unwrap();
        while machine.clock() < MAIN_HZ {
            machine.step();
        }
        let samples = machine.drain_audio().len();
        assert!(samples.abs_diff(RATE as usize) < 60, "{samples}");
    }

    #[test]
    fn a_missing_region_is_an_error() {
        let mut without = regions();
        without.remove("mcu");
        assert!(M72::new("nspirit", &without).is_err());
        assert!(M72::new("hharry", &without).is_ok());
        assert!(M72::new("pacman", &regions()).is_err());
    }
}
