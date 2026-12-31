//! The Game Boy and the Game Boy Color: an SM83 at 4.19 MHz (twice that when a Color game asks), the picture and sound in one chip
//! with it, and a cartridge that brings its own bank chip. Facts are rows of `machines/nintendo/docs/gameboy-facts.md`.
//!
//! Time goes by machine cycles of four clocks: every access of the processor moves the rest of the machine on by one first.
#![forbid(unsafe_code)]

mod apu;
pub mod cart;
mod ppu;
mod state;

use apu::Apu;
use cart::Cart;
use machine_shell::Resampler;
pub use ppu::{HEIGHT, LAYERS, WIDTH};
use ppu::{Ppu, SHADES};
use serde::{Deserialize, Serialize};
use sm83::{Bus, Cpu, Mode};

pub const CLOCK_HZ: u32 = 4_194_304;
/// Clocks of a frame: 154 lines of 456.
pub const FRAME_CLOCKS: u32 = 70_224;
pub const SAMPLE_RATE: u32 = 48_000;
const GAIN: f32 = 0.6;

const VBLANK: u8 = 0x01;

const TIMER: u8 = 0x04;
const SERIAL: u8 = 0x08;
const JOYPAD: u8 = 0x10;

/// The controls, in the order of the two halves of the joypad register (fact GJ1).
pub const CONTROLS: [&str; 8] = ["Right", "Left", "Up", "Down", "A", "B", "Select", "Start"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    GameBoy,
    Color,
}

/// The small registers, the memory and the timers: everything of the machine that is no chip of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Io {
    ram: Vec<u8>,
    high: Vec<u8>,
    ie: u8,
    requested: u8,
    /// The 16-bit counter whose upper byte is DIV.
    div: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    /// TIMA ran over in the last cycle and is loaded in this one; and it was loaded in this one.
    overflow: bool,
    reloaded: bool,
    joypad: u8,
    serial: u8,
    serial_control: u8,
    /// Clocks until a transfer is done; no cable is plugged in, so ones come in.
    serial_left: u16,
    /// The sprite table's DMA: its page, and the byte that is next (two cycles pass before the first).
    dma_page: u8,
    dma_next: u8,
    dma_wait: u8,
    /// The Color's registers.
    ram_bank: u8,
    double: bool,
    speed_armed: bool,
    hdma: [u8; 4],
    /// Blocks of 16 bytes left for the horizontal blanks to come.
    hdma_left: u8,
    hdma_on: bool,
    infrared: u8,
    spare: [u8; 4],
    /// The start-up ROM covers the cartridge.
    boot: bool,
}

const DMA_IDLE: u8 = 160;

#[derive(Clone)]
pub struct System {
    pub ppu: Ppu,
    pub apu: Apu,
    pub cart: Cart,
    io: Io,
    pub sound: [Resampler; 2],
    boot_rom: Option<Vec<u8>>,
    pub model: Model,
    /// The controls held: a bit for each. The host's business, so not in a save state.
    held: u8,
    clocks: u32,
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
}

impl System {
    /// Clocks of the picture and sound in one machine cycle.
    fn cycle_clocks(&self) -> u32 {
        if self.io.double { 2 } else { 4 }
    }

    fn cycle(&mut self) {
        self.timers();
        self.sprite_dma();
        let clocks = self.cycle_clocks();
        self.clocks += clocks;
        self.ppu.run(clocks);
        self.io.requested |= std::mem::take(&mut self.ppu.irq);
        for (sound, level) in self.sound.iter_mut().zip(self.apu.output()) {
            sound.push(level * GAIN, clocks);
        }
        self.apu.tick(clocks);
        self.cart.tick(clocks);
        let io = &mut self.io;
        if io.serial_left != 0 {
            io.serial_left = io.serial_left.saturating_sub(4);
            if io.serial_left == 0 {
                io.serial = 0xFF;
                io.serial_control &= 0x7F;
                io.requested |= SERIAL;
            }
        }
    }

    fn timers(&mut self) {
        let io = &mut self.io;
        io.reloaded = std::mem::take(&mut io.overflow);
        if io.reloaded {
            io.tima = io.tma;
            io.requested |= TIMER;
        }
        let next = io.div.wrapping_add(4);
        self.set_div(next);
    }

