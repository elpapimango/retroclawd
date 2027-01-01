//! Atari Lynx: a 65SC02 inside Mikey, Suzy for sprites and arithmetic, 64 KiB of RAM, a 512-byte boot ROM and a
//! cartridge read through a shift register and a counter. The machine counts ticks of the 16 MHz clock.
//! Source: <http://www.monlynx.de/lynx/hardware.html> and its chapters.
#![forbid(unsafe_code)]

mod cart;

pub use cart::{Cartridge, Rotation};

use cpu_65sc02::Cpu;
use machine::{AUDIO_SAMPLE_RATE, Addr, Clock, FrameRate, Machine, RunStats};
use mikey::{MICROSECOND, Mikey};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use suzy::Suzy;

pub const CLOCK_HZ: u64 = 16_000_000;
pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 102;
const BOOT_ROM: usize = 512;
/// A frame is made anyway after this long, so that time is seen to pass while the display is off.
const STALE_FRAME: u64 = CLOCK_HZ / 30;
/// The bus time the 80 bytes of a displayed line cost, and what refreshing the memory costs how often. The documentation says that
/// both pause the CPU and Suzy but not for how long: fitted to Gearlynx (`tests/bus.rs`).
const LINE_DMA: u64 = 244;
const REFRESH: u64 = 4;
const REFRESH_PERIOD: u64 = 256;

/// The buttons: the joypad as held with the A and B buttons on the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub a: bool,
    pub b: bool,
    pub option1: bool,
    pub option2: bool,
    pub pause: bool,
}

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 2] = ["suzy", "mikey"];
#[cfg(feature = "debug")]
const LOG_SUZY: u8 = 0;
#[cfg(feature = "debug")]
const LOG_MIKEY: u8 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub struct Core {
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::WriteLog,
    pub mikey: Mikey,
    pub suzy: Suzy,
    pub cart: Cartridge,
    ram: Vec<u8>,
    #[serde(skip)]
    boot: Vec<u8>,
    /// `MAPCTL`: a set bit shows RAM where Suzy (0), Mikey (1), the ROM (2) or the vectors (3) are.
    pub map: u8,
    /// `SYSCTL1`, `IODIR` and `IODAT`.
    system: u8,
    directions: u8,
    port: u8,
    pad: u8,
    pause: bool,
    sleeping: bool,
    /// Ticks Suzy still needs the bus for the sprites she was given.
    painting: u64,
    /// Where Mikey reads the next line of the picture.
    line_address: u16,
    drawing: Vec<u16>,
    frame: Vec<u16>,
    frames: u64,
    pub ticks: u64,
    frame_start: u64,
    timer_phase: u32,
    sample_phase: u64,
    /// Mikey's level added up over the microseconds of the sample being made: a voice above the audible range averages out.
    sample_sum: f32,
    sample_count: u32,
    #[serde(skip)]
    samples: Vec<f32>,
    /// The address whose fetch is a sequential cycle: the one after the last fetch, if no data was read or written since.
    sequential: Option<u16>,
    /// Ticks for which the display and the refresh still hold the bus.
    stolen: u64,
}

