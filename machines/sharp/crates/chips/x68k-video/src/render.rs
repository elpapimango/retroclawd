//! One line of the picture: text, graphics, sprites and backgrounds, and how the video controller puts them together.

use super::{MAX_HEIGHT, MAX_WIDTH, Scan, Video, reg};

/// A layer's pixel: 0 is transparent, else `OPAQUE` and the colour word.
const OPAQUE: u32 = 0x1_0000;
/// Marks a graphics pixel the special priority or translucency function picked.
const CHOSEN: u32 = 0x2_0000;

/// The layers of the line being drawn. Working memory only.
#[derive(Clone, Debug)]
pub(super) struct Rows {
    text: Vec<u32>,
    graphic: Vec<u32>,
    /// The second graphics page behind the first, for translucency.
    behind: Vec<u32>,
    sprite: Vec<u32>,
    codes: Vec<u8>,
    /// The colour code and the priority of the sprites' dots.
    sprites: Vec<(u8, u8)>,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            text: vec![0; MAX_WIDTH],
            graphic: vec![0; MAX_WIDTH],
            behind: vec![0; MAX_WIDTH],
            sprite: vec![0; MAX_WIDTH],
            codes: vec![0; MAX_WIDTH],
            sprites: vec![(0, 0); MAX_WIDTH],
        }
    }
}

/// A byte of one plane spread over eight nibbles, the leftmost pixel in the top one.
const SPREAD: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut bit = 0;
        while bit < 8 {
            t[i] |= ((i as u32 >> bit) & 1) << (4 * bit);
            bit += 1;
        }
        i += 1;
    }
    t
};

/// The mean of two colour words, each component by itself.
fn mix(a: u32, b: u32) -> u32 {
    ((a & 0xF7BC) + (b & 0xF7BC)) >> 1 | a & b & 1
}

impl Video {
    /// Draws raster line `line` of the display period (0 is the first).
    pub fn render_line(&mut self, line: usize) {
        let scan = self.scan();
        let (y, out) = match scan {
            Scan::Single => (line, line),
            Scan::Double => (line / 2, line),
            Scan::Interlaced => (
                2 * line + usize::from(self.field),
                2 * line + usize::from(self.field),
            ),
        };
        if out >= MAX_HEIGHT {
            return;
        }
        let width = self.width();
        let on = self.control[2];
        let mut rows = std::mem::take(&mut self.rows);
        let text = on & 0x20 != 0 && !self.hides(0);
        let graphic = on & 0x1F != 0 && !self.hides(1);
        // no sprites in the 768-dot modes (fact S5)
        let sprite = on & 0x40 != 0 && self.bg[4] & 0x200 != 0 && self.crtc[reg::MODE] & 2 == 0;
        if text {
            self.text_row(y, &mut rows.text[..width]);
        }
        if graphic {
            self.graphic_row(y, width, &mut rows);
        }
        if sprite {
            self.sprite_row(line, y, width, &mut rows);
        }
        let row = &mut self.frame[out * MAX_WIDTH..out * MAX_WIDTH + width];
        let backdrop = if on & 0x60 != 0 {
            u32::from(self.palette[256])
        } else {
            0
        };
        // the layers from front to back: priority 0 is in front (fact V9)
        let prio = self.control[1];
        let mut order = [
            (prio >> 12 & 3, 0u8, sprite),
            (prio >> 10 & 3, 1, text),
            (prio >> 8 & 3, 2, graphic),
        ];
        order.sort_by_key(|o| (o.0, o.1));
        let special = graphic && on & 0x1000 != 0;
        let layer = |which: u8, x: usize| match which {
            0 => rows.sprite[x],
            1 => rows.text[x],
            _ => rows.graphic[x],
        };
        let shown: Vec<u8> = order.iter().filter(|o| o.2).map(|o| o.1).collect();
        if special {
            for (x, dot) in row.iter_mut().enumerate() {
                let g = rows.graphic[x];
                let mut v = shown
                    .iter()
                    .map(|&w| layer(w, x))
                    .find(|&v| v != 0)
                    .unwrap_or(OPAQUE | backdrop);
                if g & CHOSEN != 0 {
                    if on & 0x0800 == 0 {
                        v = g;
                    } else {
                        // translucent: the page mixes with the next page or with what text and sprites show (fact V12)
                        let other = shown
                            .iter()
                            .filter(|&&w| w != 2)
                            .map(|&w| layer(w, x))
                            .find(|&v| v != 0);
                        let over = rows.behind[x];
                        if on & 0x0100 != 0 {
                            v = OPAQUE
                                | mix(g & 0xFFFF, other.unwrap_or(OPAQUE | backdrop) & 0xFFFF);
                        } else if on & 0x0200 != 0 && v == g && over != 0 {
                            v = OPAQUE | mix(g & 0xFFFF, over & 0xFFFF);
                        }
                    }
                }
                *dot = v as u16;
            }
        } else {
            row.fill(backdrop as u16);
            for &which in shown.iter().rev() {
                let from = match which {
                    0 => &rows.sprite,
                    1 => &rows.text,
                    _ => &rows.graphic,
                };
                for (dot, &v) in row.iter_mut().zip(from) {
                    if v != 0 {
                        *dot = v as u16;
                    }
                }
            }
        }
        self.rows = rows;
        if self.clearing {
            self.clear_row(y, width);
        }
    }