    /// The timer and the sound's sequencer count the falls of bits of the divider, so a write to it counts too.
    fn set_div(&mut self, next: u16) {
        let fell = self.io.div & !next;
        self.io.div = next;
        if self.io.tac & 4 != 0 && fell & timer_bit(self.io.tac) != 0 {
            self.count();
        }
        if fell & if self.io.double { 0x2000 } else { 0x1000 } != 0 {
            self.apu.sequence();
        }
    }

    fn count(&mut self) {
        let (next, over) = self.io.tima.overflowing_add(1);
        self.io.tima = next;
        self.io.overflow |= over;
    }

    fn sprite_dma(&mut self) {
        if self.io.dma_wait > 0 {
            self.io.dma_wait -= 1;
            if self.io.dma_wait > 0 {
                return;
            }
            self.io.dma_next = 0;
        }
        if self.io.dma_next < DMA_IDLE {
            // pages above $DF read the work RAM again
            let page = if self.io.dma_page >= 0xE0 {
                self.io.dma_page - 0x20
            } else {
                self.io.dma_page
            };
            let value = self.memory(u16::from_be_bytes([page, self.io.dma_next]));
            self.ppu.oam[usize::from(self.io.dma_next)] = value;
            self.io.dma_next += 1;
        }
    }

    fn ram_index(&self, address: u16) -> usize {
        let at = usize::from(address & 0x0FFF);
        if address & 0x1000 == 0 {
            at
        } else {
            usize::from(self.io.ram_bank.max(1)) * 0x1000 + at
        }
    }

    /// The memory below the sprite table, as the chips see it: without the limits the picture sets the processor.
    fn memory(&self, address: u16) -> u8 {
        match address {
            0..0x8000 => match &self.boot_rom {
                Some(boot)
                    if self.io.boot
                        && (address < 0x100 || (0x200..0x900).contains(&address))
                        && usize::from(address) < boot.len() =>
                {
                    boot[usize::from(address)]
                }
                _ => self.cart.read_rom(address),
            },
            0x8000..0xA000 => self.ppu.vram[self.ppu.vram_index(address)],
            0xA000..0xC000 => self.cart.read_ram(address),
            0xC000..0xFE00 => self.io.ram[self.ram_index(address)],
            _ => 0xFF,
        }
    }

    /// A read that changes nothing and that no chip can refuse: for a debugger.
    pub fn peek(&self, address: u16) -> u8 {
        match address {
            0xFE00..0xFEA0 => self.ppu.oam[usize::from(address - 0xFE00)],
            0xFF00.. => self.read_high(address as u8),
            _ => self.memory(address),
        }
    }

    fn load(&self, address: u16) -> u8 {
        match address {
            0x8000..0xA000 if !self.ppu.vram_open() => 0xFF,
            0xFE00..0xFEA0 if !self.ppu.oam_open() || self.io.dma_next < DMA_IDLE => 0xFF,
            _ => self.peek(address),
        }
    }

    fn read_high(&self, register: u8) -> u8 {
        let (io, ppu) = (&self.io, &self.ppu);
        let color = self.model == Model::Color;
        match register {
            0x00 => 0xC0 | io.joypad | self.keys_low(),
            0x01 => io.serial,
            0x02 => io.serial_control | if color { 0x7C } else { 0x7E },
            0x04 => (io.div >> 8) as u8,
            0x05 => io.tima,
            0x06 => io.tma,
            0x07 => io.tac | 0xF8,
            0x0F => io.requested | 0xE0,
            0x10..=0x3F => self.apu.read(register),
            0x40 => ppu.lcdc,
            0x41 => ppu.stat(),
            0x42 => ppu.scy,
            0x43 => ppu.scx,
            0x44 => ppu.ly,
            0x45 => ppu.lyc,
            0x46 => io.dma_page,
            0x47 => ppu.bgp,
            0x48 | 0x49 => ppu.obp[usize::from(register & 1)],
            0x4A => ppu.wy,
            0x4B => ppu.wx,
            0x80..=0xFE => io.high[usize::from(register - 0x80)],
            0xFF => io.ie,
            _ if !color => 0xFF,
            0x4D => u8::from(io.double) << 7 | 0x7E | u8::from(io.speed_armed),
            0x4F => ppu.vbk | 0xFE,
            0x55 => u8::from(!io.hdma_on) << 7 | io.hdma_left.wrapping_sub(1) & 0x7F,
            0x56 => io.infrared | 0x3E,
            0x68 => ppu.bg_index | 0x40,
            0x69 if ppu.vram_open() => ppu.bg_palette[usize::from(ppu.bg_index & 63)],
            0x6A => ppu.obj_index | 0x40,
            0x6B if ppu.vram_open() => ppu.obj_palette[usize::from(ppu.obj_index & 63)],
            0x6C => 0xFE | u8::from(ppu.order_by_x),
            0x70 => io.ram_bank | 0xF8,
            0x72..=0x74 => io.spare[usize::from(register - 0x72)],
            0x75 => io.spare[3] | 0x8F,
            _ => 0xFF,
        }
    }

