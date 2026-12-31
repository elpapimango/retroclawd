//! The ColecoVision: a Z80 at 3.58 MHz, 8 KB of BIOS, 1 KB of RAM, a TMS9928A, an SN76489 and a cartridge of up to 32 KB (or a
//! "MegaCart" of 16 KB banks). Facts are rows of `machines/coleco/docs/hardware-facts.md` (CV1...).
//!
//! Time is counted in Z80 clocks: 228 a line, 262 lines a frame (313 on a PAL console). The CPU runs an instruction, then the chips
//! catch up; a line's picture is drawn when the line begins.
#![forbid(unsafe_code)]

mod state;

use machine::Bus;
use machine_shell::Resampler;
use sms_vdp::{Model, Vdp};
use sn76489::{Psg, Variant};
use z80::Cpu;

pub const BIOS_SIZE: usize = 0x2000;
pub const RAM_SIZE: usize = 0x400;
pub const LINE_CYCLES: u32 = 228;
pub const SAMPLE_RATE: u32 = 48_000;
/// Clocks of one step of the sound chip.
const PSG_STEP: u32 = 16;
/// How loud the four channels at full volume are together.
const GAIN: f32 = 0.25;
/// The Z80 clocks the sound chip holds the CPU at each write (fact CV7).
const PSG_WAIT: u32 = 32;
const BANK: usize = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tv {
    Ntsc,
    Pal,
}

impl Tv {
    pub fn clock_hz(self) -> u32 {
        match self {
            Tv::Ntsc => 3_579_545,
            Tv::Pal => 3_546_893,
        }
    }

    pub fn lines(self) -> u16 {
        match self {
            Tv::Ntsc => 262,
            Tv::Pal => 313,
        }
    }
}

/// The names of the controls of one controller, behind `Joy1` or `Joy2`.
pub const CONTROLS: [&str; 18] = [
    "Up", "Right", "Down", "Left", "Fire1", "Fire2", "Key0", "Key1", "Key2", "Key3", "Key4",
    "Key5", "Key6", "Key7", "Key8", "Key9", "Star", "Hash",
];
const FIRE1: usize = 4;
const FIRE2: usize = 5;
const FIRST_KEY: usize = 6;
/// What the keypad puts on the four data lines for 0-9, `*` and `#` (fact CV5).
const KEYPAD: [u8; 12] = [
    0x0A, 0x0D, 0x07, 0x0C, 0x02, 0x03, 0x0E, 0x05, 0x01, 0x0B, 0x09, 0x06,
];

/// A cartridge: up to 32 KB at `$8000`, or a MegaCart (fact CV6).
#[derive(Clone)]
pub struct Cart {
    rom: Vec<u8>,
    /// The bank at `$C000` of a MegaCart.
    pub bank: u8,
}

impl Cart {
    pub fn new(rom: Vec<u8>) -> Result<Self, String> {
        let banked = rom.len() > 2 * BANK;
        if rom.is_empty()
            || rom.len() > 64 * BANK
            || banked && (!rom.len().is_multiple_of(BANK) || !(rom.len() / BANK).is_power_of_two())
        {
            return Err(format!(
                "a ColecoVision cartridge has up to 32 KB, or 64 KB to 1 MB in powers of two; this file has {} bytes",
                rom.len()
            ));
        }
        Ok(Self { rom, bank: 0 })
    }

    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    fn banks(&self) -> usize {
        if self.rom.len() > 2 * BANK {
            self.rom.len() / BANK
        } else {
            0
        }
    }

    /// `offset` counts from `$8000`.
    fn read(&self, offset: usize) -> u8 {
        let at = match self.banks() {
            0 => offset,
            banks if offset < BANK => (banks - 1) * BANK + offset,
            _ => usize::from(self.bank) * BANK + offset - BANK,
        };
        self.rom.get(at).copied().unwrap_or(0xFF)
    }

    /// A read of the last 64 addresses picks the bank, before the byte is read.
    fn touch(&mut self, offset: usize) {
        if offset >= 0x7FC0 && self.banks() != 0 {
            self.bank = (offset & (self.banks() - 1)) as u8;
        }
    }
}

#[derive(Clone)]
pub struct System {
    pub vdp: Vdp,
    pub psg: Psg,
    pub sound: Resampler,
    pub ram: [u8; RAM_SIZE],
    pub bios: Vec<u8>,
    pub cart: Option<Cart>,
    pub tv: Tv,
    /// The controls held, a bit for each of [`CONTROLS`]. The host's business, so not in a save state.
    pub held: [u32; 2],
    /// The controllers answer with their sticks, not their keypads.
    pub sticks: bool,
    pub line: u16,
    pub line_cycle: u32,
    psg_clocks: u32,
    /// The VDP's interrupt line as the CPU's NMI pin last saw it.
    nmi_line: bool,
    /// Clocks the instruction being run takes beyond the Z80's own.
    waits: u32,
    pub frame_done: bool,
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
}

impl System {
    pub fn peek(&self, address: u16) -> u8 {
        let a = usize::from(address);
        match a {
            0..0x2000 => self.bios[a],
            0x6000..0x8000 => self.ram[a % RAM_SIZE],
            0x8000.. => self.cart.as_ref().map_or(0xFF, |c| c.read(a - 0x8000)),
            _ => 0xFF,
        }
    }