    fn text_row(&self, y: usize, out: &mut [u32]) {
        let sx = usize::from(self.crtc[reg::TEXT_X]);
        let line = ((y + usize::from(self.crtc[reg::TEXT_Y])) & 1023) << 6;
        let mut colours = [0u32; 16];
        for (c, p) in colours.iter_mut().zip(&self.palette[256..272]).skip(1) {
            *c = OPAQUE | u32::from(*p);
        }
        let mut column = sx >> 3;
        let mut skip = sx & 7;
        let mut out = out.iter_mut();
        loop {
            let at = line | column >> 1 & 63;
            let shift = if column & 1 == 0 { 8 } else { 0 };
            let mut dots = 0;
            for plane in 0..4 {
                dots |= SPREAD[usize::from(self.tvram[plane << 16 | at] >> shift & 0xFF)] << plane;
            }
            for i in skip..8 {
                let Some(o) = out.next() else { return };
                *o = colours[(dots >> (28 - 4 * i) & 15) as usize];
            }
            skip = 0;
            column += 1;
        }
    }

    /// The scroll position of nibble plane `n`.
    fn scroll(&self, n: usize) -> (usize, usize) {
        let at = reg::GRAPHIC_X0 + 2 * n;
        (usize::from(self.crtc[at]), usize::from(self.crtc[at + 1]))
    }

    /// Bits `planes` (nibbles, in one group) of every dot of the line, put together from their own scroll positions.
    fn dots(&self, y: usize, planes: std::ops::Range<usize>, out: &mut [u16]) {
        let first = self.scroll(planes.start);
        let same = planes.clone().all(|n| self.scroll(n) == first);
        let groups = if same {
            vec![(first, planes.clone())]
        } else {
            planes.clone().map(|n| (self.scroll(n), n..n + 1)).collect()
        };
        out.fill(0);
        for ((sx, sy), group) in groups {
            let row = ((y + sy) & 511) << 9;
            let mask = group.fold(0u16, |m, n| m | 0xF << (4 * n));
            for (x, o) in out.iter_mut().enumerate() {
                *o |= self.gvram[row | (x + sx) & 511] & mask;
            }
        }
        let shift = 4 * planes.start;
        if shift != 0 {
            out.iter_mut().for_each(|o| *o >>= shift);
        }
    }

    /// The colour of a dot in the 65536-colour mode: each half of the value goes through half of the palette's bytes (fact V8).
    fn direct_colour(&self, v: u16) -> u16 {
        let (hi, lo) = (usize::from(v >> 8), usize::from(v & 0xFF));
        let byte = |v: usize, odd: usize| {
            let w = self.palette[v >> 1 << 1 | odd];
            if v & 1 == 0 { w >> 8 } else { w & 0xFF }
        };
        byte(hi, 1) << 8 | byte(lo, 0)
    }

