//! The Commodore PET: a 6502 at 1 MHz, two 6520 PIAs (keyboard, cassette, IEEE-488), a 6522 VIA, a character display, and in the later
//! models a 6545 CRTC. Facts are rows of `machines/commodore/docs/pet-facts.md`.
//!
//! The CPU runs an instruction, then the chips, the tape, the IEEE-488 bus and the raster catch up with it.
#![forbid(unsafe_code)]

pub mod ieee;
pub mod keyboard;
mod state;
pub mod video;

use c64_tape::{Tape, TapePlayer};
use d64::D64;
use ieee::{Device, Lines};
use machine::Bus;
use machine_shell::Resampler;
use mos6502::Cpu;
use pia_6520::{Pia, Side};
use serde::{Deserialize, Serialize};
use via6522::Via;
use video::{Crtc, DISCRETE, Geometry, Glyphs, MAX_LINES};

pub const CLOCK_HZ: u32 = 1_000_000;
pub const SAMPLE_RATE: u32 = 48_000;
const GAIN: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The first PET: BASIC 1.
    Pet2001,
    /// The 2001-N and CBM 3032: BASIC 2.
    Cbm3032,
    /// BASIC 4 and a CRTC, 40 columns.
    Cbm4032,
    /// 80 columns and the business keyboard.
    Cbm8032,
}

impl Model {
    pub fn has_crtc(self) -> bool {
        matches!(self, Model::Cbm4032 | Model::Cbm8032)
    }

    pub fn columns(self) -> usize {
        if self == Model::Cbm8032 { 80 } else { 40 }
    }

    pub fn business_keyboard(self) -> bool {
        self == Model::Cbm8032
    }

    /// The bytes of its BASIC, from the end of which it reaches down from `$E000`.
    pub fn basic_size(self) -> usize {
        if self.has_crtc() { 0x3000 } else { 0x2000 }
    }
}

#[derive(Clone)]
pub struct Roms {
    pub basic: Vec<u8>,
    pub editor: Vec<u8>,
    pub kernal: Vec<u8>,
    pub characters: Vec<u8>,
}

/// The sound on the VIA's `CB2`: its shift register going round, a bit every two underflows of timer 2 (fact PS1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Shifter {
    pattern: u8,
    latch: u8,
    control: u8,
    clocks: u32,
}

impl Shifter {
    fn running(self) -> bool {
        self.control & 0x1C == 0x10
    }

    fn bit_clocks(self) -> u32 {
        2 * (u32::from(self.latch) + 2)
    }
}

/// A program that waits for BASIC's prompt.
#[derive(Clone)]
struct Program {
    address: u16,
    bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct System {
    pub model: Model,
    pub roms: Roms,
    pub ram: Vec<u8>,
    pub screen: Vec<u8>,
    pub pia1: Pia,
    pub pia2: Pia,
    pub via: Via,
    pub crtc: Crtc,
    shifter: Shifter,
    pub sound: Resampler,
    pub tape: Option<TapePlayer>,
    pub disk: Option<D64>,
    pub device: Device,
    /// The keys held: a bit for each. The host's business, so not in a save state.
    pub keys: [u8; 10],
    pub line: u16,
    pub line_clock: u32,
    /// The pixels of the frame being drawn and of the last whole one, a byte each; and the size of the latter.
    drawing: Vec<u8>,
    shown: Vec<u8>,
    size: (usize, usize),
    pub frame_done: bool,
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
}

#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 4] = ["pia1", "pia2", "via", "crtc"];
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 1] = ["text"];

impl System {
    pub fn geometry(&self) -> Geometry {
        if self.model.has_crtc() {
            self.crtc.geometry()
        } else {
            DISCRETE
        }
    }

    fn rom(&self, address: u16) -> Option<u8> {
        let a = usize::from(address);
        let basic = 0xE000 - self.roms.basic.len();
        match address {
            0xF000.. => Some(self.roms.kernal[a - 0xF000]),
            0xE000..=0xE7FF => Some(self.roms.editor[a - 0xE000]),
            0x9000..=0xDFFF if a >= basic => Some(self.roms.basic[a - basic]),
            _ => None,
        }
    }

