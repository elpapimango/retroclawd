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
    /// The current lores pixel counter (2 per colour clock).
    px: i32,
    /// For each plane the pixel position its current word started at.
    started: [i32; 6],
    active: [bool; 6],
    sprites: Sprites,
    /// False while the beam is above or below the vertical display window: the reference draws no sprite there (fact S11, observed with p29).
    sprites_enabled: bool,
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
    }

    /// Agnus fetched a word for `plane` (0-5).
    pub fn feed_bitplane_word(&mut self, plane: u8, word: u16) {
        self.latch[plane as usize] = word;
    }

    /// Plane 1's word arrived at colour clock `cc` of the line: the group is complete and starts shifting out a fixed distance after the
    /// write (fact D6): lores pixel `2 * cc + 3`, plus the playfield scroll of each plane.
    pub fn group_complete(&mut self, cc: u16) {
        let base = 2 * i32::from(cc) + 3;
        let s_odd = i32::from(self.bplcon1 & 0xF);
        let s_even = i32::from((self.bplcon1 >> 4) & 0xF);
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

    /// Outputs the lores pixel at the current counter and advances it: the colour index (0-31, or 0-63 in extra-half-brite) of the planes' bits.
    fn next_lores_index(&mut self) -> usize {
        let mut idx = 0usize;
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
                if (0..16).contains(&k) {
                    idx |= (usize::from(self.shift[pl] >> (15 - k) & 1)) << pl;
                } else if k >= 16 {
                    self.active[pl] = false;
                }
            }
        }
        self.pending
            .retain(|p| p.start.iter().any(|&s| s != i32::MAX));
        self.px += 1;
        idx
    }

    /// The colour of a lores pixel by plane index, with extra-half-brite and the background.
    fn color_of(&self, idx: usize) -> [u8; 3] {
        let planes = self.planes();
        if planes == 6 && self.bplcon0 & 0x0800 == 0 && self.bplcon0 & 0x0400 == 0 {
            // Extra half-brite: indices 32-63 are the half-bright versions of 0-31 (fact D12).
            let c = expand(self.colors[idx & 31]);
            return if idx & 32 != 0 {
                [c[0] / 2, c[1] / 2, c[2] / 2]
            } else {
                c
            };
        }
        expand(self.colors[idx & 31])
    }

    /// The colour of one pixel: playfield index `pf` (0 transparent) against the frontmost sprite pixel, by BPLCON2.
    fn compose(&self, pf: usize, sprite: Option<(u8, u8)>, in_window: bool) -> [u8; 3] {
        let pf_visible = in_window && pf != 0;
        if let Some((reg, group)) = sprite {
            // With a single playfield its place among the sprites is PF2P, BPLCON2 bits 5-3 (fact S10, observed: PF2P alone moves it; the
            // manual's "be careful" note for non-dual playfields says the same).
            let pf1p = ((self.bplcon2 >> 3) & 7).min(4) as u8;
            if !pf_visible || group < pf1p {
                return expand(self.colors[usize::from(reg)]);
            }
        }
        if in_window {
            self.color_of(pf)
        } else {
            expand(self.colors[0])
        }
    }

    /// Two colour-clock pixels: the colours of the four hires pixels of one colour clock (lores pixels are doubled). `display` says whether the
    /// beam is inside the display window; outside it the border (background) colour shows.
    /// Whether the beam is inside the vertical display window; sprites are only drawn (and collide) there.
    pub fn set_vertical_window(&mut self, open: bool) {
        self.sprites_enabled = open;
    }

    pub fn colour_clock(&mut self, display: [bool; 4]) -> [[u8; 3]; 4] {
        let bg = expand(self.colors[0]);
        let mut out = [bg; 4];
        // Two lores pixels per colour clock; each is drawn twice across the four raster pixels (hires is not drawn at its own resolution yet).
        let p0 = self.px;
        let idx = [self.next_lores_index(), self.next_lores_index()];
        let mut sp: [SpriteSample; 2] = [self.sprites.sample(p0), self.sprites.sample(p0 + 1)];
        if !self.sprites_enabled {
            sp = [SpriteSample::default(); 2];
        }
        for k in 0..2 {
            let shown = if display[2 * k] { idx[k] } else { 0 };
            self.sprites
                .collide(&sp[k], shown, self.bplcon0 & 0x0400 != 0);
        }
        for i in 0..4 {
            let k = i / 2;
            let pf = if display[i] { idx[k] } else { 0 };
            out[i] = self.compose(pf, sp[k].front, display[i]);
        }
        out
    }
}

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
