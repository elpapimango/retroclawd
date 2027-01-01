//! Atari 2600 (VCS): a 6507 (a 6502 with 13 address lines and no interrupt pins), the TIA, a 6532 RIOT and a
//! cartridge. Every CPU cycle is one bus access, three TIA colour clocks.
#![forbid(unsafe_code)]

mod cart;
mod palette;

pub use cart::{Cartridge, MAPPERS, Mapper};
pub use palette::palette;

use machine::{AUDIO_SAMPLE_RATE, Addr, Bus, Clock, FrameRate, Machine, RunStats};
use riot_6532::Riot;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tia::Tia;

/// The lines kept of a frame, counted from the start of vertical sync.
const LINES: usize = 320;
pub const CPU_NTSC: u64 = 1_193_182;
pub const CPU_PAL: u64 = 1_182_298;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tv {
    Auto,
    Ntsc,
    Pal,
}

/// The console switches and controllers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    /// Up, down, left, right per joystick.
    pub joystick: [[bool; 4]; 2],
    pub fire: [bool; 2],
    pub reset: bool,
    pub select: bool,
    pub black_and_white: bool,
    /// The difficulty switches in position A.
    pub expert: [bool; 2],
}

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 2] = ["tia", "riot"];
#[cfg(feature = "debug")]
const LOG_TIA: u8 = 0;
#[cfg(feature = "debug")]
const LOG_RIOT: u8 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub struct Core {
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::WriteLog,
    pub tia: Tia,
    pub riot: Riot,
    pub cart: Cartridge,
    data_bus: u8,
    /// Colours of the frame being drawn and of the last complete one, 160 per line.
    drawing: Vec<u8>,
    frame: Vec<u8>,
    line: usize,
    /// Lines of the last complete frame.
    frame_lines: u32,
    frames: u64,
    vsync: bool,
    sample_phase: u64,
    #[serde(skip)]
    audio: Vec<f32>,
    pub cycles: u64,
    tv: Tv,
}

impl Core {
    fn colour_clock(&mut self) {
        let drawn = self.tia.tick();
        if let Some((x, colour)) = drawn
            && self.line < LINES
        {
            self.drawing[self.line * tia::WIDTH + x] = colour;
        }
        if self.tia.clock == 0 {
            self.line += 1;
            // A program that never syncs still shows a picture.
            if self.line > LINES + 40 {
                self.end_frame();
            }
        }
    }

    fn end_frame(&mut self) {
        std::mem::swap(&mut self.frame, &mut self.drawing);
        self.drawing.fill(0);
        self.frame_lines = (self.line as u32).clamp(200, 360);
        self.line = 0;
        self.frames += 1;
    }

    /// One CPU cycle: three colour clocks and one timer clock.
    fn cycle(&mut self) {
        for _ in 0..3 {
            self.colour_clock();
        }
        self.riot.tick();
        self.cycles += 1;
        self.sample_phase += u64::from(AUDIO_SAMPLE_RATE);
        let clock = self.cpu_hz();
        if self.sample_phase >= clock {
            self.sample_phase -= clock;
            if self.audio.len() >= AUDIO_SAMPLE_RATE as usize {
                self.audio.clear();
            }
            self.audio.push(tia::mix(&self.tia.audio));
        }
    }

    pub fn pal(&self) -> bool {
        match self.tv {
            Tv::Ntsc => false,
            Tv::Pal => true,
            Tv::Auto => self.frame_lines > 287,
        }
    }
    fn cpu_hz(&self) -> u64 {
        if self.pal() { CPU_PAL } else { CPU_NTSC }
    }

    pub fn peek(&self, address: u16) -> u8 {
        let address = address & 0x1fff;
        if address & 0x1000 != 0 {
            self.cart.peek(address)
        } else if address & 0x80 == 0 {
            self.tia.read(address) | (self.data_bus & 0x3f)
        } else if address & 0x200 == 0 {
            self.riot.ram(address)
        } else {
            self.riot.peek(address)
        }
    }

    pub fn read_bus(&mut self, address: u16) -> u8 {
        while self.tia.waiting {
            self.cycle();
        }
        self.cycle();
        let address = address & 0x1fff;
        // only the RIOT's I/O and timer range has read side effects
        let value = if address & 0x1280 == 0x280 {
            self.riot.read(address)
        } else {
            self.peek(address)
        };
        // a read of a board's write port puts whatever is on the bus into its RAM
        self.cart.access(address, value, false);
        self.data_bus = value;
        value
    }