    /// The memory without the chips: what is not there reads the last byte on the bus, the high byte of the address (fact PM2).
    fn memory(&self, address: u16) -> u8 {
        let a = usize::from(address);
        let open = (address >> 8) as u8;
        match address {
            0..=0x7FFF => self.ram.get(a).copied().unwrap_or(open),
            0x8000..=0x8FFF => self.screen[a & (self.screen.len() - 1)],
            _ => self.rom(address).unwrap_or(open),
        }
    }

    pub fn peek(&self, address: u16) -> u8 {
        if address & 0xFF00 != 0xE800 {
            return self.memory(address);
        }
        let mut value = 0xFF;
        let mut hit = false;
        let register = address as u8;
        for (bit, chip) in [(0x10, 0), (0x20, 1), (0x40, 2), (0x80, 3)] {
            if register & bit != 0 && (chip != 3 || self.model.has_crtc()) {
                hit = true;
                value &= match chip {
                    0 => self.pia1.peek(register & 3),
                    1 => self.pia2.peek(register & 3),
                    2 => self.via.peek(register & 15),
                    _ => self.crtc.read(),
                };
            }
        }
        if hit { value } else { 0xE8 }
    }

    /// The lines of the IEEE-488 bus as the computer drives them (fact PI1).
    fn driven(&self) -> Lines {
        let port_b = self.via.port_b | !self.via.ddr_b;
        Lines {
            data: self.pia2.pins(Side::B) | !self.pia2_data_direction(),
            atn: port_b & 4 != 0,
            nrfd: port_b & 2 != 0,
            ndac: self.pia2.c2_output(Side::A).unwrap_or(true),
            dav: self.pia2.c2_output(Side::B).unwrap_or(true),
            eoi: self.pia1.c2_output(Side::A).unwrap_or(true),
        }
    }

    fn pia2_data_direction(&self) -> u8 {
        // the data lines' drivers are always on; an input pin of the PIA leaves them high
        !(self.pia2.drive(Side::B) & !self.pia2.pins(Side::B))
    }

    pub fn motor(&self) -> bool {
        !self.pia1.c2_output(Side::B).unwrap_or(true)
    }

    /// The tape moves while the motor is on and the program listens: the computer turns the motor on as soon as a key of the recorder is
    /// down, which here it always is (fact PT2).
    pub fn tape_moves(&self) -> bool {
        self.motor() && self.pia1.peek(1) & 1 != 0
    }

    pub fn lower_case(&self) -> bool {
        self.via.ca2_output_level().unwrap_or(true)
    }

    /// Puts the levels of the world on the chips' pins.
    fn inputs(&mut self) {
        let mut bus = self.driven();
        if let Some(disk) = &mut self.disk {
            self.device.run(disk, bus.and(self.device.out()));
            bus = bus.and(self.device.out());
        }
        let row = usize::from(self.pia1.pins(Side::A) & 15);
        self.pia1
            .set_input(Side::B, self.keys.get(row).map_or(0xFF, |k| !k));
        let sense = if self.tape.is_some() { 0 } else { 0x10 };
        self.pia1
            .set_input(Side::A, 0xAF | sense | u8::from(bus.eoi) << 6);
        self.pia2.set_input(Side::A, bus.data);
        self.pia2.set_c1(Side::A, bus.atn);
        let shown = self.line < self.shown_lines();
        self.pia1.set_c1(Side::B, shown);
        let port_b = 0x1E
            | u8::from(bus.ndac)
            | u8::from(shown) << 5
            | u8::from(bus.nrfd) << 6
            | u8::from(bus.dav) << 7;
        self.via.set_external_port_b(port_b);
    }

    fn shown_lines(&self) -> u16 {
        let g = self.geometry();
        (g.rows * g.row_lines).min(g.lines.saturating_sub(1))
    }

