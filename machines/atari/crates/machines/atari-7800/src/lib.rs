//! Atari 7800: a 6502C, the MARIA video chip, 4 KiB of RAM, a 6532 RIOT, the TIA's sound and inputs, and a
//! cartridge that may carry a POKEY. The machine counts MARIA cycles: the CPU takes 4 a cycle, 6 when it talks
//! to the TIA or the RIOT, and none while MARIA reads memory.
//! Source: "7800 Software Guide" (<https://7800.8bitdev.org/index.php/7800_Software_Guide>).
#![forbid(unsafe_code)]

mod cart;

pub use cart::{Cartridge, header, is_7800};

use machine::{AUDIO_SAMPLE_RATE, Addr, Bus, Clock, FrameRate, Machine, RunStats};
use maria::{DMA_START, LINE_CYCLES, Maria};
use pokey::{Pokey, PokeyTimingState};
use riot_6532::Riot;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tia::Channel;

pub const MARIA_NTSC: u64 = 7_159_090;
pub const MARIA_PAL: u64 = 7_093_790;
pub const WIDTH: usize = 320;
const RAM: usize = 0x1000;
/// The first line MARIA reads, and the first one shown.
const FIRST_LINE: u32 = 16;
/// The cycle of a line at which its picture begins.
const DISPLAY_START: u32 = 134;

/// The console switches and controllers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    /// Up, down, left, right per joystick.
    pub joystick: [[bool; 4]; 2],
    /// Left and right button per joystick.
    pub fire: [[bool; 2]; 2],
    pub reset: bool,
    pub select: bool,
    pub pause: bool,
    /// The difficulty switches in position A.
    pub expert: [bool; 2],
}

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 4] = ["maria", "tia", "riot", "pokey"];
#[cfg(feature = "debug")]
const LOG_MARIA: u8 = 0;
#[cfg(feature = "debug")]
const LOG_TIA: u8 = 1;
#[cfg(feature = "debug")]
const LOG_RIOT: u8 = 2;
#[cfg(feature = "debug")]
const LOG_POKEY: u8 = 3;

#[derive(Clone, Serialize, Deserialize)]
pub struct Core {
    pub maria: Maria,
    pub riot: Riot,
    pub pokey: Pokey,
    pub cart: Cartridge,
    pub audio: [Channel; 2],
    ram: Vec<u8>,
    #[serde(skip)]
    bios: Vec<u8>,
    /// `INPTCTRL`: lock (0), MARIA on (1), BIOS off (2), TIA video (3).
    pub control: u8,
    pal: bool,
    buttons: [[bool; 2]; 2],
    /// Colour codes of the frame being drawn and of the last complete one.
    drawing: Vec<u8>,
    frame: Vec<u8>,
    pub line: u32,
    /// MARIA cycles into the line.
    pub x: u32,
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::WriteLog,
    dma_done: bool,
    drawn: bool,
    waiting: bool,
    nmi: bool,
    data_bus: u8,
    frames: u64,
    /// MARIA cycles since power-on.
    pub cycles: u64,
    cpu_phase: u32,
    sample_phase: u64,
    #[serde(skip)]
    samples: Vec<f32>,
}

impl Core {
    pub fn pal(&self) -> bool {
        self.pal
    }
    fn hz(&self) -> u64 {
        if self.pal { MARIA_PAL } else { MARIA_NTSC }
    }
    pub fn lines(&self) -> u32 {
        if self.pal { 313 } else { 263 }
    }
    fn last_line(&self) -> u32 {
        if self.pal { 307 } else { 257 }
    }
    pub fn height(&self) -> usize {
        (self.last_line() - FIRST_LINE + 1) as usize
    }

    /// The console's own chips run on in time.
    fn elapse(&mut self, cycles: u32) {
        self.cycles += u64::from(cycles);
        self.cpu_phase += cycles;
        while self.cpu_phase >= 4 {
            self.cpu_phase -= 4;
            self.riot.tick();
            if self.cart.pokey.is_some() {
                self.pokey.tick();
            }
        }
        self.sample_phase += u64::from(cycles) * u64::from(AUDIO_SAMPLE_RATE);
        let hz = self.hz();
        while self.sample_phase >= hz {
            self.sample_phase -= hz;
            if self.samples.len() >= AUDIO_SAMPLE_RATE as usize {
                self.samples.clear();
            }
            let mut level = tia::mix(&self.audio);
            if self.cart.pokey.is_some() {
                // one TIA voice at full volume against one of the POKEY's, as in ProSystem
                level = (level * 0.75 + self.pokey.output()) * 0.5;
            }
            self.samples.push(level);
        }
    }

