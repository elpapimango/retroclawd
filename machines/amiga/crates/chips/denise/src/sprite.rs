//! Denise's sprite side: the eight shifters, attach, priority against the playfield, and the collision registers (facts S1-S9).
//!
//! Register layouts are from the Hardware Reference Manual (Sprite Hardware, nodes 00AE-00D1; System Control Hardware, Video Priorities and
//! Collision Detection, nodes 0158-015D). The horizontal alignment of a sprite against the pixel counter is observed (fact S5).

use serde::{Deserialize, Serialize};

/// The lores pixel of the line at which a sprite with HSTART `h` shows its first (leftmost) pixel is `h + X_OFFSET` (fact S5).
pub const X_OFFSET: i32 = 1;

/// How the sprites look: the colours they use and the size of their pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The first colour register of the even sprites, and of the odd and the attached ones.
    pub banks: [u8; 2],
    /// Super-hires pixels in a sprite pixel: 4, or 2 or 1 on the AGA chips.
    pub size: u8,
    /// SPRxCTL bits 4-3 place the sprite by a half and a quarter lores pixel (AGA).
    pub fine: bool,
}

impl Look {
    pub const OCS: Look = Look {
        banks: [16, 16],
        size: 4,
        fine: false,
    };

    /// The AGA chips' look from BPLCON3 and BPLCON4 on a screen that is super-hires or not (fact A15).
    #[must_use]
    pub fn aga(bplcon3: u16, bplcon4: u16, shres: bool) -> Self {
        Look {
            banks: [(bplcon4 & 0xF0) as u8, (bplcon4 << 4) as u8],
            size: match (bplcon3 >> 6 & 3, shres) {
                (0, false) | (1, _) => 4,
                (0, true) | (2, _) => 2,
                _ => 1,
            },
            fine: true,
        }
    }
}