    fn sound_level(&self) -> f32 {
        let high = if self.shifter.running() {
            self.shifter.pattern & 0x80 != 0
        } else {
            self.via.cb2_output_level().unwrap_or(false)
        };
        if high { GAIN } else { 0.0 }
    }

    fn draw_line(&mut self) {
        let g = self.geometry();
        let line = usize::from(self.line);
        if self.line >= self.shown_lines() || line >= MAX_LINES {
            return;
        }
        let columns = self.model.columns();
        let width = columns * 8;
        let row = usize::from(self.line / g.row_lines);
        let (start, invert) = if self.model.has_crtc() {
            let start = self.crtc.start();
            // bit 12 of the address turns the whole screen round when it is clear (fact PV4)
            (
                usize::from(start) * (columns / 40),
                if start & 0x1000 == 0 { 0xFF } else { 0 },
            )
        } else {
            (0, 0)
        };
        let glyphs = Glyphs {
            rom: &self.roms.characters,
            lower_case: self.lower_case(),
        };
        // the first PET blanks its screen with the line that is EOI (fact PV5)
        let blank = self.model == Model::Pet2001 && !self.pia1.c2_output(Side::A).unwrap_or(true);
        #[cfg(feature = "debug")]
        let blank = blank || self.hidden_layers & 1 != 0;
        let out = &mut self.drawing[line * width..][..width];
        for (column, pixels) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let code = self.screen[(start + row * columns + column) & (self.screen.len() - 1)];
            let bits = if blank {
                0
            } else {
                glyphs.line(code, self.line % g.row_lines) ^ invert
            };
            for (x, p) in pixels.iter_mut().enumerate() {
                *p = bits >> (7 - x) & 1;
            }
        }
    }

    fn advance(&mut self, clocks: u32) {
        // sound: up to the next change of the shift register, then on
        let mut left = clocks;
        while self.shifter.running() && self.shifter.clocks <= left {
            let part = self.shifter.clocks;
            self.sound.push(self.sound_level(), part);
            left -= part;
            self.shifter.pattern = self.shifter.pattern.rotate_left(1);
            self.shifter.clocks = self.shifter.bit_clocks();
        }
        self.sound.push(self.sound_level(), left);
        if self.shifter.running() {
            self.shifter.clocks -= left;
        }

        self.via.tick(clocks as u8);
        self.pia1.tick(clocks);
        self.pia2.tick(clocks);
        let moves = self.tape_moves();
        if let Some(tape) = &mut self.tape {
            if moves {
                tape.play();
            } else {
                tape.pause();
            }
            for _ in 0..tape.tick(clocks).min(2) {
                self.pia1.set_c1(Side::A, false);
                self.pia1.set_c1(Side::A, true);
            }
        }
        self.line_clock += clocks;
        let mut g = self.geometry();
        while self.line_clock >= g.line_clocks {
            self.line_clock -= g.line_clocks;
            self.line += 1;
            if self.line >= g.lines {
                self.line = 0;
                self.end_frame();
            }
            self.draw_line();
            g = self.geometry();
        }
        self.inputs();
    }

    fn end_frame(&mut self) {
        self.frame_done = true;
        let lines = usize::from(self.shown_lines()).min(MAX_LINES);
        if lines > 0 {
            self.size = (self.model.columns() * 8, lines);
        }
        std::mem::swap(&mut self.drawing, &mut self.shown);
        self.drawing.fill(0);
    }

    fn irq(&self) -> bool {
        let pia = |p: &Pia| p.irq(Side::A) || p.irq(Side::B);
        pia(&self.pia1) || pia(&self.pia2) || self.via.peek(13) & 0x80 != 0
    }

    fn write_io(&mut self, address: u16, value: u8) {
        let register = address as u8;
        for (bit, chip) in [(0x10, 0u8), (0x20, 1), (0x40, 2), (0x80, 3)] {
            if register & bit == 0 || chip == 3 && !self.model.has_crtc() {
                continue;
            }
            #[cfg(feature = "debug")]
            self.write_log.push(
                chip,
                self.line,
                Some(self.line_clock),
                address.into(),
                value.into(),
            );
            match chip {
                0 => self.pia1.write(register & 3, value),
                1 => self.pia2.write(register & 3, value),
                2 => {
                    match register & 15 {
                        8 => self.shifter.latch = value,
                        10 => self.shifter.pattern = value,
                        11 => {
                            let was = self.shifter.running();
                            self.shifter.control = value;
                            if !was {
                                self.shifter.clocks = self.shifter.bit_clocks();
                            }
                        }
                        _ => {}
                    }
                    self.via.write(register & 15, value);
                }
                _ if register & 1 == 0 => self.crtc.selected = value & 31,
                _ => self.crtc.write(value),
            }
        }
    }
}