    pub fn write_bus(&mut self, address: u16, value: u8) {
        self.cycle();
        let address = address & 0x1fff;
        self.data_bus = value;
        self.cart.access(address, value, true);
        if address & 0x1000 != 0 {
            return;
        }
        // the colour clock is the position in the line; the RIOT's RAM is not logged
        #[cfg(feature = "debug")]
        if address & 0x280 != 0x80 {
            let chip = if address & 0x80 == 0 {
                LOG_TIA
            } else {
                LOG_RIOT
            };
            let (line, clock) = (self.line as u16, self.tia.clock.into());
            self.write_log
                .push(chip, line, Some(clock), address.into(), value.into());
        }
        if address & 0x80 == 0 {
            if address & 0x3f == 0 {
                let on = value & 2 != 0;
                if on && !self.vsync {
                    self.end_frame();
                }
                self.vsync = on;
            }
            self.tia.write(address, value);
        } else if address & 0x200 == 0 {
            self.riot.set_ram(address, value);
        } else {
            self.riot.write(address, value);
        }
    }
}

impl Bus for Core {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0x1FFF);
        self.read_bus(address)
    }
    fn write(&mut self, address: u16, value: u8) {
        self.write_bus(address, value);
    }
    fn dummy_cycle(&mut self, address: u16, write: bool, value: u8) {
        if write {
            self.write_bus(address, value);
        } else {
            self.read_bus(address);
        }
    }
}

#[derive(Serialize, Deserialize)]
struct State {
    magic: [u8; 4],
    rom: [u8; 20],
    cpu: mos6502::Cpu,
    irq_poll: Option<bool>,
    core: Core,
}

pub struct Atari2600 {
    pub cpu: mos6502::Cpu,
    pub core: Core,
    fingerprint: [u8; 20],
}

impl Atari2600 {
    pub fn new(rom: Vec<u8>, mapper: Option<Mapper>, tv: Tv) -> Result<Self, String> {
        let fingerprint = Sha1::digest(&rom).into();
        let cart = Cartridge::new(rom, mapper)?;
        let mut machine = Self {
            cpu: mos6502::Cpu::new(),
            fingerprint,
            core: Core {
                #[cfg(feature = "debug")]
                write_log: Default::default(),
                tia: Tia::default(),
                riot: Riot::default(),
                cart,
                data_bus: 0,
                drawing: vec![0; LINES * tia::WIDTH],
                frame: vec![0; LINES * tia::WIDTH],
                line: 0,
                frame_lines: if tv == Tv::Pal { 312 } else { 262 },
                frames: 0,
                vsync: false,
                sample_phase: 0,
                audio: Vec::new(),
                cycles: 0,
                tv,
            },
        };
        machine.set_controls(Controls::default());
        machine.cpu.reset(&mut machine.core);
        Ok(machine)
    }

    pub fn set_controls(&mut self, controls: Controls) {
        let mut a = 0xffu8;
        for (player, pressed) in controls.joystick.iter().enumerate() {
            let shift = if player == 0 { 4 } else { 0 };
            for (bit, &down) in pressed.iter().enumerate() {
                if down {
                    a &= !(1 << (shift + bit));
                }
            }
        }
        self.core.riot.port_a_in = a;
        self.core.riot.port_b_in = 0x3f & !u8::from(controls.reset)
            | (u8::from(controls.expert[0]) << 6)
            | (u8::from(controls.expert[1]) << 7);
        if controls.select {
            self.core.riot.port_b_in &= !2;
        }
        if controls.black_and_white {
            self.core.riot.port_b_in &= !8;
        }
        for (port, pressed) in controls.fire.into_iter().enumerate() {
            self.core.tia.set_fire(port, pressed);
        }
    }

    pub fn frames(&self) -> u64 {
        self.core.frames
    }

    /// The picture's size and colour codes: 160 columns of the visible lines.
    pub fn picture(&self) -> (usize, &[u8]) {
        let (top, height) = if self.core.pal() {
            (35, 274)
        } else {
            (26, 228)
        };
        (
            height,
            &self.core.frame[top * tia::WIDTH..(top + height) * tia::WIDTH],
        )
    }
}