    /// The joypad's four lines: low where a held control is in a selected half.
    fn keys_low(&self) -> u8 {
        let mut low = 0;
        if self.io.joypad & 0x10 == 0 {
            low |= self.held & 15;
        }
        if self.io.joypad & 0x20 == 0 {
            low |= self.held >> 4;
        }
        !low & 15
    }

    fn store(&mut self, address: u16, value: u8) {
        match address {
            0..0x8000 => {
                #[cfg(feature = "debug")]
                self.log(2, address, value);
                self.cart.write_rom(address, value);
            }
            0x8000..0xA000 => {
                if self.ppu.vram_open() {
                    let at = self.ppu.vram_index(address);
                    self.ppu.vram[at] = value;
                }
            }
            0xA000..0xC000 => self.cart.write_ram(address, value),
            0xC000..0xFE00 => {
                let at = self.ram_index(address);
                self.io.ram[at] = value;
            }
            0xFE00..0xFEA0 => {
                if self.ppu.oam_open() && self.io.dma_next >= DMA_IDLE {
                    self.ppu.oam[usize::from(address - 0xFE00)] = value;
                }
            }
            0xFEA0..0xFF00 => {}
            _ => self.write_high(address as u8, value),
        }
    }

    fn write_high(&mut self, register: u8, value: u8) {
        #[cfg(feature = "debug")]
        match register {
            0x10..=0x3F => self.log(1, 0xFF00 | u16::from(register), value),
            0x40..=0x4B | 0x4F | 0x51..=0x55 | 0x68..=0x6C => {
                self.log(0, 0xFF00 | u16::from(register), value)
            }
            _ => {}
        }
        let was_low = self.keys_low();
        let color = self.model == Model::Color;
        let (io, ppu) = (&mut self.io, &mut self.ppu);
        match register {
            0x00 => {
                io.joypad = value & 0x30;
                self.joypad_edge(was_low);
            }
            0x01 => io.serial = value,
            0x02 => {
                io.serial_control = value & if color { 0x83 } else { 0x81 };
                // eight bits at 8192 Hz, or at 262144 for the Color; without the clock of its own it waits for ever
                io.serial_left = match value & 0x83 {
                    0x81 => 4096,
                    0x83 if color => 128,
                    0x83 => 4096,
                    _ => 0,
                };
            }
            0x04 => self.set_div(0),
            0x05 => {
                // a write in the cycle of the load is lost, one in the cycle before it stops the load
                if !io.reloaded {
                    io.tima = value;
                    io.overflow = false;
                }
            }
            0x06 => {
                io.tma = value;
                if io.reloaded {
                    io.tima = value;
                }
            }
            0x07 => {
                let line = |tac: u8| tac & 4 != 0 && io.div & timer_bit(tac) != 0;
                let fell = line(io.tac) && !line(value);
                io.tac = value & 7;
                if fell {
                    self.count();
                }
            }
            0x0F => io.requested = value & 0x1F,
            0x10..=0x3F => self.apu.write(register, value),
            0x40 => ppu.write_lcdc(value),
            0x41 => {
                // the older machine sees every source on for a moment
                if !color {
                    ppu.write_stat(0x78);
                }
                ppu.write_stat(value);
            }
            0x42 => ppu.scy = value,
            0x43 => ppu.scx = value,
            0x45 => {
                ppu.lyc = value;
                ppu.update_stat();
            }
            0x46 => (io.dma_page, io.dma_wait) = (value, 2),
            0x47 => ppu.bgp = value,
            0x48 | 0x49 => ppu.obp[usize::from(register & 1)] = value,
            0x4A => ppu.wy = value,
            0x4B => ppu.wx = value,
            0x50 => io.boot &= value & 1 == 0,
            0x80..=0xFE => io.high[usize::from(register - 0x80)] = value,
            0xFF => io.ie = value,
            _ if !color => {}
            0x4C if io.boot => ppu.compat = value & 4 != 0,
            0x4D => io.speed_armed = value & 1 != 0,
            0x4F => ppu.vbk = value & 1,
            0x51..=0x54 => io.hdma[usize::from(register - 0x51)] = value,
            0x55 => self.start_hdma(value),
            0x56 => io.infrared = value & 0xC1,
            0x68 => ppu.bg_index = value & 0xBF,
            0x6A => ppu.obj_index = value & 0xBF,
            0x69 | 0x6B => {
                let open = ppu.vram_open();
                let (index, palette) = if register == 0x69 {
                    (&mut ppu.bg_index, &mut ppu.bg_palette)
                } else {
                    (&mut ppu.obj_index, &mut ppu.obj_palette)
                };
                if open {
                    palette[usize::from(*index & 63)] = value;
                }
                if *index & 0x80 != 0 {
                    *index = 0x80 | (*index + 1) & 63;
                }
            }
            0x6C if io.boot => ppu.order_by_x = value & 1 != 0,
            0x70 => io.ram_bank = value & 7,
            0x72..=0x74 => io.spare[usize::from(register - 0x72)] = value,
            0x75 => io.spare[3] = value & 0x70,
            _ => {}
        }
    }

