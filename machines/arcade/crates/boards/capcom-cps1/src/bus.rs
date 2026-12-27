//! The 68000's side of the board: ROM, work RAM, the video RAM, the CPS-A and CPS-B registers, the controls and the
//! sound latches (facts C3-C9).

use std::sync::Arc;

use m68k::{BusFault, FunctionCode, IackResponse, Size};
use serde::{Deserialize, Serialize};

use crate::config::Config;

pub(crate) const RAM: usize = 0x1_0000;
/// The video RAM's address space; the chips decode the first $30000 bytes.
pub(crate) const GFX_RAM: usize = 0x4_0000;
const GFX_RAM_FITTED: usize = 0x3_0000;
pub(crate) const COLOURS: usize = 0xC00;
/// Words of object RAM.
pub(crate) const OBJECTS: usize = 0x400;

/// CPS-A registers, as word indices (C11).
pub(crate) mod cps_a {
    pub const OBJ: usize = 0;
    pub const SCROLL1: usize = 1;
    pub const SCROLL2: usize = 2;
    pub const SCROLL3: usize = 3;
    pub const OTHER: usize = 4;
    pub const PALETTE: usize = 5;
    /// The scroll registers: X then Y for each of the three layers.
    pub const SCROLL: usize = 6;
    pub const ROW_SCROLL: usize = 16;
    pub const VIDEO_CONTROL: usize = 17;
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    pub(crate) ram: Vec<u8>,
    pub(crate) gfx_ram: Vec<u8>,
    pub(crate) cps_a: [u16; 32],
    pub(crate) cps_b: [u16; 32],
    /// The colours as the CPS-B chip holds them, `0x00RRGGBB`.
    pub(crate) palette: Vec<u32>,
    /// The sprite list the next picture shows, copied at the vertical blank.
    pub(crate) objects: Vec<u16>,
    pub(crate) latches: [u8; 2],
    /// The coin slots the game has shut, in the bits of the system inputs: a coin put in one is not seen.
    coin_lockout: u8,
    /// The kick buttons held: player 1 in bits 0-2, player 2 in bits 4-6.
    #[serde(skip)]
    pub(crate) pressed_kicks: u8,
    /// The vertical blank interrupt is asked for.
    pub(crate) irq: bool,
    /// The 68000 clock, followed through the instruction running, and where its latest bus cycle began.
    pub(crate) now: u64,
    pub(crate) last_access: u64,
    /// Where the bus cycle before that one ended, or the instruction before it where that is later.
    pub(crate) earlier_end: u64,
    #[serde(skip)]
    pub(crate) pressed_system: u8,
    #[serde(skip)]
    pub(crate) pressed_players: u16,
    #[serde(skip, default = "open_dips")]
    pub(crate) dips: [u8; 3],
    /// The CPS-B register that answers with the chip's number.
    #[serde(skip)]
    id: (usize, u16),
    #[serde(skip)]
    palette_control: usize,
    /// Where the CPS-B chip answers, where it reads the kicks, and its multiplier's registers.
    #[serde(skip)]
    cps_b_at: u32,
    #[serde(skip)]
    pub(crate) kicks: Option<usize>,
    #[serde(skip)]
    multiply: Option<[usize; 4]>,
}

fn open_dips() -> [u8; 3] {
    [0xFF; 3]
}

impl Bus {
    pub(crate) fn new(rom: Arc<Vec<u8>>, config: &Config) -> Bus {
        let mut bus = Bus {
            rom,
            ram: vec![0; RAM],
            gfx_ram: vec![0; GFX_RAM],
            cps_a: [0; 32],
            cps_b: [0; 32],
            palette: vec![0; COLOURS],
            objects: vec![0; OBJECTS],
            latches: [0; 2],
            coin_lockout: 0,
            pressed_kicks: 0,
            cps_b_at: config.cps_b_at,
            kicks: config.kicks,
            multiply: config.cps_b.multiply,
            irq: false,
            now: 0,
            last_access: 0,
            earlier_end: 0,
            pressed_system: 0,
            pressed_players: 0,
            dips: open_dips(),
            id: config.cps_b.id,
            palette_control: config.cps_b.palette_control,
        };
        bus.cps_a[cps_a::OBJ] = 0x9200;
        bus.cps_a[cps_a::SCROLL1] = 0x9000;
        bus.cps_a[cps_a::SCROLL2] = 0x9040;
        bus.cps_a[cps_a::SCROLL3] = 0x9080;
        bus.cps_a[cps_a::OTHER] = 0x9100;
        bus
    }