impl Core {
    fn advance(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.ticks += 1;
            if self.ticks.is_multiple_of(REFRESH_PERIOD) {
                self.stolen += REFRESH;
            }
            self.timer_phase += 1;
            if self.timer_phase == MICROSECOND {
                self.timer_phase = 0;
                let events = self.mikey.tick();
                self.sample_sum += self.mikey.level();
                self.sample_count += 1;
                if events.line {
                    self.line();
                }
                if events.frame {
                    self.end_frame();
                }
            }
            self.sample_phase += u64::from(AUDIO_SAMPLE_RATE);
            if self.sample_phase >= CLOCK_HZ {
                self.sample_phase -= CLOCK_HZ;
                if self.samples.len() >= AUDIO_SAMPLE_RATE as usize {
                    self.samples.clear();
                }
                let count = std::mem::take(&mut self.sample_count).max(1);
                self.samples
                    .push(std::mem::take(&mut self.sample_sum) / count as f32);
            }
        }
        if self.ticks - self.frame_start >= STALE_FRAME {
            self.end_frame();
        }
    }

    /// The CPU uses the bus, and waits for the display and the refresh.
    fn occupy(&mut self, ticks: u64) {
        self.advance(ticks);
        let taken = std::mem::take(&mut self.stolen);
        self.advance(taken);
        // lines shorter than their own fetch must not stop the CPU for good
        self.stolen = self.stolen.min(LINE_DMA + REFRESH);
    }

    fn end_frame(&mut self) {
        self.frame.copy_from_slice(&self.drawing);
        self.frames += 1;
        self.frame_start = self.ticks;
    }

    /// The end of a display line. Timer 2 counts the lines down; the last three before it starts over again are the
    /// next frame's blanking.
    fn line(&mut self) {
        let vertical = self.mikey.timers[2];
        let Some(visible) = vertical.backup.checked_sub(3) else {
            return;
        };
        let flip = self.mikey.display_control & 2 != 0;
        if Some(vertical.count) == visible.checked_add(1) {
            let address = self.mikey.display_address;
            self.line_address = if flip { address | 3 } else { address & !3 };
        }
        let Some(row) = visible.checked_sub(vertical.count).map(usize::from) else {
            return;
        };
        if row >= HEIGHT {
            return;
        }
        let on = self.mikey.display_control & 1 != 0;
        if on {
            self.stolen += LINE_DMA;
        }
        for byte in 0..WIDTH / 2 {
            let value = self.ram[usize::from(self.line_address)];
            let pens = if flip {
                self.line_address = self.line_address.wrapping_sub(1);
                [value & 15, value >> 4]
            } else {
                self.line_address = self.line_address.wrapping_add(1);
                [value >> 4, value & 15]
            };
            for (i, pen) in pens.into_iter().enumerate() {
                let pen = usize::from(pen);
                // as red, green, blue, four bits each
                let blue_red = self.mikey.blue_red[pen];
                let colour = u16::from(blue_red & 15) << 8
                    | u16::from(self.mikey.green[pen]) << 4
                    | u16::from(blue_red >> 4);
                self.drawing[row * WIDTH + byte * 2 + i] = if on { colour } else { 0 };
            }
        }
    }

    fn joypad(&self) -> u8 {
        // the directions turn round with the left-handed bit
        if self.suzy.left_handed() {
            self.pad
        } else {
            let p = self.pad;
            p & 0x0f | (p & 0xa0) >> 1 | (p & 0x50) << 1
        }
    }

    /// The CPU sleeps while Suzy paints. An interrupt wakes it, whatever its own mask, and Suzy waits for the bus until it sleeps
    /// again (`lynx4.html`, "CPU Sleep"): the sound of many games runs on a timer through long paintings. The picture is made at
    /// once, only the time is spread.
    fn paint(&mut self) {
        if self.suzy.started() {
            self.painting += self.suzy.run(&mut self.ram);
        }
        while self.painting > 0 && !self.mikey.irq() {
            let ticks = self.painting.min(u64::from(MICROSECOND));
            self.painting -= ticks;
            self.advance(ticks);
            self.stolen = 0; // the display does not slow Suzy down in any of the three reference cores
        }
    }

    fn read_hardware(&mut self, address: u16) -> u8 {
        match address {
            0xfcb0 => self.joypad(),
            0xfcb1 => u8::from(self.pause),
            0xfcb2 | 0xfcb3 => {
                // the counter is held at zero while the strobe is high
                if self.system & 1 != 0 {
                    self.cart.counter = 0;
                }
                self.cart.read()
            }
            0xfd00..=0xfdff => self.mikey.read(address as u8),
            _ => self.peek(address),
        }
    }

    /// A read without side effects.
    pub fn peek(&self, address: u16) -> u8 {
        match address {
            0xfc00..=0xfcff if self.map & 1 == 0 => match address {
                0xfcb0 => self.joypad(),
                0xfcb1 => u8::from(self.pause),
                // bit 0: the sprites are not finished
                0xfc92 => self.suzy.read(0x92) | u8::from(self.painting > 0),
                _ => self.suzy.read(address as u8),
            },
            0xfd00..=0xfdff if self.map & 2 == 0 => match address as u8 {
                0x8a => self.directions,
                // inputs: the REST line reads high; no cable, no external power
                0x8b => self.port & self.directions | 0x08 & !self.directions,
                register => self.mikey.peek(register),
            },
            0xfe00..=0xfff7 if self.map & 4 == 0 => self.boot[usize::from(address - 0xfe00)],
            0xfffa..=0xffff if self.map & 8 == 0 => self.boot[usize::from(address - 0xfe00)],
            0xfff9 => self.map,
            _ => self.ram[usize::from(address)],
        }
    }

    /// The line is the count of timer 2 since it started over: the picture begins at 3. The position in it is the
    /// count of timer 0.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, address: u16, value: u8) {
        let chip = match address {
            0xfc00..=0xfcff if self.map & 1 == 0 => LOG_SUZY,
            0xfd00..=0xfdff if self.map & 2 == 0 => LOG_MIKEY,
            // `MAPCTL`
            0xfff9 => LOG_MIKEY,
            _ => return,
        };
        let [across, _, down, ..] = self.mikey.timers;
        let line = u16::from(down.backup.saturating_sub(down.count));
        let x = across.backup.saturating_sub(across.count).into();
        self.write_log
            .push(chip, line, Some(x), address.into(), value.into());
    }

    fn write_memory(&mut self, address: u16, value: u8) {
        #[cfg(feature = "debug")]
        self.log_write(address, value);
        match address {
            0xfc00..=0xfcff if self.map & 1 == 0 => self.suzy.write(address as u8, value),
            0xfd00..=0xfdff if self.map & 2 == 0 => match address as u8 {
                0x87 => {
                    let rising = value & 1 != 0 && self.system & 1 == 0;
                    self.system = value;
                    if rising {
                        let data = u8::from(self.port & 2 != 0);
                        self.cart.block = self.cart.block << 1 | data;
                    }
                    if value & 1 != 0 {
                        self.cart.counter = 0;
                    }
                }
                0x8a => self.directions = value,
                0x8b => self.port = value,
                0x91 => self.sleeping = true,
                register => self.mikey.write(register, value),
            },
            0xfff9 => self.map = value,
            _ => self.ram[usize::from(address)] = value,
        }
    }

    /// How long the CPU's access takes.
    fn cost(&self, address: u16, write: bool) -> u64 {
        match address {
            // reading Suzy waits for it (9 to 15 ticks in the documentation)
            0xfc00..=0xfcff if self.map & 1 == 0 && !write => 9,
            // the sound registers are answered between the voices' own accesses (5 to 20 ticks)
            0xfd20..=0xfd4f if self.map & 2 == 0 => 18,
            _ => 5,
        }
    }
}

