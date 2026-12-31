//! The MSX1: a Z80 at 3.58 MHz, a TMS9918A (60 Hz) or TMS9929A (50 Hz), an AY-3-8910, an 8255, and four slots of 64 KB that each
//! quarter of the address space is picked from: the BIOS in slot 0, cartridges in 1 and 2, RAM in 3. Facts are rows of
//! `machines/msx/docs/hardware-facts.md`.
//!
//! Time is counted in Z80 clocks: 228 a line, 262 or 313 lines a frame. The CPU runs an instruction, then the chips catch up.
#![forbid(unsafe_code)]

pub mod cart;
pub mod keyboard;
mod state;
pub mod tape;

use ay_3_8910::Ay3_8910;
use cart::Cart;
use machine::Bus;
use machine_shell::Resampler;
use sms_vdp::{Model, Vdp};
use tape::Tape;
use z80::Cpu;

pub const CLOCK_HZ: u32 = 3_579_545;
pub const LINE_CYCLES: u32 = 228;
pub const SAMPLE_RATE: u32 = 48_000;
pub const RAM_SIZE: usize = 0x10000;
/// The levels of the three sound sources together: the PSG, an SCC, the key click.
const PSG_GAIN: f32 = 0.5;
const SCC_GAIN: f32 = 0.5;
const CLICK_GAIN: f32 = 0.1;

/// The BIOS's byte that says which country's machine it is for: bit 7 is set for 50 Hz (fact BI1).
const BIOS_VERSION: usize = 0x2B;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tv {
    Hz60,
    Hz50,
}

impl Tv {
    pub fn lines(self) -> u16 {
        match self {
            Tv::Hz60 => 262,
            Tv::Hz50 => 313,
        }
    }
}

/// The joystick's controls behind `Joy1` or `Joy2`, in the order of the PSG's port A bits (fact JS1).
pub const CONTROLS: [&str; 6] = ["Up", "Down", "Left", "Right", "Fire1", "Fire2"];

#[derive(Clone)]
pub struct System {
    pub vdp: Vdp,
    pub psg: Ay3_8910,
    psg_clock: u32,
    pub sound: Resampler,
    pub bios: Vec<u8>,
    pub carts: [Option<Cart>; 2],
    pub ram: Vec<u8>,
    pub tape: Option<Tape>,
    pub tv: Tv,
    /// The keys and controls held: a bit for each. The host's business, so not in a save state.
    pub keys: [u8; 11],
    pub joysticks: [u8; 2],
    /// The 8255's port A (the slot of each quarter) and port C (keyboard row, motor, tape output, CAPS lamp, key click).
    pub slots: u8,
    pub port_c: u8,
    ppi_mode: u8,
    pub line: u16,
    pub line_cycle: u32,
    waits: u32,
    pub frame_done: bool,
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
}

impl System {
    fn slot(&self, address: u16) -> u8 {
        self.slots >> (address >> 14 << 1) & 3
    }

    pub fn peek(&self, address: u16) -> u8 {
        let a = usize::from(address);
        match self.slot(address) {
            0 => self.bios.get(a).copied().unwrap_or(0xFF),
            3 => self.ram[a],
            n => self.carts[usize::from(n) - 1]
                .as_ref()
                .map_or(0xFF, |c| c.read(address)),
        }
    }

    pub fn motor(&self) -> bool {
        self.port_c & 0x10 == 0
    }

    /// The PSG's port A: the joystick port B selects, and the tape's signal in bit 7.
    fn port_a(&self) -> u8 {
        let port_b = self.psg.io_port_latch(1);
        let stick = self.joysticks[usize::from(port_b >> 6 & 1)];
        let tape = self.tape.as_ref().is_some_and(|t| t.position.level);
        !stick & 0x3F | 0x40 | u8::from(tape) << 7
    }

    fn sound_level(&self) -> f32 {
        let scc: f32 = self
            .carts
            .iter()
            .flatten()
            .filter_map(Cart::scc)
            .map(|s| s.output())
            .sum();
        let click = if self.port_c & 0x80 != 0 {
            CLICK_GAIN
        } else {
            0.0
        };
        self.psg.output() * PSG_GAIN + scc * SCC_GAIN + click
    }

    fn advance(&mut self, clocks: u32) {
        self.sound.push(self.sound_level(), clocks);
        self.psg_clock += clocks;
        self.psg.tick(self.psg_clock / 2);
        self.psg_clock %= 2;
        for cart in self.carts.iter_mut().flatten() {
            cart.tick(clocks);
        }
        if self.motor()
            && let Some(tape) = &mut self.tape
        {
            tape.run(clocks, CLOCK_HZ);
        }
        self.line_cycle += clocks;
        while self.line_cycle >= LINE_CYCLES {
            self.line_cycle -= LINE_CYCLES;
            self.line += 1;
            if self.line == self.tv.lines() {
                self.line = 0;
                self.frame_done = true;
            }
            self.vdp.start_line(self.line);
            if self.line == self.vdp.height() {
                self.vdp.frame_event();
            }
        }
    }

    /// A write to the 8255: port A and C, or the control word, which sets one bit of port C when its own bit 7 is clear.
    fn write_ppi(&mut self, register: u8, value: u8) {
        match register {
            0 => self.slots = value,
            2 => self.port_c = value,
            3 if value & 0x80 == 0 => {
                let bit = 1 << (value >> 1 & 7);
                self.port_c = if value & 1 != 0 {
                    self.port_c | bit
                } else {
                    self.port_c & !bit
                };
            }
            3 => {
                // a mode word clears the output ports
                self.ppi_mode = value;
                (self.slots, self.port_c) = (0, 0);
            }
            _ => {}
        }
    }

