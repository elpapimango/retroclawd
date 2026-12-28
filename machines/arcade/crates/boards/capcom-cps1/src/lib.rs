//! Capcom's CPS1 arcade board (facts C1-C43 in `machines/arcade/docs/hardware-facts.md`): a 68000 at 10 MHz runs the
//! game and the CPS-A and CPS-B video chips; a Z80 at 3.58 MHz runs the sound. Time is counted in 68000 clocks.
#![forbid(unsafe_code)]

mod bus;
mod config;
mod sound;
mod state;
mod video;

pub use bus::Bus;
pub use config::Title;
pub use sound::{RATE, Sound, Z80_HZ};
pub use video::{HEIGHT, WIDTH};
pub use z80::Cpu as Z80;

use std::collections::BTreeMap;
use std::sync::Arc;

use m68k::m68000::RunState;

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

/// What a game's board fixes and the running machine does not change.
#[derive(Clone, Copy, Default)]
struct Cabinet {
    title: Title,
    clock_hz: u64,
    factory_dips: [u8; 3],
}

impl Cabinet {
    /// A line is 64 us.
    fn line_clocks(&self) -> u64 {
        self.clock_hz * 64 / 1_000_000
    }
}

pub type M68000 = m68k::m68000::Cpu;

/// Where the 68000 starts its first instruction, in clocks after the raster starts (C9).
const FIRST_INSTRUCTION_AT: u64 = 34;

/// Clocks from the start of interrupt processing to its acknowledge cycle.
const IACK_AT: u64 = 10;