impl cpu_65sc02::Bus for Core {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
        self.sequential = None;
        self.occupy(self.cost(address, false));
        self.read_hardware(address)
    }
    fn write(&mut self, address: u16, value: u8) {
        self.sequential = None;
        self.occupy(self.cost(address, true));
        self.write_memory(address, value);
    }
    fn fetch(&mut self, address: u16) -> u8 {
        let sequential = self.sequential == Some(address) && address & 0xff != 0;
        self.sequential = Some(address.wrapping_add(1));
        self.occupy(if sequential { 4 } else { 5 });
        self.read_hardware(address)
    }
    fn idle(&mut self) {
        self.occupy(5);
    }
}

#[derive(Serialize, Deserialize)]
struct State {
    magic: [u8; 4],
    rom: [u8; 20],
    cpu: Cpu,
    core: Core,
}

pub struct Lynx {
    pub cpu: Cpu,
    pub core: Core,
    fingerprint: [u8; 20],
}

/// A program for RAM with the `BS93` header: a jump, the address and length (high byte first), the name.
fn program(file: &[u8]) -> Option<(u16, &[u8])> {
    if file.len() <= 10 || &file[6..10] != b"BS93" {
        return None;
    }
    let address = u16::from_be_bytes([file[2], file[3]]);
    Some((address, &file[10..]))
}