    fn graphic_row(&self, y: usize, width: usize, rows: &mut Rows) {
        let on = self.control[2];
        let exon = on & 0x1000 != 0;
        let by_colour = on & 0x0400 == 0;
        rows.graphic[..width].fill(0);
        rows.behind[..width].fill(0);
        let mut dots = [0u16; MAX_WIDTH];
        let dots = &mut dots[..width];
        // the chosen area comes from the code's or the colour's lowest bit of the first page (fact V11)
        let pick = |code: u16, colour: u16| {
            let bit = if by_colour { colour } else { code };
            if exon && bit & 1 != 0 { CHOSEN } else { 0 }
        };
        if self.control[0] & 4 != 0 {
            // one page of 1024 x 1024 dots, 16 colours
            if on & 0x10 == 0 {
                return;
            }
            let (sx, sy) = self.scroll(0);
            let y = (y + sy) & 1023;
            for (x, o) in rows.graphic[..width].iter_mut().enumerate() {
                let x = (x + sx) & 1023;
                let page = x >> 9 | (y >> 9) << 1;
                let c = self.gvram[(y & 511) << 9 | x & 511] >> (4 * page) & 15;
                if c != 0 {
                    let p = self.palette[usize::from(c)];
                    *o = OPAQUE | u32::from(p) | pick(c, p);
                }
            }
            return;
        }
        let order = self.control[1];
        match self.control[0] & 3 {
            0 | 1 => {
                let (step, pages) = if self.control[0] & 3 == 0 {
                    (1, 4)
                } else {
                    (2, 2)
                };
                let mut first = true;
                for slot in 0..pages {
                    let page = usize::from(order >> (2 * slot * step) & 3) / step * step;
                    if on >> page & 1 == 0 {
                        continue;
                    }
                    self.dots(y, page..page + step, dots);
                    for (x, &c) in dots.iter().enumerate() {
                        // with the area in the code's lowest bit, code 1 is code 0 of the chosen area: clear (fact V11)
                        if c == 0 || first && exon && !by_colour && c == 1 {
                            continue;
                        }
                        let g = &mut rows.graphic[x];
                        if *g == 0 {
                            let p = self.palette[usize::from(c)];
                            *g = OPAQUE | u32::from(p);
                            if first {
                                let chosen = pick(c, p);
                                if chosen != 0 && !by_colour {
                                    // the bit that picks the area is not part of the colour
                                    *g = OPAQUE | u32::from(self.palette[usize::from(c & !1)]);
                                }
                                *g |= chosen;
                            }
                        } else if exon && rows.behind[x] == 0 {
                            rows.behind[x] = OPAQUE | u32::from(self.palette[usize::from(c)]);
                        }
                    }
                    first = false;
                }
            }
            _ => {
                if on & 0x0F == 0 {
                    return;
                }
                self.dots(y, 0..4, dots);
                for (o, &c) in rows.graphic[..width].iter_mut().zip(dots.iter()) {
                    if c != 0 {
                        let p = self.direct_colour(c);
                        *o = OPAQUE | u32::from(p) | pick(c, p);
                    }
                }
            }
        }
    }

    /// The fast clear wipes the part of the chosen planes that is on the screen.
    fn clear_row(&mut self, y: usize, width: usize) {
        for n in 0..4 {
            if self.crtc[reg::TEXT_ACCESS] >> n & 1 == 0 {
                continue;
            }
            let (sx, sy) = self.scroll(n);
            let row = ((y + sy) & 511) << 9;
            for x in 0..width.min(512) {
                self.gvram[row | (x + sx) & 511] &= !(0xF << (4 * n));
            }
        }
    }