    fn read_ppi(&self, register: u8) -> u8 {
        match register {
            0 => self.slots,
            1 => self
                .keys
                .get(usize::from(self.port_c & 15))
                .map_or(0xFF, |held| !held),
            2 => self.port_c,
            _ => self.ppi_mode,
        }
    }

    #[cfg(feature = "debug")]
    fn log(&mut self, chip: u8, address: u16, value: u8) {
        self.write_log.push(
            chip,
            self.line,
            Some(self.line_cycle),
            address.into(),
            value.into(),
        );
    }
}

#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 4] = ["vdp", "psg", "ppi", "mapper"];
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 2] = ["background", "sprites"];

impl Bus for System {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
        self.peek(address)
    }

    fn write(&mut self, address: u16, value: u8) {
        match self.slot(address) {
            0 => {}
            3 => self.ram[usize::from(address)] = value,
            n => {
                let hit = self.carts[usize::from(n) - 1]
                    .as_mut()
                    .is_some_and(|c| c.write(address, value));
                #[cfg(feature = "debug")]
                if hit {
                    self.log(3, address, value);
                }
                let _ = hit;
            }
        }
    }

    /// Every opcode fetch waits one clock (fact CP1).
    fn fetch_opcode(&mut self, address: u16) -> u8 {
        self.waits += 1;
        self.read(address)
    }

    fn read_io(&mut self, port: u16) -> u8 {
        match port as u8 {
            0x98 => self.vdp.read_data(),
            0x99 => self.vdp.read_status(),
            0xA2 if self.psg.selected_register() == 14 && self.psg.register_valid() => {
                self.port_a()
            }
            0xA2 => self.psg.read(),
            p @ 0xA8..=0xAB => self.read_ppi(p & 3),
            _ => 0xFF,
        }
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let port = port as u8;
        #[cfg(feature = "debug")]
        if let Some(chip) = match port {
            0x98 | 0x99 => Some(0),
            0xA0 | 0xA1 => Some(1),
            0xA8..=0xAB => Some(2),
            _ => None,
        } {
            self.log(chip, port.into(), value);
        }
        match port {
            0x98 => self.vdp.write_data(value),
            0x99 => self.vdp.write_control(value),
            0xA0 => self.psg.select_register(value & 15),
            0xA1 => self.psg.write(value),
            0xA8..=0xAB => self.write_ppi(port & 3, value),
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct Msx {
    pub cpu: Cpu,
    pub sys: System,
}

impl Msx {
    /// `tv`: `None` takes what the BIOS was made for.
    pub fn new(bios: Vec<u8>, carts: [Option<Cart>; 2], tv: Option<Tv>) -> Result<Self, String> {
        // 32 KB of BIOS and BASIC; C-BIOS has 16 KB more behind them
        if !(0x8000..=0x10000).contains(&bios.len()) {
            return Err(format!(
                "an MSX1's BIOS and BASIC are 32 KB, this file has {} bytes",
                bios.len()
            ));
        }
        let tv = tv.unwrap_or(if bios[BIOS_VERSION] & 0x80 != 0 {
            Tv::Hz50
        } else {
            Tv::Hz60
        });
        let mut vdp = Vdp::new(Model::Tms9918);
        vdp.start_line(0);
        Ok(Self {
            cpu: Cpu::new(),
            sys: System {
                vdp,
                psg: Ay3_8910::new(),
                psg_clock: 0,
                sound: Resampler::new(CLOCK_HZ.into(), SAMPLE_RATE),
                bios,
                carts,
                ram: vec![0; RAM_SIZE],
                tape: None,
                tv,
                keys: [0; 11],
                joysticks: [0; 2],
                slots: 0,
                port_c: 0,
                ppi_mode: 0x9B,
                line: 0,
                line_cycle: 0,
                waits: 0,
                frame_done: false,
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
            },
        })
    }

    /// The reset button: the CPU starts again from the BIOS; the RAM keeps what it has.
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        let s = &mut self.sys;
        (s.slots, s.port_c, s.ppi_mode) = (0, 0, 0x9B);
        s.psg = Ay3_8910::new();
        s.vdp.set_register(1, 0);
        for cart in s.carts.iter_mut().flatten() {
            cart.reset();
        }
    }

    /// One instruction: its clocks, and whether a frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        if self.sys.vdp.irq() {
            self.cpu.request_interrupt();
        }
        self.sys.waits = u32::from(self.cpu.halted);
        let clocks = u32::from(self.cpu.step(&mut self.sys)) + self.sys.waits;
        self.sys.advance(clocks);
        (clocks, std::mem::take(&mut self.sys.frame_done))
    }

    pub fn run_frame(&mut self) {
        while !self.step().1 {}
    }

    pub fn key_at(&mut self, (row, bit): keyboard::Place, pressed: bool) {
        let row = &mut self.sys.keys[usize::from(row)];
        *row = *row & !(1 << bit) | u8::from(pressed) << bit;
    }

    /// Presses or releases a key of the keyboard or a joystick's control (`Joy1Up`); false for another name.
    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        if let Some(place) = keyboard::place(name) {
            self.key_at(place, pressed);
            return true;
        }
        let (n, control) = match name.strip_prefix("Joy").and_then(|r| r.split_at_checked(1)) {
            Some(("1", c)) => (0, c),
            Some(("2", c)) => (1, c),
            _ => return false,
        };
        let Some(bit) = CONTROLS.iter().position(|c| *c == control) else {
            return false;
        };
        let held = &mut self.sys.joysticks[n];
        *held = *held & !(1 << bit) | u8::from(pressed) << bit;
        true
    }

    pub fn frame(&self) -> (u32, u32, Vec<u8>) {
        let (w, h, rgb) = self.sys.vdp.frame();
        (w as u32, h as u32, rgb.to_vec())
    }
}

#[cfg(test)]
mod tests;