    fn start_hdma(&mut self, value: u8) {
        let blocks = (value & 0x7F) + 1;
        if value & 0x80 != 0 {
            (self.io.hdma_left, self.io.hdma_on) = (blocks, true);
            // with the screen off there is no blank to wait for: the first block goes at once
            if !self.ppu.on() {
                self.hdma_block();
            }
        } else if self.io.hdma_on {
            self.io.hdma_on = false;
        } else {
            self.io.hdma_left = blocks;
            while self.io.hdma_left != 0 {
                self.hdma_block();
            }
        }
    }

    /// Sixteen bytes, in the time of eight cycles of the slower speed. The processor waits.
    fn hdma_block(&mut self) {
        let [sh, sl, dh, dl] = self.io.hdma;
        let from = u16::from_be_bytes([sh, sl & 0xF0]);
        let to = u16::from_be_bytes([dh & 0x1F, dl & 0xF0]);
        for i in 0..16 {
            let source = from.wrapping_add(i);
            let value = if (0x8000..0xA000).contains(&source) {
                0xFF
            } else {
                self.memory(source)
            };
            let at = self.ppu.vram_index(to.wrapping_add(i));
            self.ppu.vram[at] = value;
        }
        let [sh, sl] = from.wrapping_add(16).to_be_bytes();
        let [dh, dl] = to.wrapping_add(16).to_be_bytes();
        self.io.hdma = [sh, sl, dh, dl];
        self.io.hdma_left -= 1;
        self.io.hdma_on &= self.io.hdma_left != 0;
        for _ in 0..if self.io.double { 16 } else { 8 } {
            self.cycle();
        }
    }