    /// Takes what a loaded state does not carry from the bus of the running board.
    pub(crate) fn attach(&mut self, other: &Bus) {
        self.rom = other.rom.clone();
        self.id = other.id;
        self.palette_control = other.palette_control;
        self.cps_b_at = other.cps_b_at;
        self.kicks = other.kicks;
        self.multiply = other.multiply;
        self.pressed_kicks = other.pressed_kicks;
        self.pressed_system = other.pressed_system;
        self.pressed_players = other.pressed_players;
        self.dips = other.dips;
    }

    /// The next instruction starts at `clock`: a request that stands now has reached the 68000, as one that stands
    /// at the end of a bus cycle has.
    pub(crate) fn begin(&mut self, clock: u64) {
        self.now = clock;
        self.last_access = clock.saturating_sub(4);
    }

    /// One bus cycle of 4 clocks.
    fn access(&mut self) {
        self.earlier_end = self.last_access + 4;
        self.last_access = self.now;
        self.now = self.now.wrapping_add(4);
    }

    pub(crate) fn fits(&self) -> bool {
        self.ram.len() == RAM
            && self.gfx_ram.len() == GFX_RAM
            && self.palette.len() == COLOURS
            && self.objects.len() == OBJECTS
    }

    fn is_cps_b(&self, addr: u32) -> bool {
        (self.cps_b_at..self.cps_b_at + 0x40).contains(&addr)
    }

    /// A register of the CPS-B chip, by its offset in bytes.
    fn cps_b_read(&self, offset: usize) -> u16 {
        if offset == self.id.0 {
            return self.id.1;
        }
        if let Some([a, b, low, high]) = self.multiply {
            let product = u32::from(self.cps_b[a / 2]) * u32::from(self.cps_b[b / 2]);
            if offset == low {
                return product as u16;
            }
            if offset == high {
                return (product >> 16) as u16;
            }
        }
        if self.kicks == Some(offset) {
            return u16::from(!self.pressed_kicks);
        }
        0xFFFF
    }

    /// Where a video RAM pointer register points, in bytes: a multiple of `align` (C12).
    pub(crate) fn video_base(&self, register: usize, align: usize) -> usize {
        (usize::from(self.cps_a[register]) * 256) & !(align - 1) & (GFX_RAM - 1)
    }

    /// A word of video RAM, `index` words from the byte address `base`.
    pub(crate) fn video_word(&self, base: usize, index: usize) -> u16 {
        let at = (base + index * 2) & (GFX_RAM - 2);
        u16::from_be_bytes([self.gfx_ram[at], self.gfx_ram[at + 1]])
    }

    /// The word at an even address, without side effects.
    pub(crate) fn word(&self, addr: u32) -> u16 {
        let at = addr as usize & !1;
        let pair = |m: &[u8], at: usize| match m.get(at..at + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => 0,
        };
        match addr & 0xFF_FFFF {
            0x00_0000..=0x3F_FFFF => pair(&self.rom, at),
            // player 2 in the high byte, player 1 in the low one; a pressed control reads 0
            0x80_0000..=0x80_0007 => !self.pressed_players,
            0x80_0018..=0x80_001F => {
                let value = match (addr >> 1) & 3 {
                    0 => !(self.pressed_system & !self.coin_lockout),
                    n => self.dips[n as usize - 1],
                };
                u16::from(value) << 8 | 0xFF
            }
            a if self.is_cps_b(a) => self.cps_b_read(at & 0x3E),
            0x90_0000..=0x92_FFFF => pair(&self.gfx_ram, at - 0x90_0000),
            0xFF_0000..=0xFF_FFFF => pair(&self.ram, at - 0xFF_0000),
            _ => 0,
        }
    }

    pub(crate) fn poke(&mut self, addr: u32, value: u8) -> bool {
        if !matches!(addr, 0x90_0000..=0x92_FFFF | 0xFF_0000..=0xFF_FFFF) {
            return false;
        }
        let shift = if addr & 1 == 0 { 8 } else { 0 };
        self.put(addr, u16::from(value) << shift, 0x00FF << shift);
        // the last 64 KB of the video RAM's window have no memory behind them
        self.word(addr).to_be_bytes()[(addr & 1) as usize] == value
    }