    fn advance(&mut self, cycles: u32) {
        self.elapse(cycles);
        let before = self.x;
        self.x += cycles;
        // two sound clocks a line
        if before < LINE_CYCLES / 2 && self.x >= LINE_CYCLES / 2 {
            self.audio[0].clock();
            self.audio[1].clock();
        }
        if !self.dma_done && self.x >= DMA_START {
            self.dma_done = true;
            self.dma();
        }
        if !self.drawn && self.x >= DISPLAY_START {
            self.drawn = true;
            self.draw();
        }
        if self.x >= LINE_CYCLES {
            self.x -= LINE_CYCLES;
            self.audio[0].clock();
            self.audio[1].clock();
            self.dma_done = false;
            self.drawn = false;
            self.waiting = false;
            self.line += 1;
            if self.line >= self.lines() {
                self.line = 0;
                std::mem::swap(&mut self.frame, &mut self.drawing);
                self.frames += 1;
            }
        }
    }

    fn dma(&mut self) {
        if !(FIRST_LINE..=self.last_line()).contains(&self.line) || self.control & 2 == 0 {
            return;
        }
        let mut maria = std::mem::take(&mut self.maria);
        maria.swap();
        let dma = maria.line(self.line == FIRST_LINE, &mut |address| self.peek(address));
        self.maria = maria;
        // the CPU stops on its own cycle boundaries
        let halted = dma.cycles.next_multiple_of(4);
        if halted != 0 {
            self.elapse(halted);
            self.x += halted;
        }
        self.nmi |= dma.interrupt;
    }

    fn draw(&mut self) {
        let Some(row) = self.line.checked_sub(FIRST_LINE).map(|r| r as usize) else {
            return;
        };
        if row >= self.height() {
            return;
        }
        let pixels = &mut self.drawing[row * WIDTH..(row + 1) * WIDTH];
        if self.line == FIRST_LINE || self.control & 2 == 0 {
            pixels.fill(self.maria.register(0x20));
        } else {
            self.maria.render(pixels);
        }
    }

    /// INPT0-5: bit 7 of the input ports.
    fn input(&self, port: u8) -> u8 {
        // a player's two buttons are read apart while the game drives the RIOT's mode pin low
        let split = |player: usize| {
            let mask = if player == 0 { 0x04 } else { 0x10 };
            self.riot.peek(0x283) & mask != 0 && self.riot.peek(0x282) & mask == 0
        };
        let high = match port {
            0..=3 => {
                let player = usize::from(port >> 1);
                // INPT0 and 2 are the right button, 1 and 3 the left one
                split(player) && self.buttons[player][usize::from(1 - (port & 1))]
            }
            _ => {
                let player = usize::from(port - 4);
                split(player) || !(self.buttons[player][0] || self.buttons[player][1])
            }
        };
        u8::from(high) << 7
    }

    fn ram_index(address: u16) -> Option<usize> {
        match address {
            // zero page and stack are windows into the RAM at $2040 and $2140
            0x0000..=0x03ff if address & 0xff >= 0x40 && address & 0x280 != 0x280 => {
                Some(0x800 + usize::from(address & 0x1ff))
            }
            0x1800..=0x27ff => Some(usize::from(address) - 0x1800),
            0x2800..=0x3fff => Some(0x800 + usize::from(address & 0x7ff)),
            _ => None,
        }
    }

    fn pokey_register(&self, address: u16) -> Option<u8> {
        let base = self.cart.pokey?;
        let span = if base == 0x4000 { 0x4000 } else { 0x10 };
        (base..base + span)
            .contains(&address)
            .then_some((address & 15) as u8)
    }