/// What the eight sprites show at one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteSample {
    /// The colour register (16-31, or in the banks of an AGA chip) and priority group (0-3) of the frontmost visible sprite pixel.
    pub front: Option<(u8, u8)>,
    /// Which priority groups have a non-transparent pixel, for collisions (odd sprites only when CLXCON enables them).
    pub present: [bool; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sprites {
    pos: [u16; 8],
    ctl: [u16; 8],
    /// FMODE bit 15 (AGA SSCAN2): SPRxPOS bit 7 (H8) is then left out of the comparison and is the doubling enable (fact A12). Not saved.
    #[serde(skip)]
    scan_double: bool,
    data: [[u16; 4]; 8],
    datb: [[u16; 4]; 8],
    /// Words of each sprite's current line: 1, or 2 or 4 with an AGA sprite width (fact A10).
    width: [u8; 8],
    armed: [bool; 8],
    clxcon: u16,
    clxdat: u16,
    /// No sprite shows before this super-hires pixel of the line (`none_near`). Not saved.
    #[serde(skip, default = "unknown")]
    clear_until: i32,
}

/// `clear_until` when it has to be worked out again.
fn unknown() -> i32 {
    i32::MIN
}

impl Default for Sprites {
    fn default() -> Self {
        Self {
            pos: [0; 8],
            ctl: [0; 8],
            scan_double: false,
            data: [[0; 4]; 8],
            datb: [[0; 4]; 8],
            width: [1; 8],
            armed: [false; 8],
            clxcon: 0,
            clxdat: 0,
            clear_until: unknown(),
        }
    }
}

impl Sprites {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The horizontal start: the high 8 bits are SPRxPOS bits 7-0, the low bit is SPRxCTL bit 0.
    #[must_use]
    pub fn hstart(&self, n: usize) -> i32 {
        let mask = if self.scan_double { 0x7F } else { 0xFF };
        i32::from(self.pos[n] & mask) << 1 | i32::from(self.ctl[n] & 1)
    }

    pub fn set_scan_double(&mut self, on: bool) {
        self.scan_double = on;
        self.clear_until = unknown();
    }

    /// SPRxPOS of every sprite.
    #[must_use]
    pub fn positions(&self) -> [u16; 8] {
        self.pos
    }

    /// A write to SPRxPOS (`k` 0), SPRxCTL (1, disarms the sprite), SPRxDATA (2, arms it) or SPRxDATB (3) of sprite `n`.
    pub fn write(&mut self, n: usize, k: usize, v: u16) {
        self.clear_until = unknown();
        match k {
            0 => self.pos[n] = v,
            1 => {
                self.ctl[n] = v;
                self.armed[n] = false;
            }
            2 => {
                self.data[n] = [v, 0, 0, 0];
                self.width[n] = 1;
                self.armed[n] = true;
            }
            _ => self.datb[n] = [v, 0, 0, 0],
        }
    }

    /// Agnus fetched `a` and `b` (2 or 4 words each) for sprite `n` at once (fact A10): the sprite is armed and shows 32 or 64 pixels.
    pub fn write_wide(&mut self, n: usize, a: &[u16], b: &[u16]) {
        self.clear_until = unknown();
        self.data[n] = [0; 4];
        self.datb[n] = [0; 4];
        let k = a.len().min(b.len()).min(4);
        self.data[n][..k].copy_from_slice(&a[..k]);
        self.datb[n][..k].copy_from_slice(&b[..k]);
        self.width[n] = k.max(1) as u8;
        self.armed[n] = true;
    }

    /// Refuses a restored width that is not 1, 2 or 4 words (it indexes the data arrays).
    ///
    /// # Errors
    /// The refusal message.
    pub fn validate(&self) -> Result<(), String> {
        if self.width.iter().all(|w| matches!(w, 1 | 2 | 4)) {
            Ok(())
        } else {
            Err("a sprite width is not 1, 2 or 4 words".into())
        }
    }

    pub fn write_clxcon(&mut self, v: u16) {
        self.clxcon = v;
    }

    /// CLXDAT: bit 15 reads 1, the collision bits clear on reading (fact S8).
    pub fn read_clxdat(&mut self) -> u16 {
        let v = self.clxdat | 0x8000;
        self.clxdat = 0;
        v
    }

    #[must_use]
    pub fn armed(&self, n: usize) -> bool {
        self.armed[n]
    }

    // `max(1).min(4)` and not `clamp(1, 4)`: the generic clamp was not inlined and showed as 3-5 % of the profile (it runs for every sprite at every pixel)
    #[allow(clippy::manual_clamp)]
    fn value(&self, n: usize, at: i32, look: &Look) -> u8 {
        if !self.armed[n] {
            return 0;
        }
        let mut k = at - 4 * (self.hstart(n) + X_OFFSET);
        if look.fine {
            k -= i32::from(self.ctl[n] >> 3 & 3);
        }
        // with H8 out of the comparison the sprite shows in both halves of the line
        if self.scan_double && k >= 1024 {
            k -= 1024;
        }
        // the size is 4, 2 or 1; an arithmetic shift keeps what is left of the sprite negative
        k >>= look.size >> 1;
        if !(0..16 * i32::from(self.width[n].max(1).min(4))).contains(&k) {
            return 0;
        }
        let (w, bit) = ((k / 16) as usize, 15 - (k % 16) as u32);
        ((self.data[n][w] >> bit) & 1) as u8 | (((self.datb[n][w] >> bit) & 1) as u8) << 1
    }

    /// The beam is back at the left edge.
    pub fn start_line(&mut self) {
        self.clear_until = unknown();
    }

    /// True when no sprite can show in the colour clock that starts at super-hires pixel `at`. It may say false for one that none shows in.
    #[inline]
    pub fn none_near(&mut self, at: i32) -> bool {
        at + 8 <= self.clear_until || self.look_for_near(at)
    }

    fn look_for_near(&mut self, at: i32) -> bool {
        if !self.any_armed() {
            self.clear_until = i32::MAX;
            return true;
        }
        // a doubled line shows a sprite in both halves
        if self.scan_double {
            return false;
        }
        let mut next = i32::MAX;
        for n in (0..8).filter(|&n| self.armed[n]) {
            // at its widest: four super-hires pixels a pixel, and up to three further on
            let start = 4 * (self.hstart(n) + X_OFFSET);
            let end = start + 3 + 64 * i32::from(self.width[n].max(1));
            if at >= end {
                continue;
            }
            if at + 8 > start {
                return false;
            }
            next = next.min(start);
        }
        self.clear_until = next;
        true
    }

    #[must_use]
    pub fn any_armed(&self) -> bool {
        self.armed != [false; 8]
    }

    /// Whether some sprite has edges between lores pixels, so that each smaller pixel must be sampled.
    #[must_use]
    pub fn finer_than_lores(&self, look: &Look) -> bool {
        self.any_armed() && (look.size != 4 || look.fine && self.ctl.iter().any(|c| c & 0x18 != 0))
    }

    /// The eight sprites at lores pixel `px`, as the older chips show them.
    #[must_use]
    pub fn sample(&self, px: i32) -> SpriteSample {
        self.sample_at(4 * px, &Look::OCS)
    }

    /// The eight sprites at super-hires pixel `at`.
    #[must_use]
    pub fn sample_at(&self, at: i32, look: &Look) -> SpriteSample {
        let mut out = SpriteSample::default();
        // This runs twice a colour clock, and most of the time no sprite is armed or none is at this pixel.
        if self.armed == [false; 8] {
            return out;
        }
        let values: [u8; 8] = std::array::from_fn(|n| self.value(n, at, look));
        if values == [0; 8] {
            return out;
        }
        let [even_bank, odd_bank] = look.banks;
        for g in 0..4 {
            let even = values[2 * g];
            let odd = values[2 * g + 1];
            let attached = self.ctl[2 * g + 1] & 0x80 != 0;
            let (reg, visible) = if attached {
                let v = odd << 2 | even;
                (odd_bank + v, v != 0)
            } else if even != 0 {
                (even_bank + 4 * g as u8 + even, true)
            } else {
                (odd_bank + 4 * g as u8 + odd, odd != 0)
            };
            out.present[g] = even != 0 || (self.clxcon & (0x1000 << g) != 0 && odd != 0);
            if visible && out.front.is_none() {
                out.front = Some((reg, g as u8));
            }
        }
        out
    }

    /// Updates CLXDAT for one pixel: `sample` is the sprites there and `idx` the bitplane colour index (bit k = plane k+1).
    pub fn collide(&mut self, sample: &SpriteSample, idx: usize, dual_playfield: bool) {
        // With no sprite at the pixel only the two playfields of dual playfield mode can collide.
        if !dual_playfield && sample.present == [false; 4] {
            return;
        }
        let enabled = (self.clxcon >> 6) & 0x3F;
        let want = self.clxcon & 0x3F;
        let matches = |planes: u16| -> bool {
            let mask = enabled & planes;
            (idx as u16 ^ want) & mask == 0
        };
        // Each set matches on its own enabled planes (a set with none enabled matches everywhere). In dual playfield mode the two bits are
        // independent; with a single playfield the reference reports a sprite against the odd planes only where the even planes match too
        // (fact S9, observed: p28 with one sprite at a time, 19 CLXCON values, 8 sprites, no mismatch).
        let odd_match = matches(0b01_0101);
        let even = matches(0b10_1010);
        let odd = if dual_playfield {
            odd_match
        } else {
            odd_match && even
        };
        // The playfield-to-playfield bit is only ever set in dual playfield mode (fact S9: the reference never sets it with BPLCON0 DBLPF clear).
        if dual_playfield && odd && even {
            self.clxdat |= 1;
        }
        for (g, present) in sample.present.iter().enumerate().take(4) {
            if !present {
                continue;
            }
            if odd {
                self.clxdat |= 1 << (1 + g);
            }
            if even {
                self.clxdat |= 1 << (5 + g);
            }
        }
        let pairs = [
            (0, 1, 9),
            (0, 2, 10),
            (0, 3, 11),
            (1, 2, 12),
            (1, 3, 13),
            (2, 3, 14),
        ];
        for (a, b, bit) in pairs {
            if sample.present[a] && sample.present[b] {
                self.clxdat |= 1 << bit;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_clock_said_to_have_no_sprite_near_shows_none() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut none, mut shown) = (0, 0);
        for case in 0..2000 {
            let mut s = Sprites::new();
            s.set_scan_double(case % 5 == 0);
            for _ in 0..next() % 12 {
                s.write((next() % 8) as usize, (next() % 4) as usize, next() as u16);
            }
            s.start_line();
            for cc in 0..227 {
                match next() % 40 {
                    0 => s.write((next() % 8) as usize, (next() % 4) as usize, next() as u16),
                    1 => {
                        let w = [next() as u16, next() as u16, next() as u16, next() as u16];
                        let k = [2, 4][(next() % 2) as usize];
                        s.write_wide((next() % 8) as usize, &w[..k], &w[..k]);
                    }
                    _ => {}
                }
                let quiet = s.none_near(8 * cc);
                for look in [Look::OCS, Look::aga(0x40 * (case % 4) as u16, 0x11, true)] {
                    for at in 8 * cc..8 * cc + 8 {
                        let blank = s.sample_at(at, &look) == SpriteSample::default();
                        assert!(blank || !quiet, "case {case} pixel {at}");
                        shown += u32::from(!blank);
                    }
                }
                none += u32::from(quiet);
            }
        }
        assert!(none > 10_000 && shown > 10_000, "{none} {shown}");
    }
}
