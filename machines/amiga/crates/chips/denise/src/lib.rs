//! Amiga Denise (OCS): colour registers, bitplane shifters and the pixel output (facts D1-D20).
#![forbid(unsafe_code)]

pub mod sprite;

use serde::{Deserialize, Serialize};
use sprite::{Look, SpriteSample, Sprites};

/// A colour as the machine outputs it: 8 bits per channel (a 12-bit nibble `n` shows as `n * 17`, fact D1).
#[must_use]
pub fn expand(c12: u16) -> [u8; 3] {
    let n = |s: u32| (((c12 >> s) & 0xF) * 17) as u8;
    [n(8), n(4), n(0)]
}

/// `0xRRGGBB` as red, green, blue.
fn unpack(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn pack(c: [u8; 3]) -> u32 {
    u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2])
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Denise {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    /// The palette as 8-bit RGB packed `0xRRGGBB`: 32 entries used on the OCS/ECS chips, 256 on the AGA Lisa (fact A1).
    colors: Vec<u32>,
    /// The AGA Lisa: BPLCON3 banks and LOCT, 24-bit colours, eight planes, HAM8, BPLCON4 (facts A1-A7).
    aga: bool,
    /// BPLCON3 (bank, PF2OF, LOCT, ...) and BPLCON4 (BPLAM, sprite banks); the defaults are the OCS-equivalent ones.
    bplcon3: u16,
    /// Sprites are clipped to the horizontal display window unless BRDSPRT and ECSENA are set (fact S12).
    clip_sprites: bool,
    bplcon4: u16,
    /// BPLCON0: bit 15 HIRES, 14-12 BPU, 11 HAM, 10 DBLPF, 9 COLOR.
    bplcon0: u16,
    /// BPLCON1: bits 3-0 scroll of the odd planes, bits 7-4 of the even planes (lores pixels).
    bplcon1: u16,
    bplcon2: u16,
    /// Words fetched for the group being assembled, by plane.
    latch: [[u16; 4]; 8],
    /// How many words of the latch are valid (1, or 2 or 4 with an AGA fetch width, fact A9).
    latch_n: u8,
    /// The planes' words being shifted out, and how many pixels of them have been shown.
    shift: [[u16; 4]; 8],
    shift_n: [u8; 8],
    /// Scheduled loads: (the lores pixel position the group starts at for odd planes and even planes, the words).
    pending: Vec<Pending>,
    /// The current pixel counter in hires pixels (4 per colour clock; a lores pixel is two of them).
    px: i32,
    /// For each plane the pixel position its current word started at.
    started: [i32; 8],
    active: [bool; 8],
    sprites: Sprites,
    /// False while the beam is above or below the vertical display window: the reference draws no sprite there (fact S11, observed with p29).
    sprites_enabled: bool,
    /// The hold-and-modify colour so far on this line (4-bit channels).
    ham: [u8; 3],
    /// The same for HAM8: 8-bit channels.
    ham8: [u8; 3],
    /// What is shifting out now, worked out from the fields above whenever something changes. Not saved.
    #[serde(skip)]
    run: Run,
}

/// The bitplane data from pixel `from` on, up to `until`: before that pixel no group arrives and no plane's data ends.
#[derive(Clone, Copy, Debug)]
struct Run {
    from: i32,
    until: i32,
    hires: bool,
    /// Each plane's bits, the one for pixel `from` on top; a bit lasts two pixels in lores. Zero for a plane with nothing to show.
    bits: [u64; 8],
}

impl Default for Run {
    /// Out of date at any pixel: it is worked out before the next one.
    fn default() -> Self {
        Self {
            from: 0,
            until: i32::MIN,
            hires: false,
            bits: [0; 8],
        }
    }
}

/// Four pixels' bits of one plane (the first on top) as one byte a pixel, the first lowest.
const SPREAD: [u32; 16] = {
    let mut t = [0u32; 16];
    let mut n = 0;
    while n < 16 {
        t[n] = (n as u32 >> 3 & 1)
            | (n as u32 >> 2 & 1) << 8
            | (n as u32 >> 1 & 1) << 16
            | (n as u32 & 1) << 24;
        n += 1;
    }
    t
};