    /// A read without side effects.
    pub fn peek(&self, address: u16) -> u8 {
        if let Some(i) = Self::ram_index(address) {
            return self.ram[i];
        }
        if let Some(register) = self.pokey_register(address) {
            return self.pokey.read(register);
        }
        match address {
            0x0000..=0x03ff if address & 0xe0 == 0 => match address & 0x1f {
                n @ 8..=13 => self.input(n as u8 - 8),
                _ => self.data_bus,
            },
            0x0000..=0x03ff if address & 0xe0 == 0x20 => {
                if address & 0x1f == 0x08 {
                    u8::from(self.line < FIRST_LINE || self.line > self.last_line()) << 7
                } else {
                    self.data_bus
                }
            }
            0x0280..=0x02ff | 0x0380..=0x03ff => self.riot.peek(address),
            0x0480..=0x04ff | 0x0580..=0x05ff => self.riot.ram(address),
            0x4000..=0xffff => {
                let bios = 0x1_0000 - self.bios.len();
                if self.control & 4 == 0 && usize::from(address) >= bios {
                    self.bios[usize::from(address) - bios]
                } else {
                    self.cart.read(address)
                }
            }
            _ => self.data_bus,
        }
    }

    /// Whether the address is on the slow chips' bus.
    fn slow(address: u16) -> bool {
        address < 0x400
            && (address & 0xe0 == 0 && address & 0x280 != 0x280 || address & 0x280 == 0x280)
    }

    pub fn read_bus(&mut self, address: u16) -> u8 {
        while self.waiting {
            self.advance(4);
        }
        self.advance(if Self::slow(address) { 6 } else { 4 });
        let value = match address {
            0x0280..=0x02ff | 0x0380..=0x03ff => self.riot.read(address),
            _ => self.peek(address),
        };
        self.data_bus = value;
        value
    }

    /// The position in the line is in MARIA cycles.
    #[cfg(feature = "debug")]
    fn log_write(&mut self, address: u16, value: u8) {
        let chip = match address {
            _ if Self::ram_index(address).is_some() => return,
            _ if self.pokey_register(address).is_some() => LOG_POKEY,
            0x0000..=0x03ff if address & 0xe0 == 0 => LOG_TIA,
            0x0000..=0x03ff if address & 0xe0 == 0x20 => LOG_MARIA,
            0x0280..=0x02ff | 0x0380..=0x03ff => LOG_RIOT,
            _ => return,
        };
        let (line, x) = (self.line as u16, self.x);
        self.write_log
            .push(chip, line, Some(x), address.into(), value.into());
    }

    pub fn write_bus(&mut self, address: u16, value: u8) {
        self.advance(if Self::slow(address) { 6 } else { 4 });
        self.data_bus = value;
        #[cfg(feature = "debug")]
        self.log_write(address, value);
        if let Some(i) = Self::ram_index(address) {
            self.ram[i] = value;
            return;
        }
        if let Some(register) = self.pokey_register(address) {
            self.pokey.write(register, value);
            return;
        }
        match address {
            0x0000..=0x03ff if address & 0xe0 == 0 => {
                if self.control & 1 == 0 {
                    self.control = value & 15;
                    return;
                }
                let register = usize::from(address & 0x1f);
                match register {
                    0x15 | 0x16 => self.audio[register - 0x15].control = value & 15,
                    0x17 | 0x18 => self.audio[register - 0x17].frequency = value & 31,
                    0x19 | 0x1a => self.audio[register - 0x19].volume = value & 15,
                    _ => {}
                }
            }
            0x0000..=0x03ff if address & 0xe0 == 0x20 => {
                if address & 0x1f == 0x04 {
                    self.waiting = true;
                } else {
                    self.maria.write(address as u8, value);
                }
            }
            0x0280..=0x02ff | 0x0380..=0x03ff => self.riot.write(address, value),
            0x0480..=0x04ff | 0x0580..=0x05ff => self.riot.set_ram(address, value),
            0x4000..=0xffff => self.cart.write(address, value),
            _ => {}
        }
    }
}

impl Bus for Core {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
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
    pokey_timing: PokeyTimingState,
    core: Core,
}

pub struct Atari7800 {
    pub cpu: mos6502::Cpu,
    pub core: Core,
    fingerprint: [u8; 20],
}