impl Lynx {
    /// `boot` is the console's 512-byte ROM, which a cartridge needs.
    pub fn new(rom: Vec<u8>, boot: Vec<u8>) -> Result<Self, String> {
        if boot.len() != BOOT_ROM {
            return Err(format!(
                "the Lynx boot ROM has {BOOT_ROM} bytes, not {}",
                boot.len()
            ));
        }
        let mut hash = Sha1::new();
        hash.update(&rom);
        hash.update(&boot);
        let fingerprint = hash.finalize().into();
        let loaded = program(&rom).map(|(address, body)| (address, body.to_vec()));
        let cart = if loaded.is_some() {
            Cartridge::empty()
        } else {
            Cartridge::new(rom)?
        };
        let mut machine = Self {
            cpu: Cpu::new(),
            fingerprint,
            core: Core {
                #[cfg(feature = "debug")]
                write_log: Default::default(),
                mikey: Mikey::default(),
                suzy: Suzy::default(),
                cart,
                // the boot ROM clears what it uses; games expect the rest to hold $FF
                ram: vec![0xff; 0x1_0000],
                boot,
                map: 0,
                system: 0,
                directions: 0,
                port: 0,
                pad: 0,
                pause: false,
                sleeping: false,
                painting: 0,
                line_address: 0,
                drawing: vec![0; WIDTH * HEIGHT],
                frame: vec![0; WIDTH * HEIGHT],
                frames: 0,
                ticks: 0,
                frame_start: 0,
                timer_phase: 0,
                sample_phase: 0,
                sample_sum: 0.0,
                sample_count: 0,
                samples: Vec::new(),
                sequential: None,
                stolen: 0,
            },
        };
        machine.cpu.reset(&mut machine.core);
        if let Some((address, body)) = loaded {
            machine.load(u64::from(address), &body);
            machine.cpu.pc = address;
        }
        Ok(machine)
    }

    pub fn set_controls(&mut self, controls: Controls) {
        let pad = [
            controls.up,
            controls.down,
            controls.left,
            controls.right,
            controls.option1,
            controls.option2,
            controls.b,
            controls.a,
        ];
        self.core.pad = pad.iter().fold(0, |bits, &down| bits << 1 | u8::from(down));
        self.core.pause = controls.pause;
    }

    pub fn frames(&self) -> u64 {
        self.core.frames
    }

    /// The LCD as red, green and blue of four bits each.
    pub fn picture(&self) -> &[u16] {
        &self.core.frame
    }
}

