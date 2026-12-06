//! Amiga Denise (OCS): colour registers, bitplane shifters and the pixel output (facts D1-D20).
#![forbid(unsafe_code)]

pub mod sprite;

use serde::{Deserialize, Serialize};
use sprite::{SpriteSample, Sprites};

/// A colour as the machine outputs it: 8 bits per channel (a 12-bit nibble `n` shows as `n * 17`, fact D1).
#[must_use]
pub fn expand(c12: u16) -> [u8; 3] {
    let n = |s: u32| (((c12 >> s) & 0xF) * 17) as u8;
    [n(8), n(4), n(0)]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Denise {
    colors: [u16; 32],
    /// BPLCON0: bit 15 HIRES, 14-12 BPU, 11 HAM, 10 DBLPF, 9 COLOR.
    bplcon0: u16,
    /// BPLCON1: bits 3-0 scroll of the odd planes, bits 7-4 of the even planes (lores pixels).
    bplcon1: u16,
    bplcon2: u16,
    /// Words fetched for the group being assembled, by plane.
    latch: [u16; 6],
    /// The planes' words being shifted out, and how many pixels of them have been shown.
    shift: [u16; 6],
    /// Scheduled loads: (the lores pixel position the group starts at for odd planes and even planes, the words).
    pending: Vec<Pending>,
    /// The current pixel counter in hires pixels (4 per colour clock; a lores pixel is two of them).
    px: i32,
    /// For each plane the pixel position its current word started at.
    started: [i32; 6],
    active: [bool; 6],
    sprites: Sprites,
    /// False while the beam is above or below the vertical display window: the reference draws no sprite there (fact S11, observed with p29).
    sprites_enabled: bool,
    /// The hold-and-modify colour so far on this line (4-bit channels).
    ham: [u8; 3],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Pending {
    start: [i32; 6],
    words: [u16; 6],
    planes: u8,
}

impl Default for Denise {
    fn default() -> Self {
        Self::new()
    }
}

impl Denise {
    #[must_use]
    pub fn new() -> Self {
        Self {
            colors: [0; 32],
            bplcon0: 0,
            bplcon1: 0,
            bplcon2: 0,
            latch: [0; 6],
            shift: [0; 6],
            pending: Vec::new(),
            px: 0,
            started: [i32::MIN; 6],
            active: [false; 6],
            sprites: Sprites::new(),
            sprites_enabled: true,
            ham: [0; 3],
        }
    }

    pub fn write_color(&mut self, idx: usize, v: u16) {
        self.colors[idx & 31] = v & 0x0FFF;
    }

    #[must_use]
    pub fn color(&self, idx: usize) -> u16 {
        self.colors[idx & 31]
    }

    pub fn write_bplcon0(&mut self, v: u16) {
        self.bplcon0 = v;
    }

    pub fn write_bplcon1(&mut self, v: u16) {
        self.bplcon1 = v;
    }

    pub fn write_bplcon2(&mut self, v: u16) {
        self.bplcon2 = v;
    }

    /// A write to a sprite register: sprite `n`, register `k` (0 SPRxPOS, 1 SPRxCTL, 2 SPRxDATA, 3 SPRxDATB).
    pub fn write_sprite(&mut self, n: usize, k: usize, v: u16) {
        self.sprites.write(n, k, v);
    }

    pub fn write_clxcon(&mut self, v: u16) {
        self.sprites.write_clxcon(v);
    }

    /// CLXDAT (clears on reading).
    pub fn read_clxdat(&mut self) -> u16 {
        self.sprites.read_clxdat()
    }

    #[must_use]
    pub fn hires(&self) -> bool {
        self.bplcon0 & 0x8000 != 0
    }

    fn planes(&self) -> usize {
        (((self.bplcon0 >> 12) & 7) as usize).min(6)
    }

    /// The start of a line: the pixel counter returns to the left edge.
    pub fn start_line(&mut self) {
        self.px = 0;
        self.pending.clear();
        self.active = [false; 6];
        self.ham = rgb4(self.colors[0]);
    }

    /// Agnus fetched a word for `plane` (0-5).
    pub fn feed_bitplane_word(&mut self, plane: u8, word: u16) {
        self.latch[plane as usize] = word;
    }

    /// Plane 1's word arrived at colour clock `cc` of the line: the group is complete and starts shifting out a fixed distance after the
    /// write (fact D6, V1): hires pixel `4 * cc + 6` in lores (lores pixel `2 * cc + 3`), plus the playfield scroll of each plane (lores: two
    /// hires pixels a unit; hires: `HIRES_SHIFT` more, a unit being a hires pixel).
    pub fn group_complete(&mut self, cc: u16) {
        let hires = self.hires();
        let base = 4 * i32::from(cc) + if hires { HIRES_START } else { 6 };
        let unit = if hires { HIRES_SCROLL_UNIT } else { 2 };
        let mask = if hires { 7 } else { 15 };
        let s_odd = i32::from(self.bplcon1 & mask) * unit;
        let s_even = i32::from((self.bplcon1 >> 4) & mask) * unit;
        let mut start = [0i32; 6];
        for (i, s) in start.iter_mut().enumerate() {
            *s = base + if i % 2 == 0 { s_odd } else { s_even };
        }
        self.pending.push(Pending {
            start,
            words: self.latch,
            planes: self.planes() as u8,
        });
        // At most two groups are ever pending (the next arrives 16 pixels later).
        if self.pending.len() > 3 {
            self.pending.remove(0);
        }
    }

    /// Outputs the hires pixel at the current counter and advances it: the planes' bits as an index (0-31, 0-63 with six planes). In lores a
    /// plane's word lasts 32 hires pixels and each bit two of them; in hires 16 and one.
    fn next_pixel_index(&mut self, hires: bool) -> usize {
        let mut idx = 0usize;
        let span = if hires { 16 } else { 32 };
        for pl in 0..6 {
            // Take any pending group for this plane whose start has arrived.
            let mut i = 0;
            while i < self.pending.len() {
                let p = self.pending[i];
                if p.start[pl] <= self.px && pl < p.planes as usize {
                    self.shift[pl] = p.words[pl];
                    self.started[pl] = p.start[pl];
                    self.active[pl] = true;
                }
                if p.start[pl] <= self.px {
                    // consumed for this plane: mark with a sentinel by moving it far away
                    self.pending[i].start[pl] = i32::MAX;
                }
                i += 1;
            }
            if self.active[pl] {
                let k = self.px - self.started[pl];
                if (0..span).contains(&k) {
                    let bit = if hires { k } else { k / 2 };
                    idx |= (usize::from(self.shift[pl] >> (15 - bit) & 1)) << pl;
                } else if k >= span {
                    self.active[pl] = false;
                }
            }
        }
        self.pending
            .retain(|p| p.start.iter().any(|&s| s != i32::MAX));
        self.px += 1;
        idx
    }

    fn dual(&self) -> bool {
        self.bplcon0 & 0x0400 != 0
    }

    fn ham_mode(&self) -> bool {
        self.bplcon0 & 0x0800 != 0
    }

    /// The colour of a pixel by plane index: extra-half-brite, hold-and-modify (which carries the line's colour on) or the palette.
    fn color_of(&mut self, idx: usize) -> [u8; 3] {
        let planes = self.planes();
        if self.ham_mode() && planes >= 5 && !self.hires() {
            // Hold and modify (fact V4): the top two planes say what the low four bits do to the colour held from the pixel before.
            let data = (idx & 0xF) as u8;
            match (idx >> 4) & 3 {
                0 => self.ham = rgb4(self.colors[idx & 15]),
                1 => self.ham[2] = data,
                2 => self.ham[0] = data,
                _ => self.ham[1] = data,
            }
            return [self.ham[0] * 17, self.ham[1] * 17, self.ham[2] * 17];
        }
        if planes == 6 && !self.ham_mode() && !self.dual() {
            // Extra half-brite: indices 32-63 are the half-bright versions of 0-31 (fact D12).
            let c = rgb4(self.colors[idx & 31]);
            let h = if idx & 32 != 0 { 1 } else { 0 };
            return [(c[0] >> h) * 17, (c[1] >> h) * 17, (c[2] >> h) * 17];
        }
        expand(self.colors[idx & 31])
    }

    /// The colour of one pixel: playfield index `pf` (0 transparent) against the frontmost sprite pixel, by BPLCON2.
    fn compose(&mut self, pf: usize, sprite: Option<(u8, u8)>, in_window: bool) -> [u8; 3] {
        // Outside the horizontal window the playfield shows nothing, but a sprite is still drawn (fact S11: only the vertical window cuts it).
        let pf = if in_window { pf } else { 0 };
        if self.dual() {
            return self.compose_dual(pf, sprite);
        }
        let pf_visible = pf != 0;
        // With a single playfield its place among the sprites is PF2P, BPLCON2 bits 5-3 (fact S10, observed: PF2P alone moves it; the
        // manual's "be careful" note for non-dual playfields says the same).
        let pf1p = ((self.bplcon2 >> 3) & 7).min(4) as u8;
        let c = if in_window {
            self.color_of(pf)
        } else {
            expand(self.colors[0])
        };
        if let Some((reg, group)) = sprite
            && (!pf_visible || group < pf1p)
        {
            return expand(self.colors[usize::from(reg)]);
        }
        c
    }

    /// Dual playfield (fact V2): the odd planes are playfield 1 (colours 1-7), the even planes playfield 2 (colours 9-15); PF2PRI (BPLCON2 bit 6)
    /// puts playfield 2 in front; the sprites sit by PF1P (bits 2-0) and PF2P (bits 5-3).
    fn compose_dual(&self, idx: usize, sprite: Option<(u8, u8)>) -> [u8; 3] {
        let pf1 = (idx & 1) | (idx >> 1 & 2) | (idx >> 2 & 4);
        let pf2 = (idx >> 1 & 1) | (idx >> 2 & 2) | (idx >> 3 & 4);
        let p1 = (self.bplcon2 & 7).min(4) as u8;
        let p2 = ((self.bplcon2 >> 3) & 7).min(4) as u8;
        let layers = if self.bplcon2 & 0x40 != 0 {
            [(pf2, 8usize, p2), (pf1, 0, p1)]
        } else {
            [(pf1, 0, p1), (pf2, 8, p2)]
        };
        for (pf, base, pri) in layers {
            if let Some((reg, group)) = sprite
                && group < pri
            {
                return expand(self.colors[usize::from(reg)]);
            }
            if pf != 0 {
                return expand(self.colors[base + pf]);
            }
        }
        match sprite {
            Some((reg, _)) => expand(self.colors[usize::from(reg)]),
            None => expand(self.colors[0]),
        }
    }

    /// Whether the beam is inside the vertical display window; sprites are only drawn (and collide) there.
    pub fn set_vertical_window(&mut self, open: bool) {
        self.sprites_enabled = open;
    }

    /// The colours of the four hires pixels of one colour clock (a lores pixel is drawn twice). `display` says per pixel whether the beam is
    /// inside the display window; outside it the border (background) colour shows.
    pub fn colour_clock(&mut self, display: [bool; 4]) -> [[u8; 3]; 4] {
        let hires = self.hires();
        let p0 = self.px / 2;
        // Nothing is shifting out and nothing is waiting (the border, or a line with no bitplane DMA): the four pixels are background.
        let idx = if self.pending.is_empty() && !self.active.iter().any(|a| *a) {
            self.px += 4;
            [0; 4]
        } else {
            [
                self.next_pixel_index(hires),
                self.next_pixel_index(hires),
                self.next_pixel_index(hires),
                self.next_pixel_index(hires),
            ]
        };
        let mut sp: [SpriteSample; 2] = [self.sprites.sample(p0), self.sprites.sample(p0 + 1)];
        if !self.sprites_enabled {
            sp = [SpriteSample::default(); 2];
        }
        for k in 0..2 {
            let shown = if display[2 * k] { idx[2 * k] } else { 0 };
            self.sprites.collide(&sp[k], shown, self.dual());
        }
        let mut out = [[0u8; 3]; 4];
        for i in 0..4 {
            let pf = if display[i] { idx[i] } else { 0 };
            out[i] = self.compose(pf, sp[i / 2].front, display[i]);
        }
        out
    }
}

/// The three 4-bit channels of a 12-bit colour.
fn rgb4(c: u16) -> [u8; 3] {
    [(c >> 8 & 0xF) as u8, (c >> 4 & 0xF) as u8, (c & 0xF) as u8]
}

/// Where a hires group starts, in hires pixels after four times its colour clock (fact V1; fitted against the reference).
const HIRES_START: i32 = 6;

/// Hires pixels a BPLCON1 scroll unit moves a hires plane (fact V1).
const HIRES_SCROLL_UNIT: i32 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_nibble_expands_to_8_bits() {
        assert_eq!(expand(0x0F80), [255, 136, 0]);
    }

    #[test]
    fn lores_pixel_stream_from_two_planes() {
        let mut d = Denise::new();
        d.write_bplcon0(0x2200); // two planes, colour
        d.write_color(0, 0x000);
        d.write_color(1, 0xF00);
        d.write_color(2, 0x0F0);
        d.write_color(3, 0x00F);
        d.start_line();
        d.feed_bitplane_word(0, 0b1010_0000_0000_0000);
        d.feed_bitplane_word(1, 0b1100_0000_0000_0000);
        // the group completes at colour clock 0: the first pixel is lores pixel 3, i.e. colour clock 1, second half
        d.group_complete(0);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let c = d.colour_clock([true; 4]);
            seen.push(c);
        }
        // pixels 0-2 are background; pixel 3 = planes bits (1,1) = colour 3 (blue); pixel 4 = (0,1) = colour 2 (green); pixel 5 = (1,0) = 1 ...
        assert_eq!(seen[0], [[0, 0, 0]; 4]);
        assert_eq!(seen[1][2], [0, 0, 255]);
        assert_eq!(seen[1][3], [0, 0, 255]);
        assert_eq!(seen[2][0], [0, 255, 0]);
    }
}