    fn joypad_edge(&mut self, was: u8) {
        if was & !self.keys_low() != 0 {
            self.io.requested |= JOYPAD;
        }
    }

    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        let io = &self.io;
        vec![
            ("ie", io.ie.into()),
            ("if", io.requested.into()),
            ("div", io.div.into()),
            ("tima", io.tima.into()),
            ("tma", io.tma.into()),
            ("tac", io.tac.into()),
            ("double_speed", io.double.into()),
            ("wram_bank", io.ram_bank.into()),
            ("hdma_blocks", io.hdma_left.into()),
            ("boot_rom", io.boot.into()),
        ]
    }

    pub fn ram(&self) -> &[u8] {
        &self.io.ram
    }

    /// Writes RAM for a debugger; false where there is none.
    pub fn poke(&mut self, address: u16, value: u8) -> bool {
        match address {
            0x8000..0xA000 => {
                let at = self.ppu.vram_index(address);
                self.ppu.vram[at] = value;
            }
            0xC000..0xFE00 => {
                let at = self.ram_index(address);
                self.io.ram[at] = value;
            }
            0xFE00..0xFEA0 => self.ppu.oam[usize::from(address - 0xFE00)] = value,
            0xFF80..=0xFFFE => self.io.high[usize::from(address - 0xFF80)] = value,
            _ => return false,
        }
        true
    }

    #[cfg(feature = "debug")]
    fn log(&mut self, chip: u8, address: u16, value: u8) {
        self.write_log.push(
            chip,
            u16::from(self.ppu.ly),
            None,
            address.into(),
            value.into(),
        );
    }
}

/// The divider's bit the timer counts the falls of.
fn timer_bit(tac: u8) -> u16 {
    [0x200, 0x08, 0x20, 0x80][usize::from(tac & 3)]
}

#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 3] = ["ppu", "apu", "mapper"];

impl Bus for System {
    fn read(&mut self, address: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(address.into(), 1, 0xFFFF);
        self.cycle();
        self.load(address)
    }

    fn write(&mut self, address: u16, value: u8) {
        self.cycle();
        self.store(address, value);
    }

    fn idle(&mut self) {
        self.cycle();
    }

    fn pending(&self) -> u8 {
        self.io.ie & self.io.requested & 0x1F
    }

    fn acknowledge(&mut self, bit: u8) {
        self.io.requested &= !(1 << bit);
    }

    fn stop(&mut self) -> bool {
        self.set_div(0);
        if !std::mem::take(&mut self.io.speed_armed) {
            return false;
        }
        self.io.double = !self.io.double;
        // the clock takes its time to settle
        for _ in 0..2050 {
            self.cycle();
        }
        true
    }
}

#[derive(Clone)]
pub struct GameBoy {
    pub cpu: Cpu,
    pub sys: System,
}

impl GameBoy {
    /// Without `boot_rom` the machine starts as the ROM of its model leaves it.
    pub fn new(model: Model, rom: Vec<u8>, boot_rom: Option<Vec<u8>>) -> Result<Self, String> {
        let color = model == Model::Color;
        let size = if color { 0x900 } else { 0x100 };
        if let Some(b) = &boot_rom
            && b.len() != size
        {
            return Err(format!(
                "this machine's start-up ROM is {size} bytes, this file has {}",
                b.len()
            ));
        }
        let cart = Cart::new(rom)?;
        let sound = || Resampler::new(CLOCK_HZ.into(), SAMPLE_RATE);
        let mut machine = Self {
            cpu: Cpu::new(),
            sys: System {
                ppu: Ppu::new(color),
                apu: Apu::new(color),
                cart,
                io: Io {
                    ram: vec![0; if color { 0x8000 } else { 0x2000 }],
                    high: vec![0; 0x7F],
                    ie: 0,
                    requested: 0,
                    div: 0,
                    tima: 0,
                    tma: 0,
                    tac: 0,
                    overflow: false,
                    reloaded: false,
                    joypad: 0,
                    serial: 0,
                    serial_control: 0,
                    serial_left: 0,
                    dma_page: 0xFF,
                    dma_next: DMA_IDLE,
                    dma_wait: 0,
                    ram_bank: 0,
                    double: false,
                    speed_armed: false,
                    hdma: [0; 4],
                    hdma_left: 0,
                    hdma_on: false,
                    infrared: 0,
                    spare: [0; 4],
                    boot: boot_rom.is_some(),
                },
                sound: [sound(), sound()],
                boot_rom,
                model,
                held: 0,
                clocks: 0,
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
            },
        };
        if !machine.sys.io.boot {
            machine.after_boot();
        }
        Ok(machine)
    }

