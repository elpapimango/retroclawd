//! The registers, the video RAM and the palette.

use serde::{Deserialize, Serialize};

/// The video RAM's address space; the chips decode the first $30000 bytes.
const GFX_RAM: usize = 0x4_0000;
const GFX_RAM_FITTED: usize = 0x3_0000;
const COLOURS: usize = 0xC00;

/// CPS-A registers, as word indices (C11).
pub mod cps_a {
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
pub struct Chips {
    pub gfx_ram: Vec<u8>,
    pub cps_a: [u16; 32],
    pub cps_b: [u16; 32],
    /// The colours as the CPS-B chip holds them, `0x00RRGGBB`.
    pub palette: Vec<u32>,
}

impl Default for Chips {
    fn default() -> Self {
        let mut cps_a = [0; 32];
        cps_a[cps_a::OBJ] = 0x9200;
        cps_a[cps_a::SCROLL1] = 0x9000;
        cps_a[cps_a::SCROLL2] = 0x9040;
        cps_a[cps_a::SCROLL3] = 0x9080;
        cps_a[cps_a::OTHER] = 0x9100;
        Chips {
            gfx_ram: vec![0; GFX_RAM],
            cps_a,
            cps_b: [0; 32],
            palette: vec![0; COLOURS],
        }
    }
}

impl Chips {
    /// Whether a loaded state is one the chips can be in.
    pub fn fits(&self) -> bool {
        self.gfx_ram.len() == GFX_RAM && self.palette.len() == COLOURS
    }

    /// Where a video RAM pointer register points, in bytes: a multiple of `align` (C12).
    pub fn base(&self, register: usize, align: usize) -> usize {
        (usize::from(self.cps_a[register]) * 256) & !(align - 1) & (GFX_RAM - 1)
    }

    /// A word of video RAM, `index` words from the byte address `base`.
    pub fn word(&self, base: usize, index: usize) -> u16 {
        let at = (base + index * 2) & (GFX_RAM - 2);
        u16::from_be_bytes([self.gfx_ram[at], self.gfx_ram[at + 1]])
    }

    /// Writes the bytes `mask` selects of the video RAM word at an even byte address; past the memory fitted nothing
    /// happens.
    pub fn write_ram(&mut self, at: usize, value: u16, mask: u16) {
        if let Some(bytes) = self.gfx_ram[..GFX_RAM_FITTED].get_mut(at..at + 2) {
            let old = u16::from_be_bytes([bytes[0], bytes[1]]);
            bytes.copy_from_slice(&(old & !mask | value & mask).to_be_bytes());
        }
    }

    /// Writes a CPS-A register. The palette pointer makes the CPS-B chip take its colours from video RAM, the pages its
    /// register `palette_control` (a byte offset) names (C16).
    pub fn write_cps_a(&mut self, register: usize, value: u16, mask: u16, palette_control: usize) {
        let old = &mut self.cps_a[register];
        *old = *old & !mask | value & mask;
        if register == cps_a::PALETTE {
            self.copy_palette(self.cps_b[palette_control / 2]);
        }
    }

    fn copy_palette(&mut self, pages: u16) {
        let base = self.base(cps_a::PALETTE, 0x400);
        let mut from = 0;
        for page in 0..6 {
            if pages & (1 << page) != 0 {
                for i in 0..0x200 {
                    self.palette[page * 0x200 + i] = colour(self.word(base, from));
                    from += 1;
                }
            } else if from != 0 {
                from += 0x200;
            }
        }
    }

    /// The three layers' `enable` bits in the layer control word and the video control register (C11, C19).
    pub fn shown(&self, layer_control: u16, enable: &[u16; 3]) -> [bool; 3] {
        let video_control = self.cps_a[cps_a::VIDEO_CONTROL];
        [
            layer_control & enable[0] != 0,
            layer_control & enable[1] != 0 && video_control & 4 != 0,
            layer_control & enable[2] != 0 && video_control & 8 != 0,
        ]
    }

    /// A flipped screen is the picture turned by half a circle.
    pub fn flipped(&self) -> bool {
        self.cps_a[cps_a::VIDEO_CONTROL] & 0x8000 != 0
    }
}

/// A palette word, brightness in the top nibble then red, green and blue (C17).
fn colour(word: u16) -> u32 {
    let levels = &LEVELS[usize::from(word >> 12)];
    let channel = |shift: u16| u32::from(levels[usize::from(word >> shift & 0x0F)]);
    channel(8) << 16 | channel(4) << 8 | channel(0)
}

/// What each value of a colour channel gives at each brightness (C17).
const LEVELS: [[u8; 16]; 16] = {
    let mut table = [[0; 16]; 16];
    let mut n = 0;
    while n < 256 {
        let (bright, value) = (n / 16, n % 16);
        table[bright][value] = (value * 0x11 * (0x0F + 2 * bright) / 0x2D) as u8;
        n += 1;
    }
    table
};