impl Machine for Lynx {
    fn clock_hz(&self) -> u64 {
        CLOCK_HZ
    }
    fn frame_hz(&self) -> u64 {
        60
    }
    fn frame_rate(&self) -> FrameRate {
        // the game sets the timers: a line of timer 0 and a count of lines in timer 2
        let [line, _, lines, ..] = self.core.mikey.timers;
        let period =
            ((u64::from(line.backup) + 1) * u64::from(MICROSECOND)) << (line.control & 7).min(6);
        let ticks = period * (u64::from(lines.backup) + 1);
        let running = line.control & lines.control & 0x08 != 0;
        if running && (CLOCK_HZ / 100..=CLOCK_HZ / 30).contains(&ticks) {
            FrameRate {
                num: CLOCK_HZ as u32,
                den: ticks as u32,
            }
        } else {
            FrameRate { num: 60, den: 1 }
        }
    }
    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> RunStats {
        Clock::new(self.frame_hz()).run(self, running)
    }
    fn step(&mut self) -> u32 {
        let start = self.core.ticks;
        if self.core.mikey.irq() {
            self.cpu.irq(&mut self.core);
        }
        self.cpu.step(&mut self.core);
        if std::mem::take(&mut self.core.sleeping) {
            self.core.paint();
        }
        (self.core.ticks - start) as u32
    }
    fn halted(&self) -> bool {
        false
    }
    fn pc(&self) -> Addr {
        u64::from(self.cpu.pc)
    }
    fn registers(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("A", u64::from(self.cpu.a)),
            ("X", u64::from(self.cpu.x)),
            ("Y", u64::from(self.cpu.y)),
            ("SP", u64::from(self.cpu.sp)),
            ("PC", u64::from(self.cpu.pc)),
            ("P", u64::from(self.cpu.p)),
        ]
    }
    fn render_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        let (width, height) = match self.core.cart.rotation {
            Rotation::None => (WIDTH, HEIGHT),
            _ => (HEIGHT, WIDTH),
        };
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                let at = match self.core.cart.rotation {
                    Rotation::None => y * WIDTH + x,
                    Rotation::Left => (HEIGHT - 1 - x) * WIDTH + y,
                    Rotation::Right => x * WIDTH + (WIDTH - 1 - y),
                };
                let colour = self.core.frame[at];
                rgb.extend([8, 4, 0].map(|shift| (colour >> shift & 15) as u8 * 17));
            }
        }
        Some((width as u32, height as u32, rgb))
    }
    fn read_memory(&self, address: Addr) -> u8 {
        self.core.peek(address as u16)
    }
    fn load(&mut self, address: Addr, bytes: &[u8]) -> usize {
        for (i, &value) in bytes.iter().enumerate() {
            self.core.ram[usize::from((address as u16).wrapping_add(i as u16))] = value;
        }
        bytes.len()
    }
    fn set_pc(&mut self, address: Addr) {
        self.cpu.pc = address as u16;
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.core.samples)
    }
    fn reset(&mut self) {
        // a power cycle: the console has no reset button
        let core = &mut self.core;
        core.mikey = Mikey::default();
        core.suzy = Suzy::default();
        (core.cart.block, core.cart.counter) = (0, 0);
        core.ram.fill(0xff);
        (core.map, core.system, core.directions, core.port) = (0, 0, 0, 0);
        (core.sleeping, core.line_address, core.stolen) = (false, 0, 0);
        core.painting = 0;
        core.drawing.fill(0);
        core.frame.fill(0);
        self.cpu = Cpu::new();
        self.cpu.reset(&mut self.core);
    }
    fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(
            State {
                magic: *b"ALY3",
                rom: self.fingerprint,
                cpu: self.cpu,
                core: self.core.clone(),
            },
            bincode::config::standard(),
        )
        .expect("Lynx state encoding")
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.get(..4) != Some(b"ALY3") {
            return Err("not an Atari Lynx state".to_string());
        }
        let (mut state, used): (State, usize) = bincode::serde::decode_from_slice(
            bytes,
            bincode::config::standard().with_limit::<1_048_576>(),
        )
        .map_err(|e| format!("invalid Atari Lynx state: {e}"))?;
        let core = &state.core;
        let mine = &self.core;
        if used != bytes.len()
            || state.rom != self.fingerprint
            || core.stolen > 10 * LINE_DMA
            || core.ram.len() != mine.ram.len()
            || core.drawing.len() != mine.drawing.len()
            || core.frame.len() != mine.frame.len()
            || core.timer_phase >= MICROSECOND
            || core.sample_phase >= CLOCK_HZ
            || !core.sample_sum.is_finite()
            || core.frame_start > core.ticks
            || core.painting > 1 << 32
            || (core.cart.page, core.cart.rotation) != (mine.cart.page, mine.cart.rotation)
            || core.cart.counter > 0x7ff
            || !core.suzy.valid()
        {
            return Err("this Atari Lynx state belongs to another cartridge".to_string());
        }
        state.core.cart.rom = std::mem::take(&mut self.core.cart.rom);
        state.core.boot = std::mem::take(&mut self.core.boot);
        self.cpu = state.cpu;
        #[cfg(feature = "debug")]
        {
            state.core.write_log = std::mem::take(&mut self.core.write_log);
        }
        self.core = state.core;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot() -> Vec<u8> {
        let mut rom = vec![0xea; BOOT_ROM];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xfe]);
        rom[0x1fc..0x1fe].copy_from_slice(&[0x00, 0xfe]);
        rom
    }

    /// A `BS93` program: the 60 Hz timers, a pen, a filled screen.
    fn homebrew() -> Vec<u8> {
        let mut code = Vec::new();
        for (register, value) in [
            (0x00u8, 158u8),
            (0x01, 0x18),
            (0x08, 104),
            (0x09, 0x1f),
            (0x92, 0x0d),
            (0x94, 0x00),
            (0x95, 0x40),
            (0xa1, 0x0f),
            (0xb1, 0x00),
        ] {
            code.extend([0xa9, value, 0x8d, register, 0xfd]);
        }
        let done = 0x200 + code.len() as u16;
        code.extend([0x4c, done as u8, (done >> 8) as u8]);
        let mut file = vec![0x80, 0x08, 0x02, 0x00, 0x00, 0x00];
        file.extend(b"BS93");
        file.extend(code);
        file
    }

    #[test]
    fn an_interrupt_wakes_the_cpu_while_sprites_are_painted() {
        let mut machine = Lynx::new(homebrew(), boot()).unwrap();
        let core = &mut machine.core;
        core.painting = 160_000;
        // timer 1: 1 us clock, 100 periods, with its interrupt
        for (register, value) in [(0x04, 99), (0x05, 0x98)] {
            core.mikey.write(register, value);
        }
        core.paint();
        assert!((140_000..160_000).contains(&core.painting));
        assert_eq!(core.peek(0xfc92) & 1, 1);
        core.mikey.write(0x05, 0);
        core.mikey.write(0x80, 0xff);
        core.paint();
        assert_eq!((core.painting, core.peek(0xfc92) & 1), (0, 0));
    }

    #[test]
    fn a_voice_above_the_audible_range_averages_out() {
        let mut machine = Lynx::new(homebrew(), boot()).unwrap();
        let mikey = &mut machine.core.mikey;
        // volume 64, the first tap, a flip every microsecond: 500 kHz
        for (register, value) in [(0x20, 64), (0x21, 1), (0x24, 0), (0x25, 0x18)] {
            mikey.write(register, value);
        }
        machine.core.advance(CLOCK_HZ / 100);
        let samples = machine.drain_audio();
        assert!(samples.len() > 400);
        assert!(samples[10..].iter().all(|v| v.abs() < 0.01), "{samples:?}");
    }

    #[test]
    fn the_timers_make_the_frame_and_states_resume_exactly() {
        let mut machine = Lynx::new(homebrew(), boot()).unwrap();
        // pen 1 everywhere in the buffer at $4000
        machine.load(0x4000, &[0x11; 8160]);
        while machine.frames() < 4 {
            machine.step();
        }
        let rate = machine.frame_rate();
        assert_eq!((rate.num, rate.den), (16_000_000, 159 * 16 * 105));
        assert!(machine.picture().iter().all(|&c| c == 0x0f0));
        let state = machine.save_state();
        for _ in 0..1000 {
            machine.step();
        }
        let after = machine.save_state();
        machine.load_state(&state).unwrap();
        for _ in 0..1000 {
            machine.step();
        }
        assert_eq!(machine.save_state(), after);
        assert!(machine.load_state(&after[..after.len() - 1]).is_err());
        machine.reset();
        assert_eq!(machine.pc(), 0xfe00);
    }

    #[test]
    fn a_program_that_reads_the_empty_slot_sees_open_bus() {
        let mut machine = Lynx::new(homebrew(), boot()).unwrap();
        assert_eq!(machine.core.read_hardware(0xfcb2), 0xff);
    }

    #[test]
    fn the_cartridge_is_read_through_the_shifter_and_counter() {
        let mut file = vec![0; 64];
        file[..4].copy_from_slice(b"LYNX");
        file[5] = 2;
        file[58] = 1;
        file.extend((0..512 * 4).map(|i| (i / 512 * 16 + i % 16) as u8));
        let mut machine = Lynx::new(file, boot()).unwrap();
        assert_eq!(machine.core.cart.rotation, Rotation::Left);
        let core = &mut machine.core;
        core.write_memory(0xfd8a, 2);
        // shift block 2 in: seven zeros, a one, a zero, high bit first
        for bit in [0, 0, 0, 0, 0, 0, 1, 0] {
            core.write_memory(0xfd8b, bit << 1);
            core.write_memory(0xfd87, 3);
            core.write_memory(0xfd87, 2);
        }
        assert_eq!(core.cart.block, 2);
        assert_eq!(
            [core.read_hardware(0xfcb2), core.read_hardware(0xfcb2)],
            [32, 33]
        );
        let (width, height, _) = machine.render_frame().unwrap();
        assert_eq!((width, height), (102, 160));
    }
}