    /// What the start-up ROM leaves behind (fact GB1).
    fn after_boot(&mut self) {
        let sys = &mut self.sys;
        let color = sys.model == Model::Color;
        self.cpu = Cpu::new();
        (self.cpu.sp, self.cpu.pc) = (0xFFFE, 0x0100);
        let pairs = match (color, sys.cart.for_color()) {
            (false, _) => [0x01B0, 0x0013, 0x00D8, 0x014D],
            (true, true) => [0x1180, 0x0000, 0xFF56, 0x000D],
            (true, false) => [0x1180, 0x0000, 0x0008, 0x007C],
        };
        for (name, v) in ["AF", "BC", "DE", "HL"].into_iter().zip(pairs) {
            let _ = self.cpu.set_register(name, v);
        }
        sys.io.div = if color { 0x1EA0 } else { 0xABCC };
        sys.io.requested = VBLANK;
        for (r, v) in [
            (0x26, 0x80),
            (0x11, 0x80),
            (0x12, 0xF3),
            (0x14, 0x83),
            (0x24, 0x77),
            (0x25, 0xF3),
        ] {
            sys.apu.write(r, v);
        }
        // the logo of the cartridge's header, each of its dots drawn twice as wide and high
        for i in 0..48u16 {
            let byte = sys.cart.read_rom(0x104 + i);
            for (half, nibble) in [byte >> 4, byte & 15].into_iter().enumerate() {
                let wide = (0..4).fold(0u8, |v, b| v | ((nibble >> b & 1) * 3) << (2 * b));
                let at = 16 + usize::from(i) * 8 + half * 4;
                sys.ppu.vram[at] = wide;
                sys.ppu.vram[at + 2] = wide;
            }
        }
        if !color {
            for i in 0..12 {
                sys.ppu.vram[0x1904 + i] = 1 + i as u8;
                sys.ppu.vram[0x1924 + i] = 13 + i as u8;
            }
        }
        if color && !sys.cart.for_color() {
            sys.ppu.compat = true;
            sys.ppu.order_by_x = true;
            for (i, shade) in SHADES.iter().chain(&SHADES).enumerate() {
                let bytes = shade.to_le_bytes();
                sys.ppu.bg_palette[i * 2..i * 2 + 2].copy_from_slice(&bytes);
                sys.ppu.obj_palette[i * 2..i * 2 + 2].copy_from_slice(&bytes);
            }
        }
        sys.ppu.bgp = 0xFC;
        sys.ppu.obp = [0xFF; 2];
        sys.ppu.write_lcdc(0x91);
    }

    /// Off and on again: the consoles have no reset button. The cartridge's RAM keeps what it has.
    pub fn reset(&mut self) {
        let sys = &self.sys;
        let saved = sys.cart.state.ram.clone();
        if let Ok(mut new) = Self::new(sys.model, sys.cart.rom().to_vec(), sys.boot_rom.clone()) {
            new.sys.cart.state.ram = saved;
            new.sys.held = sys.held;
            *self = new;
        }
    }

    /// One instruction: its clocks (of 4.19 MHz), and whether a frame ended in it.
    pub fn step(&mut self) -> (u32, bool) {
        self.sys.clocks = 0;
        self.cpu.step(&mut self.sys);
        if std::mem::take(&mut self.sys.ppu.hblank)
            && self.sys.io.hdma_on
            && self.cpu.mode == Mode::Run
        {
            self.sys.hdma_block();
        }
        (
            self.sys.clocks,
            std::mem::take(&mut self.sys.ppu.frame_done),
        )
    }

    pub fn run_frame(&mut self) {
        while !self.step().1 {}
    }

    /// Presses or releases `Joy1A`, `Joy1Start`...; false for a name that is none of the controls.
    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        let Some(bit) = name
            .strip_prefix("Joy1")
            .and_then(|c| CONTROLS.iter().position(|k| *k == c))
        else {
            return false;
        };
        let was = self.sys.keys_low();
        self.sys.held = self.sys.held & !(1 << bit) | u8::from(pressed) << bit;
        self.sys.joypad_edge(was);
        if pressed && self.cpu.mode == Mode::Stop && self.sys.keys_low() != 15 {
            self.cpu.mode = Mode::Run;
        }
        true
    }
}

#[cfg(test)]
mod tests;