/// The same for two lores pixels, each two hires pixels wide.
const SPREAD_LORES: [u32; 4] = [0, 0x0101_0000, 0x0000_0101, 0x0101_0101];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Pending {
    start: [i32; 8],
    words: [[u16; 4]; 8],
    n: u8,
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
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            colors: vec![0; 256],
            aga: false,
            bplcon3: 0x0C00,
            clip_sprites: false,
            bplcon4: 0x0011,
            bplcon0: 0,
            bplcon1: 0,
            bplcon2: 0,
            latch: [[0; 4]; 8],
            latch_n: 1,
            shift: [[0; 4]; 8],
            shift_n: [1; 8],
            pending: Vec::new(),
            px: 0,
            started: [i32::MIN; 8],
            active: [false; 8],
            sprites: Sprites::new(),
            sprites_enabled: true,
            ham: [0; 3],
            ham8: [0; 3],
            run: Run::default(),
        }
    }

    /// Selects the AGA Lisa.
    /// Refuses a restored palette of the wrong size (it is indexed with `& 255`).
    pub fn validate(&self) -> Result<(), String> {
        if self.colors.len() != 256 {
            return Err(format!(
                "the palette has {} entries, not 256",
                self.colors.len()
            ));
        }
        // The fetched word counts index the 4-word latches (facts A9).
        let ok = |n: u8| matches!(n, 1 | 2 | 4);
        if !ok(self.latch_n)
            || !self.shift_n.iter().copied().all(ok)
            || !self.pending.iter().all(|p| ok(p.n))
        {
            return Err("a bitplane word count is not 1, 2 or 4".into());
        }
        self.sprites.validate()?;
        if self.pending.len() > 8 {
            return Err("too many pending bitplane groups".into());
        }
        Ok(())
    }

    /// FMODE (AGA): bit 15 (SSCAN2) takes SPRxPOS bit 7 out of the sprites' horizontal position (fact A12).
    pub fn write_fmode(&mut self, v: u16) {
        self.sprites.set_scan_double(v & 0x8000 != 0);
    }

    #[must_use]
    pub fn sprite_positions(&self) -> [u16; 8] {
        self.sprites.positions()
    }

    pub fn set_aga(&mut self, aga: bool) {
        self.aga = aga;
    }

    /// Clip the sprites to the horizontal display window, as the reference does (fact S12); off in a bare Denise.
    pub fn set_sprite_window_clip(&mut self, on: bool) {
        self.clip_sprites = on;
    }

    pub fn write_bplcon3(&mut self, v: u16) {
        self.bplcon3 = v;
    }

    pub fn write_bplcon4(&mut self, v: u16) {
        self.bplcon4 = v;
    }

    /// A write to COLOR`idx` (0-31). On the AGA chip BPLCON3's bank picks the 32-colour block and LOCT says whether the nibbles written are the
    /// high (clear: the low nibbles become equal to them) or the low ones (set: the high nibbles stay) (fact A1).
    pub fn write_color(&mut self, idx: usize, v: u16) {
        let (bank, loct) = if self.aga {
            (usize::from(self.bplcon3 >> 13), self.bplcon3 & 0x0200 != 0)
        } else {
            (0, false)
        };
        let slot = bank * 32 + (idx & 31);
        let old = self.colors[slot];
        let mut c = 0u32;
        for (i, s) in [8u32, 4, 0].into_iter().enumerate() {
            let n = u32::from((v >> s) & 0xF);
            let old_c = old >> (16 - 8 * i as u32) & 0xFF;
            let comp = if loct { (old_c & 0xF0) | n } else { n * 17 };
            c = c << 8 | comp;
        }
        self.colors[slot] = c;
    }

    /// The 12-bit value of a palette entry's high nibbles (for debugging).
    #[must_use]
    pub fn color(&self, idx: usize) -> u16 {
        let n = self.nib(idx);
        (u16::from(n[0]) << 8) | (u16::from(n[1]) << 4) | u16::from(n[2])
    }

    /// The high nibbles of a palette entry (what a 12-bit chip would hold).
    fn nib(&self, idx: usize) -> [u8; 3] {
        let c = self.colors[idx & 255];
        [
            (c >> 20 & 0xF) as u8,
            (c >> 12 & 0xF) as u8,
            (c >> 4 & 0xF) as u8,
        ]
    }

    /// The 24-bit entry `idx` as red, green, blue (AGA, fact A1).
    #[must_use]
    pub fn rgb_of(&self, idx: usize) -> [u8; 3] {
        self.rgb(idx)
    }

    fn rgb(&self, idx: usize) -> [u8; 3] {
        unpack(self.colors[idx & 255])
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

    /// Sprite `n`'s data fetched 32 or 64 bits wide: `a` and `b` are its SPRxDATA and SPRxDATB words (fact A10).
    pub fn write_sprite_wide(&mut self, n: usize, a: &[u16], b: &[u16]) {
        self.sprites.write_wide(n, a, b);
    }

    pub fn write_clxcon(&mut self, v: u16) {
        self.sprites.write_clxcon(v);
    }

    /// CLXDAT (clears on reading).
    pub fn read_clxdat(&mut self) -> u16 {
        self.sprites.read_clxdat()
    }

    #[must_use]
    #[inline]
    pub fn hires(&self) -> bool {
        self.bplcon0 & 0x8000 != 0
    }

    #[inline]
    fn planes(&self) -> usize {
        if self.aga && self.bplcon0 & 0x10 != 0 {
            return 8;
        }
        (((self.bplcon0 >> 12) & 7) as usize).min(if self.aga { 7 } else { 6 })
    }

    /// The start of a line: the pixel counter returns to the left edge.
    pub fn start_line(&mut self) {
        self.px = 0;
        self.pending.clear();
        self.active = [false; 8];
        self.run.until = i32::MIN;
        self.sprites.start_line();
        self.ham = self.nib(0);
        self.ham8 = self.rgb(0);
    }

    /// Agnus fetched a word for `plane` (0-5).
    pub fn feed_bitplane_word(&mut self, plane: u8, word: u16) {
        self.feed_bitplane_words(plane, &[word]);
    }

    /// Agnus fetched `words` (1, 2 or 4 of them, consecutive in memory) for `plane` at once; they shift out one after the other.
    pub fn feed_bitplane_words(&mut self, plane: u8, words: &[u16]) {
        let l = &mut self.latch[plane as usize];
        *l = [0; 4];
        l[..words.len()].copy_from_slice(words);
        self.latch_n = words.len() as u8;
    }

    /// Plane 1's word arrived at colour clock `cc` of the line: the group is complete and starts shifting out a fixed distance after the
    /// write (fact D6, V1): hires pixel `4 * cc + 6` in lores (lores pixel `2 * cc + 3`), plus the playfield scroll of each plane (lores: two
    /// hires pixels a unit; hires: `HIRES_SHIFT` more, a unit being a hires pixel).
    pub fn group_complete(&mut self, cc: u16) {
        self.schedule_group(cc, false);
    }

    /// `group_complete` for super-hires: the pixel counter then counts super-hires pixels, 8 a colour clock (fact V14).
    pub fn group_complete_shres(&mut self, cc: u16) {
        self.schedule_group(cc, true);
    }

    fn schedule_group(&mut self, cc: u16, shres: bool) {
        let hires = shres || self.hires();
        let scale = if shres { 2 } else { 1 };
        let n = self.latch_n.max(1);
        let ready = (4 * i32::from(cc) + if hires { HIRES_START } else { 6 }) * scale;
        let place = |scroll: u16| -> i32 {
            let low = i32::from(scroll & 15);
            // The AGA's extra bits are 9-8 (half and quarter lores pixels: a quarter is a super-hires pixel, a half a hires pixel, and what is
            // finer than the resolution does not show) and 11-10 (16 and 32 lores pixels) of each playfield (fact A13).
            let (fine, high) = if self.aga {
                (i32::from(scroll >> 8 & 3), i32::from(scroll >> 10 & 3))
            } else {
                (0, 0)
            };
            let fine = match (shres, hires) {
                (true, _) => fine,
                (false, true) => fine >> 1,
                (false, false) => 0,
            };
            if n == 1 && !shres {
                let unit = if hires { HIRES_SCROLL_UNIT } else { 2 };
                return ready + (low & if hires { 7 } else { 15 }) * unit + fine;
            }
            // A fetch waits in the latch until the pixel counter reaches the scroll value within the fetch's width (facts A13, V14).
            let width = i32::from(n) * if hires { 16 } else { 32 };
            let scroll = (2 * low + 32 * high) * scale + fine;
            ready + (WIDE_ORIGIN * scale + scroll - ready).rem_euclid(width)
        };
        // the even planes' bits are four above the odd planes'
        let (s_odd, s_even) = (place(self.bplcon1), place(self.bplcon1 >> 4));
        let mut start = [0i32; 8];
        for (i, s) in start.iter_mut().enumerate() {
            *s = if i % 2 == 0 { s_odd } else { s_even };
        }
        self.run.until = self.run.until.min(s_odd).min(s_even);
        self.pending.push(Pending {
            start,
            words: self.latch,
            n: self.latch_n.max(1),
            planes: self.planes() as u8,
        });
        // At most two groups are ever pending (the next arrives 16 pixels later).
        if self.pending.len() > 3 {
            self.pending.remove(0);
        }
    }

    /// Outputs the next four hires pixels (one colour clock) and advances the counter: each pixel's planes' bits as an index (0-255), one to a
    /// byte, the first pixel lowest. In lores a plane's word lasts 32 hires pixels and each bit two of them; in hires 16 and one. The pixels are
    /// cut from the current run, and a new run is worked out where that ends, which gives the same indices as four calls of the one-pixel loop
    /// (`next_pixel_index_reference`, the test's yardstick).
    #[inline]
    fn next_pixel_indices(&mut self, hires: bool) -> u32 {
        let end = self.px + 4;
        if end <= self.run.until && self.run.hires == hires {
            let out = self.run_pixels(self.px);
            self.px = end;
            return out;
        }
        self.pixels_across_runs(hires)
    }

    /// The four pixels from `px` on as the current run has them; those past its end mean nothing.
    #[inline]
    fn run_pixels(&self, px: i32) -> u32 {
        let k = (px - self.run.from) as u32;
        let mut out = 0;
        if self.run.hires {
            for (pl, b) in self.run.bits.iter().enumerate() {
                out |= SPREAD[(b << (k & 63) >> 60) as usize] << pl;
            }
        } else {
            for (pl, b) in self.run.bits.iter().enumerate() {
                out |= SPREAD_LORES[(b << (k >> 1 & 63) >> 62) as usize] << pl;
            }
        }
        out
    }

    fn pixels_across_runs(&mut self, hires: bool) -> u32 {
        let (first, end) = (self.px, self.px + 4);
        let mut out = 0;
        while self.px < end {
            if self.px >= self.run.until || self.run.hires != hires {
                self.start_run(hires);
            }
            let n = self.run.until.min(end) - self.px;
            let keep = u32::MAX >> (32 - 8 * n);
            out |= (self.run_pixels(self.px) & keep) << (8 * (self.px - first));
            self.px += n;
        }
        out
    }

    /// Works out the run that starts at the current pixel: the groups whose start has arrived are taken, and planes at their end stop.
    fn start_run(&mut self, hires: bool) {
        let px = self.px;
        let mut until = i32::MAX;
        for p in &mut self.pending {
            for pl in 0..8 {
                if p.start[pl] > px {
                    until = until.min(p.start[pl]);
                    continue;
                }
                if pl < p.planes as usize {
                    self.shift[pl] = p.words[pl];
                    self.shift_n[pl] = p.n;
                    self.started[pl] = p.start[pl];
                    self.active[pl] = true;
                }
                // consumed for this plane: mark with a sentinel by moving it far away
                p.start[pl] = i32::MAX;
            }
        }
        self.pending
            .retain(|p| p.start.iter().any(|&s| s != i32::MAX));
        let mut bits = [0; 8];
        for (pl, b) in bits.iter_mut().enumerate() {
            if !self.active[pl] {
                continue;
            }
            let k = px - self.started[pl];
            let total = i32::from(self.shift_n[pl]) << if hires { 4 } else { 5 };
            if k >= total {
                self.active[pl] = false;
            } else if k < 0 {
                until = until.min(self.started[pl]);
            } else {
                until = until.min(self.started[pl] + total);
                if !hires && (k | px) % 2 != 0 {
                    // lores pixels that straddle the pairs `run_pixels` cuts (after a change of resolution) go one by one
                    until = until.min(px + 1);
                }
                let words = self.shift[pl]
                    .iter()
                    .fold(0u64, |a, w| a << 16 | u64::from(*w));
                *b = words << if hires { k } else { k >> 1 };
            }
        }
        self.run = Run {
            from: px,
            until,
            hires,
            bits,
        };
    }

    /// The one-pixel loop `next_pixel_indices` replaced, kept as the test's yardstick.
    #[cfg(test)]
    fn next_pixel_index_reference(&mut self, hires: bool) -> usize {
        let mut idx = 0usize;
        let span = if hires { 16 } else { 32 };
        for pl in 0..8 {
            // Take any pending group for this plane whose start has arrived.
            let mut i = 0;
            while i < self.pending.len() {
                let p = self.pending[i];
                if p.start[pl] <= self.px && pl < p.planes as usize {
                    self.shift[pl] = p.words[pl];
                    self.shift_n[pl] = p.n;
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
                let total = span * i32::from(self.shift_n[pl]);
                if (0..total).contains(&k) {
                    let (w, k) = (((k / span) as usize).min(3), k % span);
                    let bit = if hires { k } else { k / 2 };
                    idx |= (usize::from(self.shift[pl][w] >> (15 - bit) & 1)) << pl;
                } else if k >= total {
                    self.active[pl] = false;
                }
            }
        }
        self.pending
            .retain(|p| p.start.iter().any(|&s| s != i32::MAX));
        self.px += 1;
        idx
    }

    #[inline]
    fn dual(&self) -> bool {
        self.bplcon0 & 0x0400 != 0
    }

    #[inline]
    fn ham_mode(&self) -> bool {
        self.bplcon0 & 0x0800 != 0
    }

    /// The colour of a pixel by plane index: extra-half-brite, hold-and-modify (which carries the line's colour on) or the palette.
    fn color_of(&mut self, idx: usize) -> [u8; 3] {
        let planes = self.planes();
        if self.aga {
            return self.color_of_aga(idx, planes);
        }
        if self.ham_mode() && planes >= 5 && !self.hires() {
            // Hold and modify (fact V4): the top two planes say what the low four bits do to the colour held from the pixel before.
            let data = (idx & 0xF) as u8;
            match (idx >> 4) & 3 {
                0 => self.ham = self.nib(idx & 15),
                1 => self.ham[2] = data,
                2 => self.ham[0] = data,
                _ => self.ham[1] = data,
            }
            return [self.ham[0] * 17, self.ham[1] * 17, self.ham[2] * 17];
        }
        if planes == 6 && !self.ham_mode() && !self.dual() {
            // Extra half-brite: indices 32-63 are the half-bright versions of 0-31 (fact D12).
            let c = self.nib(idx & 31);
            let h = if idx & 32 != 0 { 1 } else { 0 };
            return [(c[0] >> h) * 17, (c[1] >> h) * 17, (c[2] >> h) * 17];
        }
        self.rgb(idx & 31)
    }

    /// The AGA Lisa's colour of a pixel index: HAM8, extra-half-brite, BPLAM and the 256-colour palette (facts A3-A6).
    fn color_of_aga(&mut self, idx: usize, planes: usize) -> [u8; 3] {
        if self.ham_mode() && planes >= 5 && !self.hires() {
            if planes == 8 {
                // HAM8: the low two bits are the command, the top six the data (fact A3).
                let data = (idx >> 2) as u8;
                match idx & 3 {
                    0 => self.ham8 = self.rgb(idx >> 2),
                    1 => self.ham8[2] = (data << 2) | (self.ham8[2] & 3),
                    2 => self.ham8[0] = (data << 2) | (self.ham8[0] & 3),
                    _ => self.ham8[1] = (data << 2) | (self.ham8[1] & 3),
                }
                return self.ham8;
            }
            let data = (idx & 0xF) as u8;
            match (idx >> 4) & 3 {
                0 => self.ham = self.nib(idx & 15),
                1 => self.ham[2] = data,
                2 => self.ham[0] = data,
                _ => self.ham[1] = data,
            }
            return [self.ham[0] * 17, self.ham[1] * 17, self.ham[2] * 17];
        }
        let idx = idx ^ usize::from(self.bplcon4 >> 8);
        if planes == 6 && !self.ham_mode() && !self.dual() && self.bplcon2 & 0x200 == 0 {
            let c = self.rgb(idx & 31);
            if idx & 32 != 0 {
                return [c[0] >> 1, c[1] >> 1, c[2] >> 1];
            }
            return c;
        }
        self.rgb(idx & 255)
    }

    /// The colour of one pixel: playfield index `pf` (0 transparent) against the frontmost sprite pixel, by BPLCON2.
    fn compose(&mut self, pf: usize, sprite: Option<(u8, u8)>, in_window: bool) -> [u8; 3] {
        // Outside the horizontal window the playfield shows nothing; a sprite there is cut in `colour_clock` unless BRDSPRT shows it (fact S12).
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
            self.rgb(0)
        };
        if let Some((reg, group)) = sprite
            && (!pf_visible || group < pf1p)
        {
            return self.rgb(usize::from(reg));
        }
        c
    }

    /// Dual playfield (fact V2): the odd planes are playfield 1 (colours 1-7), the even planes playfield 2 (colours 9-15); PF2PRI (BPLCON2 bit 6)
    /// puts playfield 2 in front; the sprites sit by PF1P (bits 2-0) and PF2P (bits 5-3).
    fn compose_dual(&self, idx: usize, sprite: Option<(u8, u8)>) -> [u8; 3] {
        let pf1 = (idx & 1) | (idx >> 1 & 2) | (idx >> 2 & 4) | (idx >> 3 & 8);
        let pf2 = (idx >> 1 & 1) | (idx >> 2 & 2) | (idx >> 3 & 4) | (idx >> 4 & 8);
        // PF2OF (BPLCON3 bits 12-10) is where playfield 2's colours start: 8 by default, as on the OCS chips (fact A5).
        let pf2_base = if self.aga {
            [0usize, 2, 4, 8, 16, 32, 64, 128][usize::from((self.bplcon3 >> 10) & 7)]
        } else {
            8
        };
        let p1 = (self.bplcon2 & 7).min(4) as u8;
        let p2 = ((self.bplcon2 >> 3) & 7).min(4) as u8;
        let layers = if self.bplcon2 & 0x40 != 0 {
            [(pf2, pf2_base, p2), (pf1, 0, p1)]
        } else {
            [(pf1, 0, p1), (pf2, pf2_base, p2)]
        };
        for (pf, base, pri) in layers {
            if let Some((reg, group)) = sprite
                && group < pri
            {
                return self.rgb(usize::from(reg));
            }
            if pf != 0 {
                return self.rgb(base + pf);
            }
        }
        match sprite {
            Some((reg, _)) => self.rgb(usize::from(reg)),
            None => self.rgb(0),
        }
    }

    /// Whether the beam is inside the vertical display window; sprites are only drawn (and collide) there.
    pub fn set_vertical_window(&mut self, open: bool) {
        self.sprites_enabled = open;
    }

    /// The sprites in the colour clock that starts at lores pixel `p0`, which has `N` pixels (4 hires or 8 super-hires), and a shift: pixel `i`
    /// shows sample `i >> shift`. There is one sample a lores pixel, or one a pixel only where a sprite has edges in between.
    #[inline]
    fn sprite_pixels<const N: usize>(
        &mut self,
        p0: i32,
        display: &[bool; N],
    ) -> ([SpriteSample; N], usize) {
        let mut sp = [SpriteSample::default(); N];
        let coarse = if N == 8 { 2 } else { 1 };
        if !self.sprites_enabled || self.sprites.none_near(4 * p0) {
            return (sp, coarse);
        }
        let look = if self.aga {
            Look::aga(self.bplcon3, self.bplcon4, N == 8)
        } else {
            Look::OCS
        };
        let shift = if self.sprites.finer_than_lores(&look) {
            0
        } else {
            coarse
        };
        let clip = self.clip_sprites && !(self.bplcon0 & 1 != 0 && self.bplcon3 & 2 != 0);
        for (k, s) in sp.iter_mut().enumerate().take(N >> shift) {
            let i = k << shift;
            if !clip || display[i] {
                *s = self.sprites.sample_at(4 * p0 + (i * 8 / N) as i32, &look);
            }
        }
        (sp, shift)
    }

    /// Sets CLXDAT for the pixels of a colour clock: once a lores pixel, more often only where a sprite's edge falls between two.
    fn collide<const N: usize>(
        &mut self,
        (sp, shift): (&[SpriteSample; N], usize),
        idx: u64,
        display: &[bool; N],
    ) {
        let dual = self.dual();
        for k in 0..N >> shift {
            let i = k << shift;
            if !i.is_multiple_of(N / 2) && sp[k].present == sp[k - 1].present {
                continue;
            }
            // with no sprite at the pixel only dual playfield mode can collide (`Sprites::collide` returns at once otherwise)
            if dual || sp[k].present != [false; 4] {
                let shown = if display[i] { idx >> (8 * i) & 255 } else { 0 };
                self.sprites.collide(&sp[k], shown as usize, dual);
            }
        }
    }

    /// The plane bits (a byte a pixel) and the sprites of a colour clock without the layers a debugger hides: bits 0-7 are the planes, 8 the
    /// sprites. The last value says whether there are sprites to draw.
    #[cfg(feature = "debug")]
    fn without_hidden<const N: usize>(
        &self,
        idx: u64,
        sp: [SpriteSample; N],
        sprites: bool,
    ) -> (u64, [SpriteSample; N], bool) {
        let planes = u64::from(!self.hidden_layers as u8) * 0x0101_0101_0101_0101;
        if self.hidden_layers & 0x100 != 0 {
            return (idx & planes, [SpriteSample::default(); N], false);
        }
        (idx & planes, sp, sprites)
    }

    /// The colours of the four hires pixels of one colour clock as red, green, blue (`colour_clock_packed`).
    pub fn colour_clock(&mut self, display: [bool; 4]) -> [[u8; 3]; 4] {
        self.colour_clock_packed(display).map(unpack)
    }

    /// The colours, `0xRRGGBB`, of the four hires pixels of one colour clock (a lores pixel is drawn twice). `display` says per pixel whether
    /// the beam is inside the display window; outside it the border (background) colour shows.
    #[inline]
    pub fn colour_clock_packed(&mut self, display: [bool; 4]) -> [u32; 4] {
        let hires = self.hires();
        let p0 = self.px / 2;
        // Nothing is shifting out and nothing is waiting (the border, or a line with no bitplane DMA): the four pixels are background.
        let idx = if self.pending.is_empty() && self.active == [false; 8] {
            self.px += 4;
            0
        } else {
            self.next_pixel_indices(hires)
        };
        let (sp, shift) = self.sprite_pixels(p0, &display);
        let sprites =
            sp[0] != SpriteSample::default() || sp[1] != SpriteSample::default() || shift == 0;
        if sprites || self.dual() {
            self.collide((&sp, shift), u64::from(idx), &display);
        }
        #[cfg(feature = "debug")]
        let (idx, sp, sprites) = self.without_hidden(u64::from(idx), sp, sprites);
        #[cfg(feature = "debug")]
        let idx = idx as u32;
        let at = |i: usize| (idx >> (8 * i) & 255) as usize;
        let border = self.colors[0] & 0xFF_FFFF;
        if !sprites && display == [false; 4] {
            return [border; 4];
        }
        let ehb = self.planes() == 6 && !(self.aga && self.bplcon2 & 0x200 != 0);
        if !self.ham_mode() && !self.dual() && !ehb {
            // Each index is a palette entry (with BPLAM and all eight bits on the AGA chip), and a sprite covers it by PF2P (`compose`).
            let (flip, mask) = if self.aga {
                (usize::from(self.bplcon4 >> 8), 255)
            } else {
                (0, 31)
            };
            let mut out = [0; 4];
            for (i, o) in out.iter_mut().enumerate() {
                *o = if display[i] {
                    self.colors[(at(i) ^ flip) & mask] & 0xFF_FFFF
                } else {
                    border
                };
            }
            if sprites {
                let pf1p = ((self.bplcon2 >> 3) & 7).min(4) as u8;
                for (i, o) in out.iter_mut().enumerate() {
                    if let Some((reg, group)) = sp[i >> shift].front
                        && (!display[i] || at(i) == 0 || group < pf1p)
                    {
                        *o = self.colors[usize::from(reg)] & 0xFF_FFFF;
                    }
                }
            }
            return out;
        }
        let mut out = [0; 4];
        // Without hold-and-modify a pixel's colour depends only on its index, the sprite in front and whether it is in the window, so
        // a neighbour that has all three the same (a lores pixel is drawn twice, a flat area is many) is not worked out again.
        let pure = !self.ham_mode();
        for i in 0..4 {
            if pure
                && i > 0
                && display[i] == display[i - 1]
                && at(i) == at(i - 1)
                && sp[i >> shift].front == sp[(i - 1) >> shift].front
            {
                out[i] = out[i - 1];
                continue;
            }
            let pf = if display[i] { at(i) } else { 0 };
            out[i] = pack(self.compose(pf, sp[i >> shift].front, display[i]));
        }
        out
    }

    /// The eight super-hires pixels of one colour clock. The ECS Denise takes them in pairs (first pixel's two planes, plus four times
    /// the second's) to pick one of colours 0-15, whose high two bits of each gun colour the first pixel and low two the second; the AGA
    /// Lisa looks each pixel up like any other (fact V14). Sprites are drawn in their ordinary colours.
    pub fn colour_clock_shres(&mut self, display: [bool; 8]) -> [[u8; 3]; 8] {
        let p0 = self.px / 4;
        let mut all = 0;
        if self.pending.is_empty() && !self.active.iter().any(|a| *a) {
            self.px += 8;
        } else {
            all = u64::from(self.next_pixel_indices(true));
            all |= u64::from(self.next_pixel_indices(true)) << 32;
        }
        let (sp, shift) = self.sprite_pixels(p0, &display);
        self.collide((&sp, shift), all, &display);
        #[cfg(feature = "debug")]
        let (all, sp, _) = self.without_hidden(all, sp, true);
        let idx = all.to_le_bytes().map(usize::from);
        let mut out = [[0u8; 3]; 8];
        if self.aga {
            for i in 0..8 {
                let pf = if display[i] { idx[i] } else { 0 };
                out[i] = self.compose(pf, sp[i >> shift].front, display[i]);
            }
            return out;
        }
        let pf1p = ((self.bplcon2 >> 3) & 7).min(4) as u8;
        for i in 0..4 {
            let at = 2 * i;
            let (a, b) = (idx[at] & 3, idx[at + 1] & 3);
            let pair = self.rgb(a | b << 2);
            for (n, shift) in [(at, 6), (at + 1, 4)] {
                out[n] = if display[n] {
                    pair.map(|v| ((v >> shift) & 3) * 0x55)
                } else {
                    self.rgb(0)
                };
                if let Some((reg, group)) = sp[n >> shift].front
                    && (!display[n] || a | b == 0 || group < pf1p)
                {
                    out[n] = self.rgb(usize::from(reg));
                }
            }
        }
        out
    }

    /// `colour_clock` as it was before pixels reused a neighbour's colour: the test's yardstick.
    #[cfg(test)]
    fn colour_clock_reference(&mut self, display: [bool; 4]) -> [[u8; 3]; 4] {
        let hires = self.hires();
        let p0 = self.px / 2;
        let idx = [
            self.next_pixel_index_reference(hires),
            self.next_pixel_index_reference(hires),
            self.next_pixel_index_reference(hires),
            self.next_pixel_index_reference(hires),
        ];
        let mut sp: [SpriteSample; 2] = if self.sprites_enabled {
            [self.sprites.sample(p0), self.sprites.sample(p0 + 1)]
        } else {
            [SpriteSample::default(); 2]
        };
        if self.clip_sprites && !(self.bplcon0 & 1 != 0 && self.bplcon3 & 2 != 0) {
            for k in 0..2 {
                if !display[2 * k] {
                    sp[k] = SpriteSample::default();
                }
            }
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

/// Where a hires group starts, in hires pixels after four times its colour clock (fact V1; fitted against the reference).
const HIRES_START: i32 = 6;

/// The hires pixel a wide fetch with no scroll starts on, modulo its width (fact A13).
const WIDE_ORIGIN: i32 = 2;
/// Hires pixels a BPLCON1 scroll unit moves a hires plane (fact V1).
const HIRES_SCROLL_UNIT: i32 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_pixels_at_once_give_four_single_pixels_over_random_groups() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..600 {
            let mut a = Denise::new();
            a.set_aga(case % 3 == 0);
            let hires = case % 2 == 0;
            a.write_bplcon0(
                if hires { 0x8000 } else { 0 }
                    | (((next() % 7) as u16) << 12)
                    | if a.aga && next() % 2 == 0 { 0x10 } else { 0 },
            );
            a.write_bplcon1(next() as u16);
            a.start_line();
            let mut b = a.clone();
            for cc in 0..40u16 {
                if next() % 3 != 0 {
                    let n = [1usize, 2, 4][(next() % 3) as usize];
                    for plane in 0..8u8 {
                        let words: Vec<u16> = (0..n).map(|_| next() as u16).collect();
                        a.feed_bitplane_words(plane, &words);
                        b.feed_bitplane_words(plane, &words);
                    }
                    a.group_complete(cc);
                    b.group_complete(cc);
                }
                if case >= 200 && next() % 8 == 0 {
                    // a change of resolution in the middle of the data
                    let v = next() as u16 & 0xF010;
                    a.write_bplcon0(v);
                    b.write_bplcon0(v);
                }
                let h = a.hires();
                let fast = a.next_pixel_indices(h).to_le_bytes().map(usize::from);
                let slow = [
                    b.next_pixel_index_reference(h),
                    b.next_pixel_index_reference(h),
                    b.next_pixel_index_reference(h),
                    b.next_pixel_index_reference(h),
                ];
                assert_eq!(fast, slow, "case {case} colour clock {cc}");
                assert_eq!((a.px, a.active, a.started), (b.px, b.active, b.started));
                assert_eq!(a.pending.len(), b.pending.len());
            }
        }
    }

    #[test]
    fn colour_clock_equals_the_version_without_colour_reuse_in_every_mode() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..400 {
            let mut a = Denise::new();
            a.set_aga(case % 4 == 0);
            let bplcon0 = (next() as u16 & 0x8E00) | (((next() % 7) as u16) << 12);
            a.write_bplcon0(bplcon0);
            a.write_bplcon1(next() as u16);
            a.write_bplcon2(next() as u16 & 0x7F);
            for c in 0..32 {
                a.write_color(c, next() as u16 & 0xFFF);
            }
            a.write_clxcon(next() as u16);
            a.start_line();
            let mut b = a.clone();
            for cc in 0..30u16 {
                if next() % 3 != 0 {
                    for plane in 0..6u8 {
                        let w = [next() as u16, next() as u16];
                        let w = if next() % 2 == 0 { [w[0]; 2] } else { w };
                        a.feed_bitplane_words(plane, &w[..1]);
                        b.feed_bitplane_words(plane, &w[..1]);
                    }
                    a.group_complete(cc);
                    b.group_complete(cc);
                }
                if next() % 6 == 0 {
                    // a sprite register in the middle of the line, most often one near the beam (whole lores pixels only: the old code
                    // knew no finer ones)
                    let (n, k) = ((next() % 8) as usize, (next() % 4) as usize);
                    let v = match k {
                        0 => (cc + next() as u16 % 16) | (next() as u16 & 0xFF00),
                        1 => next() as u16 & !0x18,
                        _ => next() as u16,
                    };
                    a.write_sprite(n, k, v);
                    b.write_sprite(n, k, v);
                }
                let display = [
                    next() % 5 != 0,
                    next() % 5 != 0,
                    next() % 5 != 0,
                    next() % 5 != 0,
                ];
                assert_eq!(
                    a.colour_clock(display),
                    b.colour_clock_reference(display),
                    "case {case} clock {cc}"
                );
            }
            assert_eq!(a.read_clxdat(), b.read_clxdat(), "case {case}");
        }
    }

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

#[cfg(test)]
mod validate_tests {
    use super::Denise;

    #[test]
    fn restored_word_counts_must_be_one_two_or_four() {
        let mut d = Denise::new();
        d.set_aga(true);
        assert!(d.validate().is_ok());
        d.latch_n = 3;
        assert!(d.validate().is_err());
        d.latch_n = 4;
        d.shift_n[5] = 0;
        assert!(d.validate().is_err());
        d.shift_n[5] = 2;
        assert!(d.validate().is_ok());
    }
}