/// The interrupts are autovectored: the acknowledge at clock `at` waits for the E clock, a tenth of the CPU clock
/// running from power-on (C9).
fn e_clock_wait(at: u64) -> u32 {
    let phase = (at % 10) as u32;
    let edge = if phase < 7 { 10 } else { 20 };
    edge - phase + 1
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Cps1 {
    pub cpu: M68000,
    pub audio_cpu: z80::Cpu,
    pub bus: Bus,
    pub sound: Sound,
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
    /// The clock of the last vertical blank interrupt request.
    irq_at: u64,
    /// The address of the last instruction run.
    last_pc: u32,
    /// How far the Z80 is behind, in 68000 clocks times `Z80_HZ`; not above 0 when it has just been brought up.
    audio_owed: i64,
    /// The loop the Z80 is in, to leave out the rounds of a wait.
    #[serde(skip)]
    round: sound::Round,
}

impl Cps1 {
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
        let mut machine = Cps1 {
            cabinet: Cabinet {
                title: config.title,
                clock_hz: config.clock_hz,
                factory_dips: config.factory_dips,
            },
            cpu: M68000::new(),
            audio_cpu: z80::Cpu::new(),
            bus: Bus::new(region("maincpu", 0x100000)?, config),
            sound: Sound::new(region("audiocpu", 0x10000)?, region("oki", 0x40000)?),
            video: Some(video::Video::new(&region("gfx", 0x300000)?, config)),
            clock: FIRST_INSTRUCTION_AT,
            next_line_at: config.clock_hz * 64 / 1_000_000,
            line: VBLANK,
            irq_at: 0,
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

    /// The switch banks as the game leaves the factory.
    pub fn factory_dips(&self) -> [u8; 3] {
        self.cabinet.factory_dips
    }

    /// Starts every line the clock has reached; `true` when the vertical blank began, which is where a frame ends.
    fn start_lines(&mut self) -> bool {
        let mut frame = false;
        while self.clock >= self.next_line_at {
            self.line = (self.line + 1) % LINES as u16;
            self.next_line_at += self.cabinet.line_clocks();
            if self.line == VBLANK {
                frame = true;
                if let Some(video) = &mut self.video {
                    video.draw(&self.bus);
                }
                // the sprites of the next picture (C15)
                let base = self.bus.video_base(bus::cps_a::OBJ, 0x800);
                for i in 0..bus::OBJECTS {
                    self.bus.objects[i] = self.bus.video_word(base, i);
                }
                self.bus.irq = true;
                self.irq_at = self.next_line_at - self.cabinet.line_clocks();
            }
        }
        frame
    }

    /// The clock a request had to stand at to be taken after the last instruction (C9). A new request reaches the
    /// 68000 only when a bus cycle or an instruction ends. It samples before the last bus cycle of an instruction, so
    /// the end before that cycle counts, or the cycle's own end where the instruction goes on working inside (a
    /// shift, a multiply).
    fn sampled_at(&self) -> u64 {
        let last_end = self.bus.last_access + 4;
        if self.bus.now > last_end {
            last_end
        } else {
            self.bus.earlier_end
        }
    }

    /// One 68000 instruction, with the sound side brought up to it. Returns its clocks and whether a frame ended in
    /// it.
    pub fn step(&mut self) -> (u32, bool) {
        // a stopped CPU makes no bus cycles and samples all the time
        let seen = self.bus.irq
            && (self.cpu.run_state() == RunState::Stopped || self.sampled_at() >= self.irq_at);
        self.last_pc = self.cpu.pc;
        self.cpu.set_ipl(if seen { 2 } else { 0 });
        let requested = self.bus.irq;
        self.bus.begin(self.clock);
        let mut cycles = self.cpu.step(&mut self.bus);
        if requested && !self.bus.irq {
            cycles += e_clock_wait(self.clock + IACK_AT);
        }
        // The Z80 is brought up to the 68000 only where that can be told apart: before a new command reaches it, and
        // every few scan lines, which is also where a frame ends. It runs the same instructions either way, and the
        // longer the stretch, the more rounds of its waiting loop can be left out.
        if self.sound.latches != self.bus.latches {
            self.run_audio();
            self.sound.latches = self.bus.latches;
            self.round.forget();
        }
        self.clock += u64::from(cycles);
        self.audio_owed += i64::from(cycles) * Z80_HZ as i64;
        if self.clock >= self.next_line_at && self.line % AUDIO_LINES == AUDIO_LINES - 1 {
            self.run_audio();
        }
        (cycles, self.start_lines())
    }

    /// Runs the Z80 and the sound chips for the time the 68000 is ahead.
    fn run_audio(&mut self) {
        self.sound.run(
            &mut self.audio_cpu,
            &mut self.round,
            &mut self.audio_owed,
            self.cabinet.clock_hz as i64,
        );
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
        self.sound.peek(addr)
    }

    /// Presses or releases a cabinet control; `false` for a name the board does not have.
    pub fn set_key(&mut self, key: &str, down: bool) -> bool {
        // the sticks and buttons: player 1 in bits 0-6, player 2 in bits 8-14
        const CONTROLS: [&str; 7] = ["Right", "Left", "Down", "Up", "A", "B", "C"];
        // the kick buttons of a six-button cabinet, on their own input
        const KICKS: [&str; 3] = ["D", "E", "F"];
        let kick = |rest: &str| {
            let (n, control) = rest.split_at_checked(1)?;
            let shift = match n {
                "1" => 0,
                "2" => 4,
                _ => return None,
            };
            Some(shift + KICKS.iter().position(|c| *c == control)?)
        };
        let player = |rest: &str| {
            let (n, control) = rest.split_at_checked(1)?;
            let shift = match n {
                "1" => 0,
                "2" => 8,
                _ => return None,
            };
            Some(shift + CONTROLS.iter().position(|c| *c == control)?)
        };
        let system = match key {
            "Coin1" => Some(0),
            "Coin2" => Some(1),
            "Service" => Some(2),
            "Start1" => Some(4),
            "Start2" => Some(5),
            _ => None,
        };
        if let Some(bit) = system {
            let mask = 1 << bit;
            self.bus.pressed_system = (self.bus.pressed_system & !mask) | (mask * u8::from(down));
        } else if let Some(bit) = key.strip_prefix("Joy").and_then(player) {
            let mask = 1 << bit;
            self.bus.pressed_players =
                (self.bus.pressed_players & !mask) | (mask * u16::from(down));
        } else if let Some(bit) = key.strip_prefix("Joy").and_then(kick)
            && self.bus.kicks.is_some()
        {
            let mask = 1 << bit;
            self.bus.pressed_kicks = (self.bus.pressed_kicks & !mask) | (mask * u8::from(down));
        } else {
            return false;
        }
        true
    }

    /// The three switch banks, A to C.
    pub fn set_dips(&mut self, dips: [u8; 3]) {
        self.bus.dips = dips;
    }

    /// The cabinet's test switch: bit 6 of the system inputs (C6).
    pub fn set_test_switch(&mut self, on: bool) {
        let mask = 0x40;
        self.bus.pressed_system = (self.bus.pressed_system & !mask) | (mask * u8::from(on));
    }

    /// The CPS-A and CPS-B registers, for a debugger.
    pub fn video_registers(&self) -> (&[u16; 32], &[u16; 32]) {
        (&self.bus.cps_a, &self.bus.cps_b)
    }

    /// The picture: width, height and RGB bytes.
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        match &self.video {
            Some(video) => video.render_rgb(),
            None => (WIDTH as u32, HEIGHT as u32, vec![0; WIDTH * HEIGHT * 3]),
        }
    }

    /// The mono sound since the last call, at [`RATE`].
    pub fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.sound.samples)
    }
}