impl Bus for System {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
        let value = self.peek(address);
        if address & 0xFF00 == 0xE800 {
            let register = address as u8;
            if register & 0x10 != 0 {
                self.pia1.read(register & 3);
            }
            if register & 0x20 != 0 {
                self.pia2.read(register & 3);
            }
            if register & 0x40 != 0 {
                self.via.read(register & 15);
            }
        }
        value
    }

    fn write(&mut self, address: u16, value: u8) {
        let a = usize::from(address);
        match address {
            0..=0x7FFF => {
                if let Some(byte) = self.ram.get_mut(a) {
                    *byte = value;
                }
            }
            0x8000..=0x8FFF => {
                let at = a & (self.screen.len() - 1);
                self.screen[at] = value;
            }
            0xE800..=0xE8FF => self.write_io(address, value),
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct Pet {
    pub cpu: Cpu,
    pub sys: System,
    program: Option<Program>,
}

/// `READY.` in screen codes: BASIC's prompt.
const PROMPT: [u8; 6] = [0x12, 0x05, 0x01, 0x04, 0x19, 0x2E];
/// Where a BASIC program begins.
const START: u16 = 0x0401;

impl Pet {
    pub fn new(model: Model, ram_kb: usize, roms: Roms) -> Result<Self, String> {
        for (what, bytes, size) in [
            ("BASIC", &roms.basic, model.basic_size()),
            ("editor", &roms.editor, 0x800),
            ("KERNAL", &roms.kernal, 0x1000),
        ] {
            if bytes.len() != size {
                return Err(format!(
                    "the {what} ROM of this model has {size} bytes, this file has {}",
                    bytes.len()
                ));
            }
        }
        if ![0x800, 0x1000].contains(&roms.characters.len()) {
            return Err(format!(
                "a character ROM has 2048 or 4096 bytes, this file has {}",
                roms.characters.len()
            ));
        }
        if ![4, 8, 16, 32].contains(&ram_kb) {
            return Err(format!("a PET has 4, 8, 16 or 32 KB of RAM, not {ram_kb}"));
        }
        let pixels = model.columns() * 8 * MAX_LINES;
        let mut pet = Self {
            cpu: Cpu::new(),
            sys: System {
                model,
                roms,
                ram: vec![0; ram_kb << 10],
                screen: vec![0; model.columns() / 40 * 0x400],
                pia1: Pia::new(),
                pia2: Pia::new(),
                via: Via::new(),
                crtc: Crtc::new(),
                shifter: Shifter::default(),
                sound: Resampler::new(CLOCK_HZ.into(), SAMPLE_RATE),
                tape: None,
                disk: None,
                device: Device::new(8),
                keys: [0; 10],
                line: 0,
                line_clock: 0,
                drawing: vec![0; pixels],
                shown: vec![0; pixels],
                size: (model.columns() * 8, 200),
                frame_done: false,
                #[cfg(feature = "debug")]
                hidden_layers: 0,
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
            },
            program: None,
        };
        pet.reset();
        Ok(pet)
    }

    pub fn reset(&mut self) {
        let s = &mut self.sys;
        s.pia1.reset();
        s.pia2.reset();
        s.via = Via::new();
        s.shifter = Shifter::default();
        let changed = s.device.changed;
        s.device = Device::new(s.device.address);
        s.device.changed = changed;
        s.inputs();
        self.cpu.reset(&mut self.sys);
    }

    /// One instruction: its clocks, and whether a frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        if self.sys.irq() {
            self.cpu.request_irq();
        }
        let clocks = self.cpu.step(&mut self.sys).max(1);
        self.sys.advance(clocks);
        let done = std::mem::take(&mut self.sys.frame_done);
        if done && self.program.is_some() && self.at_prompt() {
            self.place_program();
        }
        (clocks, done)
    }

    pub fn run_frame(&mut self) {
        while !self.step().1 {}
    }

    fn at_prompt(&self) -> bool {
        self.sys.screen.windows(PROMPT.len()).any(|w| w == PROMPT)
    }

    /// Where BASIC keeps the ends of the program and of its variables (fact PB1).
    fn basic_pointers(&self) -> [u16; 3] {
        if self.sys.model == Model::Pet2001 {
            [0x7C, 0x7E, 0x80]
        } else {
            [0x2A, 0x2C, 0x2E]
        }
    }

    fn place_program(&mut self) {
        let Some(p) = self.program.take() else {
            return;
        };
        let at = usize::from(p.address);
        self.sys.ram[at..at + p.bytes.len()].copy_from_slice(&p.bytes);
        if p.address == START {
            let end = p.address + p.bytes.len() as u16;
            for pointer in self.basic_pointers() {
                self.sys.ram[usize::from(pointer)..][..2].copy_from_slice(&end.to_le_bytes());
            }
        }
    }

    /// A program goes into the RAM as soon as BASIC shows its prompt, which now may be there already.
    pub fn load_program(&mut self, address: u16, bytes: Vec<u8>) -> Result<(), String> {
        if usize::from(address) + bytes.len() > self.sys.ram.len() {
            return Err(format!(
                "a program of {} bytes at ${address:04X} does not fit in {} KB",
                bytes.len(),
                self.sys.ram.len() >> 10
            ));
        }
        self.program = Some(Program { address, bytes });
        if self.at_prompt() {
            self.place_program();
        }
        Ok(())
    }

    pub fn attach_tape(&mut self, tape: Tape, speed: u32) {
        let mut player = TapePlayer::new(tape);
        player.set_speed_multiplier(speed);
        self.sys.tape = Some(player);
    }

    pub fn attach_disk(&mut self, disk: Option<D64>) {
        self.sys.disk = disk;
        self.sys.device = Device::new(self.sys.device.address);
    }

    pub fn key_at(&mut self, (row, bit): keyboard::Place, pressed: bool) {
        let row = &mut self.sys.keys[usize::from(row)];
        *row = *row & !(1 << bit) | u8::from(pressed) << bit;
    }

    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        let business = self.sys.model.business_keyboard();
        if let Some((_, base)) = keyboard::WITH_SHIFT.iter().find(|k| k.0 == name) {
            return self.key("Shift", pressed) && self.key(base, pressed);
        }
        let place = keyboard::place(business, name);
        if let Some(place) = place {
            self.key_at(place, pressed);
        }
        // a key of the other keyboard is known, and not there
        place.is_some() || keyboard::place(!business, name).is_some()
    }

    pub fn frame(&self) -> (u32, u32, Vec<u8>) {
        let (w, h) = self.sys.size;
        let rgb = self.sys.shown[..w * h]
            .iter()
            .flat_map(|p| if *p != 0 { [0xFF; 3] } else { [0; 3] })
            .collect();
        (w as u32, h as u32, rgb)
    }

    /// Clocks a frame now.
    pub fn frame_clocks(&self) -> u32 {
        let g = self.sys.geometry();
        g.line_clocks * u32::from(g.lines)
    }
}

#[cfg(test)]
mod tests;