impl Atari7800 {
    /// `bios` is optional: without it the console starts in the cartridge, as the BIOS leaves it.
    pub fn new(
        rom: Vec<u8>,
        bios: Option<Vec<u8>>,
        pal: Option<bool>,
        pokey: Option<Option<u16>>,
    ) -> Result<Self, String> {
        let mut hash = Sha1::new();
        hash.update(&rom);
        hash.update(bios.as_deref().unwrap_or_default());
        let fingerprint = hash.finalize().into();
        let bios = bios.unwrap_or_default();
        if !bios.is_empty() && bios.len() != 0x1000 && bios.len() != 0x4000 {
            return Err(format!(
                "a 7800 BIOS has 4096 or 16384 bytes, not {}",
                bios.len()
            ));
        }
        let cart = Cartridge::new(rom, pokey)?;
        let pal = pal.unwrap_or(cart.pal);
        let mut machine = Self {
            cpu: mos6502::Cpu::new(),
            fingerprint,
            core: Core {
                #[cfg(feature = "debug")]
                write_log: Default::default(),
                maria: Maria::default(),
                riot: Riot::default(),
                pokey: Pokey::new(),
                cart,
                audio: [Channel::default(); 2],
                ram: vec![0; RAM],
                control: if bios.is_empty() { 0x07 } else { 0 },
                bios,
                pal,
                buttons: [[false; 2]; 2],
                drawing: vec![0; WIDTH * 293],
                frame: vec![0; WIDTH * 293],
                line: 0,
                x: 0,
                dma_done: false,
                drawn: false,
                waiting: false,
                nmi: false,
                data_bus: 0,
                frames: 0,
                cycles: 0,
                cpu_phase: 0,
                sample_phase: 0,
                samples: Vec::new(),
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
        let mut b = !0xc0;
        for (bit, down) in [
            (0, controls.reset),
            (1, controls.select),
            (3, controls.pause),
        ] {
            if down {
                b &= !(1 << bit);
            }
        }
        b |= (u8::from(controls.expert[0]) << 6) | (u8::from(controls.expert[1]) << 7);
        self.core.riot.port_b_in = b;
        self.core.buttons = controls.fire;
    }

    pub fn frames(&self) -> u64 {
        self.core.frames
    }

    /// The picture's height and colour codes, 320 a line.
    pub fn picture(&self) -> (usize, &[u8]) {
        let height = self.core.height();
        (height, &self.core.frame[..height * WIDTH])
    }
}

impl Machine for Atari7800 {
    fn clock_hz(&self) -> u64 {
        self.core.hz()
    }
    fn frame_hz(&self) -> u64 {
        if self.core.pal { 50 } else { 60 }
    }
    fn frame_rate(&self) -> FrameRate {
        FrameRate {
            num: self.core.hz() as u32,
            den: LINE_CYCLES * self.core.lines(),
        }
    }
    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> RunStats {
        Clock::new(self.frame_hz()).run(self, running)
    }
    fn step(&mut self) -> u32 {
        let start = self.core.cycles;
        if std::mem::take(&mut self.core.nmi) {
            self.cpu.request_nmi();
        }
        if self.core.cart.pokey.is_some() && self.core.pokey.irq() {
            self.cpu.request_irq();
        }
        if self.cpu.halted {
            self.core.advance(4);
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
        // MARIA numbers its hues as an NTSC console does, on a PAL one too
        let palette = atari_2600::palette(false);
        let (height, pixels) = self.picture();
        // the chip has sixteen levels of brightness where the 2600's table has eight: odd ones lie between
        let rgb = pixels
            .iter()
            .flat_map(|&code| {
                let low = palette[usize::from(code >> 1)];
                if code & 1 == 0 || code & 15 == 15 {
                    low
                } else {
                    let high = palette[usize::from(code >> 1) + 1];
                    std::array::from_fn(|i| ((u16::from(low[i]) + u16::from(high[i])) / 2) as u8)
                }
            })
            .collect();
        Some((WIDTH as u32, height as u32, rgb))
    }
    fn read_memory(&self, address: Addr) -> u8 {
        self.core.peek(address as u16)
    }
    fn load(&mut self, address: Addr, bytes: &[u8]) -> usize {
        let mut written = 0;
        for (i, &value) in bytes.iter().enumerate() {
            if let Some(at) = Core::ram_index((address as u16).wrapping_add(i as u16)) {
                self.core.ram[at] = value;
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
        std::mem::take(&mut self.core.samples)
    }
    fn reset(&mut self) {
        // a power cycle: the console has no other way to reset its CPU
        let rom = self.core.cart.take_rom();
        let bios = std::mem::take(&mut self.core.bios);
        let cart = &self.core.cart;
        let (supergame, pal, pokey) = (cart.supergame, self.core.pal, cart.pokey);
        let ram = !cart.ram.is_empty();
        let mut fresh = self.core.clone();
        fresh.maria = Maria::default();
        fresh.riot = Riot::default();
        fresh.pokey = Pokey::new();
        fresh.audio = [Channel::default(); 2];
        fresh.ram = vec![0; RAM];
        fresh.control = if bios.is_empty() { 0x07 } else { 0 };
        fresh.bios = bios;
        fresh.cart.set_rom(rom);
        fresh.cart.bank = 0;
        fresh.cart.ram = vec![0; if ram { 0x4000 } else { 0 }];
        (fresh.line, fresh.x) = (0, 0);
        (fresh.dma_done, fresh.drawn, fresh.waiting, fresh.nmi) = (false, false, false, false);
        (
            fresh.data_bus,
            fresh.cycles,
            fresh.cpu_phase,
            fresh.sample_phase,
        ) = (0, 0, 0, 0);
        debug_assert_eq!(
            (fresh.cart.supergame, fresh.pal, fresh.cart.pokey),
            (supergame, pal, pokey)
        );
        self.core = fresh;
        self.cpu = mos6502::Cpu::new();
        self.cpu.reset(&mut self.core);
    }
    fn save_state(&self) -> Vec<u8> {
        bincode::serde::encode_to_vec(
            State {
                magic: *b"A781",
                rom: self.fingerprint,
                cpu: self.cpu,
                irq_poll: self.cpu.irq_poll_mask(),
                pokey_timing: self.core.pokey.save_timing(),
                core: self.core.clone(),
            },
            bincode::config::standard(),
        )
        .expect("7800 state encoding")
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.get(..4) != Some(b"A781") {
            return Err("not an Atari 7800 state".to_string());
        }
        let (mut state, used): (State, usize) = bincode::serde::decode_from_slice(
            bytes,
            bincode::config::standard().with_limit::<4_194_304>(),
        )
        .map_err(|e| format!("invalid Atari 7800 state: {e}"))?;
        let core = &state.core;
        let mine = &self.core;
        if used != bytes.len()
            || state.rom != self.fingerprint
            || core.pal != mine.pal
            || core.drawing.len() != mine.drawing.len()
            || core.frame.len() != mine.frame.len()
            || core.ram.len() != RAM
            || core.x >= LINE_CYCLES
            || core.line >= mine.lines()
            || core.cpu_phase >= 4
            || core.sample_phase >= mine.hz()
            || !mine.cart.matches(&core.cart)
            || !core.maria.valid()
        {
            return Err(
                "this Atari 7800 state belongs to another cartridge or setting".to_string(),
            );
        }
        state.core.pokey.restore_timing(state.pokey_timing)?;
        state.core.cart.set_rom(self.core.cart.take_rom());
        state.core.bios = std::mem::take(&mut self.core.bios);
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

    /// A 16 KiB cartridge that loops on WSYNC with a white background.
    fn program() -> Vec<u8> {
        let code = [
            0xa9, 0x0f, 0x85, 0x20, // white background
            0x85, 0x24, // WSYNC
            0x4c, 0x04, 0xc0,
        ];
        let mut rom = vec![0; 0x4000];
        rom[..code.len()].copy_from_slice(&code);
        rom[0x3ffd] = 0xc0;
        rom
    }

    #[test]
    fn a_frame_is_263_lines_and_states_resume_exactly() {
        let mut machine = Atari7800::new(program(), None, None, None).unwrap();
        while machine.frames() < 3 {
            machine.step();
        }
        let start = machine.core.cycles;
        while machine.frames() < 4 {
            machine.step();
        }
        let frame = machine.core.cycles - start;
        assert!(frame.abs_diff(263 * 454) < 8, "{frame}");
        let (height, pixels) = machine.picture();
        assert_eq!(height, 242);
        assert!(pixels[320 * 100..320 * 101].iter().all(|&p| p == 0x0f));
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
        assert_eq!(machine.pc(), 0xc000);
    }

    #[test]
    fn the_two_buttons_are_read_apart_only_when_the_game_asks() {
        let mut machine = Atari7800::new(program(), None, None, None).unwrap();
        machine.set_controls(Controls {
            fire: [[true, false], [false; 2]],
            ..Controls::default()
        });
        let core = &mut machine.core;
        assert_eq!((core.peek(0x09), core.peek(0x0c)), (0, 0));
        core.write_bus(0x283, 0x14);
        core.write_bus(0x282, 0);
        assert_eq!(
            (core.peek(0x09), core.peek(0x08), core.peek(0x0c)),
            (0x80, 0, 0x80)
        );
    }
}