    /// Writes the bytes `mask` selects of the word at an even address.
    fn put(&mut self, addr: u32, value: u16, mask: u16) {
        let at = addr as usize & !1;
        let store = |m: &mut [u8], at: usize| {
            let old = u16::from_be_bytes([m[at], m[at + 1]]);
            m[at..at + 2].copy_from_slice(&(old & !mask | value & mask).to_be_bytes());
        };
        let merge = |r: &mut u16| *r = *r & !mask | value & mask;
        match addr & 0xFF_FFFF {
            // bits 10 and 11 open the two coin slots
            0x80_0030..=0x80_0037 if mask & 0xFF00 != 0 => {
                self.coin_lockout = (!value >> 10) as u8 & 3;
            }
            0x80_0100..=0x80_013F => {
                let register = (at >> 1) & 31;
                merge(&mut self.cps_a[register]);
                if register == cps_a::PALETTE {
                    self.copy_palette();
                }
            }
            a if self.cps_b_at <= a && a < self.cps_b_at + 0x40 => {
                merge(&mut self.cps_b[(at >> 1) & 31])
            }
            0x80_0180..=0x80_0187 => {
                self.latches[0] = if mask & 0x00FF != 0 {
                    value as u8
                } else {
                    (value >> 8) as u8
                };
            }
            0x80_0188..=0x80_018F if mask & 0x00FF != 0 => self.latches[1] = value as u8,
            0x90_0000..=0x92_FFFF => store(&mut self.gfx_ram[..GFX_RAM_FITTED], at - 0x90_0000),
            0xFF_0000..=0xFF_FFFF => store(&mut self.ram, at - 0xFF_0000),
            _ => {}
        }
    }

    /// The CPS-B chip takes its colours from video RAM when the palette pointer is written (C16).
    fn copy_palette(&mut self) {
        let base = self.video_base(cps_a::PALETTE, 0x400);
        let pages = self.cps_b[self.palette_control / 2];
        let mut from = 0;
        for page in 0..6 {
            if pages & (1 << page) != 0 {
                for i in 0..0x200 {
                    self.palette[page * 0x200 + i] = colour(self.video_word(base, from));
                    from += 1;
                }
            } else if from != 0 {
                from += 0x200;
            }
        }
    }
}

/// A palette word, brightness in the top nibble then red, green and blue (C17).
fn colour(word: u16) -> u32 {
    let bright = 0x0F + (u32::from(word >> 12) << 1);
    let channel = |shift: u16| u32::from(word >> shift & 0x0F) * 0x11 * bright / 0x2D;
    channel(8) << 16 | channel(4) << 8 | channel(0)
}

impl m68k::Bus for Bus {
    fn read(&mut self, addr: u32, size: Size, _fc: FunctionCode) -> Result<u32, BusFault> {
        self.access();
        let word = self.word(addr);
        Ok(u32::from(match size {
            Size::Byte if addr & 1 == 0 => word >> 8,
            Size::Byte => word & 0xFF,
            _ => word,
        }))
    }

    fn write(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        _fc: FunctionCode,
    ) -> Result<(), BusFault> {
        self.access();
        let value = value as u16;
        match size {
            Size::Byte if addr & 1 == 0 => self.put(addr, value << 8, 0xFF00),
            Size::Byte => self.put(addr, value & 0xFF, 0x00FF),
            _ => self.put(addr, value, 0xFFFF),
        }
        Ok(())
    }

    fn sync(&mut self, internal_clocks: u32) {
        self.now += u64::from(internal_clocks);
    }

    /// The acknowledge cycle drops the request (C7).
    fn iack(&mut self, _level: u8) -> IackResponse {
        self.irq = false;
        IackResponse::Autovector
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coin_put_in_a_shut_slot_is_not_seen() {
        let mut bus = Bus::new(
            Arc::new(vec![0; 2]),
            crate::config::config("willow").unwrap(),
        );
        // both coins and a start button held
        bus.pressed_system = 0x13;
        let held = |bus: &Bus| !(bus.word(0x80_0018) >> 8) as u8;
        assert_eq!(held(&bus), 0x13);
        bus.put(0x80_0030, 0x0000, 0xFF00);
        assert_eq!(held(&bus), 0x10);
        bus.put(0x80_0030, 0x0400, 0xFF00);
        assert_eq!(held(&bus), 0x11);
        // a write of the low byte alone changes nothing
        bus.put(0x80_0030, 0x0000, 0x00FF);
        assert_eq!(held(&bus), 0x11);
    }
    #[test]
    fn the_champion_editions_chip_multiplies_and_reads_the_kicks() {
        let mut bus = Bus::new(
            Arc::new(vec![0; 2]),
            crate::config::config("sf2ce").unwrap(),
        );
        bus.put(0x80_0140, 0x1234, 0xFFFF);
        bus.put(0x80_0142, 0x0100, 0xFFFF);
        assert_eq!((bus.word(0x80_0146), bus.word(0x80_0144)), (0x0012, 0x3400));
        bus.pressed_kicks = 0x12;
        assert_eq!(bus.word(0x80_0176), 0x00ED);
        // the revisions of 910228 have the whole chip elsewhere
        let mut moved = Bus::new(
            Arc::new(vec![0; 2]),
            crate::config::config("sf2ee").unwrap(),
        );
        assert_eq!(moved.word(0x80_01D0), 0x0408);
        moved.put(0x80_01DC, 0x1234, 0xFFFF);
        assert_eq!(moved.cps_b[14], 0x1234);
        assert_eq!(moved.word(0x80_0150), 0);
    }
}