    /// Controller `n` as its port reads: every line is high until something pulls it down (facts CV4, CV5).
    fn controller(&self, n: usize) -> u8 {
        let held = |control: usize| self.held[n] >> control & 1 != 0;
        let mut low = 0;
        if self.sticks {
            low |= (self.held[n] & 0x0F) as u8;
            low |= u8::from(held(FIRE1)) << 6;
        } else {
            low |= u8::from(held(FIRE2)) << 6;
            if let Some(key) = (0..KEYPAD.len()).find(|k| held(FIRST_KEY + k)) {
                low |= !KEYPAD[key] & 0x0F;
            }
        }
        0x7F & !low
    }

    fn advance(&mut self, clocks: u32) {
        self.psg_clocks += clocks;
        while self.psg_clocks >= PSG_STEP {
            self.psg_clocks -= PSG_STEP;
            self.psg.tick();
            self.sound.push(self.psg.output() * GAIN, PSG_STEP);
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

    #[cfg(feature = "debug")]
    fn log(&mut self, chip: u8, port: u8, value: u8) {
        self.write_log.push(
            chip,
            self.line,
            Some(self.line_cycle),
            port.into(),
            value.into(),
        );
    }
}

#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 2] = ["vdp", "psg"];
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 2] = ["background", "sprites"];

impl Bus for System {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
        if let (0x8000.., Some(cart)) = (address, &mut self.cart) {
            cart.touch(usize::from(address) - 0x8000);
        }
        self.peek(address)
    }

    fn write(&mut self, address: u16, value: u8) {
        if (0x6000..0x8000).contains(&address) {
            self.ram[usize::from(address) % RAM_SIZE] = value;
        }
    }

    /// Every opcode fetch waits one clock (fact CV2).
    fn fetch_opcode(&mut self, address: u16) -> u8 {
        self.waits += 1;
        self.read(address)
    }

    fn read_io(&mut self, port: u16) -> u8 {
        match port as u8 {
            p @ 0xA0..=0xBF if p & 1 == 0 => self.vdp.read_data(),
            0xA0..=0xBF => self.vdp.read_status(),
            p @ 0xE0.. => self.controller(usize::from(p >> 1 & 1)),
            _ => 0xFF,
        }
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let port = port as u8;
        match port {
            0x80..=0x9F => self.sticks = false,
            0xC0..=0xDF => self.sticks = true,
            0xA0..=0xBF => {
                #[cfg(feature = "debug")]
                self.log(0, port, value);
                if port & 1 == 0 {
                    self.vdp.write_data(value);
                } else {
                    self.vdp.write_control(value);
                }
            }
            0xE0.. => {
                #[cfg(feature = "debug")]
                self.log(1, port, value);
                self.psg.write(value);
                self.waits += PSG_WAIT;
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct ColecoVision {
    pub cpu: Cpu,
    pub sys: System,
}

impl ColecoVision {
    pub fn new(bios: Vec<u8>, cart: Option<Vec<u8>>, tv: Tv) -> Result<Self, String> {
        if bios.len() != BIOS_SIZE {
            return Err(format!(
                "the ColecoVision's BIOS is {BIOS_SIZE} bytes, this file has {}",
                bios.len()
            ));
        }
        let mut vdp = Vdp::new(Model::Tms9918);
        vdp.start_line(0);
        Ok(Self {
            cpu: Cpu::new(),
            sys: System {
                vdp,
                psg: Psg::with_variant(Variant::Ti),
                sound: Resampler::new(tv.clock_hz().into(), SAMPLE_RATE),
                ram: [0; RAM_SIZE],
                bios,
                cart: cart.map(Cart::new).transpose()?,
                tv,
                held: [0; 2],
                sticks: false,
                line: 0,
                line_cycle: 0,
                psg_clocks: 0,
                nmi_line: false,
                waits: 0,
                frame_done: false,
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
            },
        })
    }

    /// The reset button: it resets the CPU and nothing else (fact CV8).
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        if let Some(cart) = &mut self.sys.cart {
            cart.bank = 0;
        }
    }

    /// One instruction: its clocks, and whether a frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        // the VDP's interrupt goes to the NMI pin, which answers to the edge (fact CV3)
        let line = self.sys.vdp.irq();
        if line && !self.sys.nmi_line {
            self.cpu.request_nmi();
        }
        self.sys.nmi_line = line;
        self.sys.waits = u32::from(self.cpu.halted);
        let clocks = u32::from(self.cpu.step(&mut self.sys)) + self.sys.waits;
        self.sys.advance(clocks);
        (clocks, std::mem::take(&mut self.sys.frame_done))
    }

    pub fn run_frame(&mut self) {
        while !self.step().1 {}
    }

    /// Presses or releases `Joy1Up`, `Joy2Key5`...; false for a name that is none of the controls.
    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        let (n, control) = match name.strip_prefix("Joy").and_then(|r| r.split_at_checked(1)) {
            Some(("1", c)) => (0, c),
            Some(("2", c)) => (1, c),
            _ => return false,
        };
        let Some(bit) = CONTROLS.iter().position(|c| *c == control) else {
            return false;
        };
        if pressed {
            self.sys.held[n] |= 1 << bit;
        } else {
            self.sys.held[n] &= !(1 << bit);
        }
        true
    }

    pub fn frame(&self) -> (u32, u32, Vec<u8>) {
        let (w, h, rgb) = self.sys.vdp.frame();
        (w as u32, h as u32, rgb.to_vec())
    }
}

#[cfg(test)]
mod tests;