    /// Sprites and backgrounds (facts S1-S6). `line` counts raster lines, `y` lines of memory.
    fn sprite_row(&self, line: usize, y: usize, width: usize, rows: &mut Rows) {
        let res = self.bg[8];
        let y = match (self.scan(), res & 0x0C != 0) {
            // the controller counts its own lines
            (Scan::Interlaced, _) => y,
            (_, false) if res & 0x10 != 0 => line / 2,
            _ => line,
        };
        let dx = 8 * (i32::from(self.bg[6] & 0x3F) - i32::from(self.crtc[reg::H_DISP_START]) - 4);
        let dy = i32::from(self.bg[7] & 0xFF) - i32::from(self.crtc[reg::V_DISP_START] & 0xFF);
        let y = y as i32 - dy;
        let wide = res & 3 != 0;
        let codes = &mut rows.codes[..width];
        codes.fill(0);
        let sprites = &mut rows.sprites[..width];
        sprites.fill((0, 0));
        let mut on_line = [(0u8, 0u16); 32];
        let mut count = 0;
        for (n, s) in self.sprites.as_chunks::<4>().0.iter().enumerate() {
            let row = y + 16 - i32::from(s[1]);
            if s[3] & 3 != 0 && (0..16).contains(&row) {
                if count == on_line.len() {
                    break;
                }
                on_line[count] = (n as u8, row as u16);
                count += 1;
            }
        }
        // the sprites meet each other first, the lower number in front; only the dot that wins has its priority compared with the
        // backgrounds' (fact S6)
        if !self.hides(2) {
            self.paint_sprites(&on_line[..count], dx, sprites);
        }
        let put = |level: u8, codes: &mut [u8]| {
            for (o, &(c, l)) in codes.iter_mut().zip(sprites.iter()) {
                if l == level {
                    *o = c;
                }
            }
        };
        let control = self.bg[4];
        put(1, codes);
        if control & 8 != 0 && !wide && !self.hides(4) {
            self.paint_background(y, control >> 4 & 3, self.bg[2], self.bg[3], dx, wide, codes);
        }
        put(2, codes);
        if control & 1 != 0 && !self.hides(3) {
            self.paint_background(y, control >> 1 & 3, self.bg[0], self.bg[1], dx, wide, codes);
        }
        put(3, codes);
        for (o, &c) in rows.sprite.iter_mut().zip(codes.iter()) {
            *o = if c == 0 {
                0
            } else {
                OPAQUE | u32::from(self.palette[256 + usize::from(c)])
            };
        }
    }