impl Machine for Atari2600 {
    fn clock_hz(&self) -> u64 {
        self.core.cpu_hz()
    }
    fn frame_hz(&self) -> u64 {
        if self.core.pal() { 50 } else { 60 }
    }
    fn frame_rate(&self) -> FrameRate {
        FrameRate {
            num: self.core.cpu_hz() as u32,
            den: 76 * self.core.frame_lines,
        }
    }
    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> RunStats {
        Clock::new(self.frame_hz()).run(self, running)
    }
    fn step(&mut self) -> u32 {
        let start = self.core.cycles;
        if self.cpu.halted {
            self.core.cycle();
        } else {
            self.cpu.step(&mut self.core);
        }
        (self.core.cycles - start) as u32
    }
    fn halted(&self) -> bool {
        self.cpu.halted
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
        let palette = palette(self.core.pal());
        let (height, pixels) = self.picture();
        // a TIA pixel is about twice as wide as it is high
        let rgb = pixels
            .iter()
            .flat_map(|&colour| {
                let c = palette[usize::from(colour >> 1)];
                [c[0], c[1], c[2], c[0], c[1], c[2]]
            })
            .collect();
        Some((tia::WIDTH as u32 * 2, height as u32, rgb))
    }
    fn read_memory(&self, address: Addr) -> u8 {
        self.core.peek(address as u16)
    }
    fn load(&mut self, address: Addr, bytes: &[u8]) -> usize {
        let mut written = 0;
        for (i, &value) in bytes.iter().enumerate() {
            let address = (address as u16).wrapping_add(i as u16) & 0x1fff;
            if address & 0x1280 == 0x80 {
                self.core.riot.set_ram(address, value);
                written += 1;
            }
        }
        written
    }
    fn set_pc(&mut self, address: Addr) {
        self.cpu.pc = address as u16;
        self.cpu.halted = false;
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.core.audio)
    }
    fn reset(&mut self) {
        // The console has no reset line to the CPU: this is a power cycle with the same cartridge.
        let rom = std::mem::take(&mut self.core.cart.rom);
        let mapper = self.core.cart.mapper;
        let tv = self.core.tv;
        let fingerprint = self.fingerprint;
        *self = Self::new(rom, Some(mapper), tv).expect("the cartridge was accepted before");
        self.fingerprint = fingerprint;
    }
    fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(
            State {
                magic: *b"A262",
                rom: self.fingerprint,
                cpu: self.cpu,
                irq_poll: self.cpu.irq_poll_mask(),
                core: self.core.clone(),
            },
            bincode::config::standard(),
        )
        .expect("2600 state encoding")
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.get(..4) != Some(b"A262") {
            return Err("not an Atari 2600 state".to_string());
        }
        let (mut state, used): (State, usize) = bincode::serde::decode_from_slice(
            bytes,
            bincode::config::standard().with_limit::<4_194_304>(),
        )
        .map_err(|e| format!("invalid Atari 2600 state: {e}"))?;
        let core = &state.core;
        if used != bytes.len()
            || state.rom != self.fingerprint
            || core.tv != self.core.tv
            || core.drawing.len() != LINES * tia::WIDTH
            || core.frame.len() != LINES * tia::WIDTH
            || core.tia.clock >= tia::LINE_CLOCKS
            || core.sample_phase >= self.core.cpu_hz()
            || core.line > LINES + 40
            || !(200..=360).contains(&core.frame_lines)
            || core.cart.mapper != self.core.cart.mapper
            || core.cart.superchip != self.core.cart.superchip
        {
            return Err(
                "this Atari 2600 state belongs to another cartridge or setting".to_string(),
            );
        }
        core.cart.validate()?;
        state.core.cart.rom = std::mem::take(&mut self.core.cart.rom);
        state.cpu.restore_irq_poll_mask(state.irq_poll);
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

    /// Syncs, sets the background and loops: one frame of 262 lines per pass.
    fn program() -> Vec<u8> {
        let code = [
            0xa9, 0x02, 0x85, 0x00, // VSYNC on
            0x85, 0x02, 0x85, 0x02, 0x85, 0x02, // three lines
            0xa9, 0x00, 0x85, 0x00, // VSYNC off
            0xa9, 0x0e, 0x85, 0x09, // white background
            0xa2, 0x00, // LDX #0 (256 lines)
            0x85, 0x02, 0xca, 0xd0, 0xfb, // WSYNC, DEX, BNE
            0x85, 0x02, 0x85, 0x02, 0x85, 0x02, // three more
            0x4c, 0x00, 0xf0,
        ];
        let mut rom = vec![0; 0x1000];
        rom[..code.len()].copy_from_slice(&code);
        rom[0xffd] = 0xf0;
        rom
    }

    #[test]
    fn a_frame_is_262_lines_and_states_resume_exactly() {
        let mut machine = Atari2600::new(program(), None, Tv::Auto).unwrap();
        while machine.frames() < 3 {
            machine.step();
        }
        assert_eq!(machine.frame_rate().den, 76 * 262);
        let (_, pixels) = machine.picture();
        assert!(pixels[160 * 50..160 * 51].iter().all(|&p| p == 0x0e));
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
    }
}