    /// The colour code and the priority of the sprites' dots of a line; priority 0 is no dot.
    fn paint_sprites(&self, on_line: &[(u8, u16)], dx: i32, out: &mut [(u8, u8)]) {
        for &(n, row) in on_line.iter().rev() {
            let s = &self.sprites[4 * usize::from(n)..][..4];
            let level = (s[3] & 3) as u8;
            let row = if s[2] & 0x8000 != 0 { 15 - row } else { row };
            let at = usize::from(s[2] & 0xFF) * 64 + 2 * usize::from(row);
            // the left half's rows come first, then the right half's
            let dots = [
                self.pcg[at],
                self.pcg[at + 1],
                self.pcg[at + 32],
                self.pcg[at + 33],
            ]
            .iter()
            .fold(0u64, |v, w| v << 16 | u64::from(*w));
            let block = (s[2] >> 4 & 0xF0) as u8;
            let left = i32::from(s[0]) - 16 + dx;
            for i in 0..16 {
                let x = left + i;
                let shift = if s[2] & 0x4000 != 0 {
                    4 * i
                } else {
                    60 - 4 * i
                };
                let c = (dots >> shift & 15) as u8;
                if c != 0
                    && let Some(o) = usize::try_from(x).ok().and_then(|x| out.get_mut(x))
                {
                    *o = (block | c, level);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // the registers of one background, passed as they are
    fn paint_background(
        &self,
        y: i32,
        map: u16,
        sx: u16,
        sy: u16,
        dx: i32,
        wide: bool,
        codes: &mut [u8],
    ) {
        let map = if map & 1 != 0 { 0x3000 } else { 0x2000 };
        let size = if wide { 16 } else { 8 };
        let area = 64 * size - 1;
        let y = (y + i32::from(sy)) & area;
        let mut x = (i32::from(sx) - dx) & area;
        let mut at = 0;
        while at < codes.len() {
            let tile = self.pcg[map + (((y / size) << 6) | (x / size)) as usize];
            let mut row = y % size;
            if tile & 0x8000 != 0 {
                row = size - 1 - row;
            }
            let n = usize::from(tile & 0xFF);
            let (dots, bits) = if wide {
                let p = n * 64 + 2 * row as usize;
                (
                    [
                        self.pcg[p],
                        self.pcg[p + 1],
                        self.pcg[p + 32],
                        self.pcg[p + 33],
                    ]
                    .iter()
                    .fold(0u64, |v, w| v << 16 | u64::from(*w)),
                    60,
                )
            } else {
                let p = n * 16 + 2 * row as usize;
                (
                    u64::from(self.pcg[p]) << 16 | u64::from(self.pcg[p + 1]),
                    28,
                )
            };
            let block = (tile >> 4 & 0xF0) as u8;
            for i in x % size..size {
                if at >= codes.len() {
                    break;
                }
                let shift = if tile & 0x4000 != 0 {
                    4 * i
                } else {
                    bits - 4 * i
                };
                let c = (dots >> shift & 15) as u8;
                if c != 0 {
                    codes[at] = block | c;
                }
                at += 1;
            }
            x = (x - x % size + size) & area;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u16 = 0xFFFF;

    /// 256 x 256 dots at 31 kHz, with a palette whose entry n is n.
    fn low() -> Video {
        let mut v = Video::new();
        for (n, r) in [45, 4, 6, 38, 567, 5, 40, 552].into_iter().enumerate() {
            v.write_crtc(n, r, ALL);
        }
        v.write_crtc(reg::MODE, 0x0010, ALL);
        for n in 0..512 {
            v.write_palette(n, n as u16, ALL);
        }
        v.write_control(1, 0x06E4, ALL); // sprites, then text, then graphics
        for (n, r) in [(6, 10), (7, 40), (8, 0x10), (4, 0x200)] {
            v.write_sprite(0x400 + n, r, ALL);
        }
        v
    }

    fn draw(v: &mut Video, line: usize) -> Vec<u16> {
        v.frame_start();
        v.render_line(line);
        v.frame_end();
        v.line(line).to_vec()
    }

    #[test]
    fn text_scrolls_and_its_code_0_shows_the_backdrop() {
        let mut v = low();
        v.write_control(2, 0x20, ALL);
        v.write_text(64, 0x8000, ALL);
        v.write_text(0x1_0000 + 64, 0x8000, ALL);
        v.write_crtc(reg::TEXT_Y, 1, ALL);
        assert_eq!(draw(&mut v, 1)[..2], [0x103, 0x100]);
        v.write_crtc(reg::TEXT_X, 1023, ALL);
        assert_eq!(draw(&mut v, 0)[..3], [0x100, 0x103, 0x100]);
        assert_eq!(v.size(), (256, 512));
    }

    #[test]
    fn graphics_pages_cover_each_other_in_their_order() {
        let mut v = low();
        v.write_control(2, 0x0F, ALL);
        v.write_graphic(0, 1, ALL);
        v.write_graphic(0x4_0000, 2, ALL);
        v.write_graphic(0x4_0001, 3, ALL);
        assert_eq!(draw(&mut v, 0)[..3], [1, 3, 0]);
        v.write_control(1, 0x06E1, ALL);
        assert_eq!(draw(&mut v, 0)[0], 2);
    }

    #[test]
    fn direct_colour_goes_through_both_byte_tables() {
        let mut v = low();
        v.write_crtc(reg::MODE, 0x0310, ALL);
        v.write_control(0, 3, ALL);
        v.write_control(2, 0x0F, ALL);
        // the palette that makes the value the colour, as the IPL loads it
        for n in 0..128u16 {
            let w = (2 * n) << 8 | (2 * n + 1);
            v.write_palette(2 * usize::from(n), w, ALL);
            v.write_palette(2 * usize::from(n) + 1, w, ALL);
        }
        v.write_graphic(0, 0x1235, ALL);
        assert_eq!(draw(&mut v, 0)[0], 0x1235);
    }

    #[test]
    fn a_sprite_stands_16_dots_off_and_goes_behind_a_background() {
        let mut v = low();
        v.write_control(2, 0x40, ALL);
        v.write_sprite(0x4000 + 64, 0x1234, ALL);
        for (i, w) in [16, 16, 0x0201, 3].into_iter().enumerate() {
            v.write_sprite(i, w, ALL);
        }
        assert_eq!(draw(&mut v, 0)[..5], [0x121, 0x122, 0x123, 0x124, 0x100]);
        v.write_sprite(2, 0x4201, ALL);
        assert_eq!(draw(&mut v, 0)[11..16], [0x100, 0x124, 0x123, 0x122, 0x121]);
        // background 0, map 0, a tile of block 3 whose first dot is 5
        v.write_sprite(0x4000 + 16 * 8, 0x5000, ALL);
        v.write_sprite(0x4000 + 0x2001, 0x0308, ALL);
        v.write_sprite(0x404, 0x201, ALL);
        v.write_sprite(2, 0x0201, ALL);
        v.write_sprite(0, 24, ALL);
        assert_eq!(draw(&mut v, 0)[8], 0x121);
        v.write_sprite(3, 2, ALL);
        assert_eq!(draw(&mut v, 0)[8..10], [0x135, 0x122]);
    }
}
