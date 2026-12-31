//! The picture: two layers of 8x8 tiles whose pens can lie above or below the sprites, and the sprites (facts I20-I29).
//! Lines are drawn with the registers as they stand at a raster interrupt, or at the vertical blank; they are kept as
//! colour numbers and get the colours of the blank.

use std::sync::Arc;

use crate::bus::{SPRITE_WORDS, VideoRam};
use crate::config::{Config, Family, Shift};

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 256;
/// The first dot seen of the 512 of a line.
const LEFT: i32 = 64;
/// The number of tile colours comes after that of the sprites.
const TILES: u16 = 0x100;
/// The colour of a picture that is switched off.
const BLACK: u16 = 0x200;

/// The graphics ROMs, a byte for each pen.
struct Gfx {
    tiles: [Vec<u8>; 2],
    sprites: Vec<u8>,
    sprites2: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct Video {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
    family: Family,
    shifts: [Shift; 2],
    vertical: bool,
    gfx: Arc<Gfx>,
    /// Colour numbers of the lines drawn so far.
    pens: Vec<u16>,
    drawn: usize,
    /// `0x00RRGGBB`.
    frame: Vec<u32>,
}

/// A line of a layer: of each dot the pen in bits 0-3 and the colour in 4-7, and how it lies to the other layer and the
/// sprites.
struct Dots {
    look: [u8; WIDTH],
    /// Bit 4: the dot lies above the sprites. Bit 5: it does, but not above the other layer.
    place: [u8; WIDTH],
}
/// Times a byte: that byte eight times over.
const EACH: u64 = 0x0101_0101_0101_0101;
/// The pens of eight dots.
const PENS: u64 = 0xF * EACH;

/// Unpacks a ROM of four bit planes, one after the other with the first one highest, into tiles of `bytes` bytes a
/// plane. The 16 dots of a sprite's line are two bytes, half a sprite apart.
fn unpack(rom: &[u8], size: usize) -> Vec<u8> {
    let plane = rom.len() / 4;
    let bytes = size * size / 8;
    let mut pens = Vec::with_capacity(plane * 8);
    for tile in 0..plane / bytes {
        for (y, column) in (0..size).flat_map(|y| (0..size / 8).map(move |column| (y, column))) {
            let at = tile * bytes + column * size + y;
            let dots = (0..4).fold(0, |dots, n| {
                dots | SPREAD[usize::from(rom[n * plane + at])] << n
            });
            pens.extend_from_slice(&dots.to_le_bytes());
        }
    }
    pens
}

/// The bits of a byte in bytes of their own, bit 7 first.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 * 8 {
        table[n / 8] |= ((n as u64 / 8) >> (7 - n % 8) & 1) << (n % 8 * 8);
        n += 1;
    }
    table
};

impl Video {
    /// Whether a debugger keeps this layer out of the picture.
    #[inline]
    fn hides(&self, layer: u32) -> bool {
        #[cfg(feature = "debug")]
        return self.hidden_layers >> layer & 1 != 0;
        #[cfg(not(feature = "debug"))]
        {
            let _ = layer;
            false
        }
    }

    pub(crate) fn new(
        config: &Config,
        tiles: [&[u8]; 2],
        sprites: &[u8],
        sprites2: &[u8],
    ) -> Video {
        Video {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            family: config.family,
            shifts: config.shifts,
            vertical: config.vertical,
            gfx: Arc::new(Gfx {
                tiles: tiles.map(|rom| unpack(rom, 8)),
                sprites: unpack(sprites, 16),
                sprites2: unpack(sprites2, 16),
            }),
            pens: vec![BLACK; WIDTH * HEIGHT],
            drawn: 0,
            frame: vec![0; WIDTH * HEIGHT],
        }
    }

    pub(crate) fn vertical(&self) -> bool {
        self.vertical
    }

    /// Draws the lines above `end` that are not drawn yet, as the board is now.
    pub(crate) fn draw_to(&mut self, end: usize, ram: &VideoRam) {
        let first = self.drawn;
        let end = end.min(HEIGHT);
        if first >= end {
            return;
        }
        self.drawn = end;
        let mut pens = std::mem::take(&mut self.pens);
        let band = &mut pens[first * WIDTH..end * WIDTH];
        if ram.off {
            band.fill(BLACK);
        } else {
            // a dot that covers the sprites is marked until they are drawn
            let (lines, _) = band.as_chunks_mut::<WIDTH>();
            for (y, line) in (first..).zip(lines) {
                self.draw_tiles(y as i32, ram, line);
            }
            if self.family == Family::M82 && !self.hides(0) {
                self.draw_sprites(first, band, ram, &ram.sprites2, &self.gfx.sprites2);
            }
            if !self.hides(0) {
                self.draw_sprites(first, band, ram, &ram.shown, &self.gfx.sprites);
            }
            for pen in band {
                *pen &= !HIDES;
            }
        }
        self.pens = pens;
    }

    /// Ends the picture: the colours are those of now.
    pub(crate) fn finish(&mut self, ram: &VideoRam) {
        self.draw_to(HEIGHT, ram);
        self.drawn = 0;
        let mut colours = [0; BLACK as usize + 1];
        for (n, colour) in colours.iter_mut().enumerate().take(usize::from(BLACK)) {
            let palette = &ram.palettes[n >> 8];
            *colour = [0, 0x200, 0x400].iter().fold(0, |rgb, part| {
                let level = u32::from(palette[part + n % 0x100] & 0x1F);
                rgb << 8 | level << 3 | level >> 2
            });
        }
        for (dot, &pen) in self.frame.iter_mut().zip(&self.pens) {
            *dot = colours[usize::from(pen)];
        }
    }

    /// One line of both layers.
    fn draw_tiles(&self, y: i32, ram: &VideoRam, line: &mut [u16; WIDTH]) {
        let [front, back] = [0, 1].map(|layer| self.layer(layer, y, ram));
        let words = |dots: &[u8; WIDTH]| -> [u64; WIDTH / 8] {
            std::array::from_fn(|n| u64::from_le_bytes(dots.as_chunks().0[n]))
        };
        let mut front = [words(&front.look), words(&front.place)];
        let mut back = [words(&back.look), words(&back.place)];
        if self.hides(1) {
            front = [[0; WIDTH / 8]; 2];
        }
        if self.hides(2) {
            back = [[0; WIDTH / 8]; 2];
        }
        for (n, out) in line.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            *out = mix(front.map(|words| words[n]), back.map(|words| words[n]));
        }
    }

    /// The dots of a layer in line `y`.
    fn layer(&self, layer: usize, y: i32, ram: &VideoRam) -> Dots {
        let shift = self.shifts[layer];
        let flipped = usize::from(ram.flip);
        let m82_back = self.family == Family::M82 && layer == 1;
        let wide = m82_back && ram.wide & 0x40 != 0;
        let mut scroll_x = i32::from(ram.scroll_x[layer]);
        if m82_back && ram.scrolls_by_line {
            let row = if ram.flip { 383 - y } else { y + 128 };
            scroll_x = i32::from(ram.line_scroll[row as usize % SPRITE_WORDS]);
        }
        // the map's dot at the left end of the line, or with the screen flipped at the right end, and its line
        let screen_y = if ram.flip { HEIGHT as i32 - 1 - y } else { y };
        let map_y = (screen_y - shift.y[flipped] + i32::from(ram.scroll_y[layer])) as usize % 0x200;
        let first = if ram.flip {
            511 - (LEFT + WIDTH as i32 - 1)
        } else {
            LEFT
        };
        // the wide map's place is 2 dots and half a small map from the other's
        let to_wide = if wide { 2 + 256 } else { 0 };
        let mut map_x = (first - shift.x[flipped] + scroll_x + to_wide) as usize;

        let map = &ram.maps[layer];
        let pens = &self.gfx.tiles[if self.gfx.tiles[1].is_empty() {
            0
        } else {
            layer
        }];
        let rows = pens.as_chunks::<8>().0;
        let tiles = rows.len() / 8;
        let old_format = matches!(self.family, Family::M72 | Family::M81);
        // whole tiles, the first of which begins up to 7 dots before the line
        let mut look_of = [0; WIDTH + 8];
        let mut place_of = [0; WIDTH + 8];
        let before = map_x % 8;
        let tiles_of = look_of.as_chunks_mut::<8>().0.iter_mut();
        for (out_look, out_place) in tiles_of.zip(place_of.as_chunks_mut::<8>().0) {
            let (columns, width) = if wide { (128, 256) } else { (64, 64) };
            let at = 2 * (map_y / 8 * width + ((map_x / 8) & (columns - 1)));
            let (name, look) = (map[at], map[at + 1]);
            let (code, flip_x, flip_y, group) = if old_format {
                (name & 0x3FFF, name >> 14 & 1, name >> 15, look >> 6 & 3)
            } else {
                (name, look >> 5 & 1, look >> 6 & 1, look >> 7 & 3)
            };
            // a division costs more than the tile, and few games name tiles their ROMs do not have
            let mut code = usize::from(code);
            if code >= tiles {
                code %= tiles;
            }
            let row = code * 8 + ((map_y % 8) ^ (usize::from(flip_y) * 7));
            let tile = &rows[row];
            let low = layer == 1 && group == 2 && self.family != Family::M82;
            let [dots, place] = tile_line(tile, look & 0xF, flip_x != 0, group, low);
            *out_look = dots.to_le_bytes();
            *out_place = place.to_le_bytes();
            map_x = map_x.wrapping_add(8);
        }
        let line = |of: &[u8; WIDTH + 8]| {
            let mut line = [0; WIDTH];
            line.copy_from_slice(&of[before..][..WIDTH]);
            if ram.flip {
                line.reverse();
            }
            line
        };
        Dots {
            look: line(&look_of),
            place: line(&place_of),
        }
    }

    /// Draws a list of sprites, the last one on top, into the lines from `first` on, where no tile hides them.
    fn draw_sprites(
        &self,
        first: usize,
        band: &mut [u16],
        ram: &VideoRam,
        list: &[u16],
        pens: &[u8],
    ) {
        let second_set = std::ptr::eq(list, ram.sprites2.as_slice());
        let count = pens.len() / 256;
        let end = first + band.len() / WIDTH;
        let mut at = 0;
        while let Some(&[place_y, code, look, place_x]) =
            list.get(at..).and_then(|l| l.first_chunk())
        {
            // a sprite of the second set is one column wide and one entry long whatever it says
            let columns = if second_set { 1 } else { 1 << (look >> 14) };
            let rows = 1 << (look >> 12 & 3);
            at += 4 * columns;
            let (mut flip_x, mut flip_y) = (look & 0x800 != 0, look & 0x400 != 0);
            let (wide, high) = (16 * columns as i32, 16 * rows as i32);
            let mut left = i32::from(place_x & 0x3FF) - 256;
            let mut top = 384 - i32::from(place_y & 0x1FF) - high;
            if ram.flip {
                left = 512 - wide - left;
                top = if second_set { 256 } else { 284 } - high - top;
                flip_x = !flip_x;
                flip_y = !flip_y;
            }
            left -= LEFT;
            if left >= WIDTH as i32 || left + wide <= 0 {
                continue;
            }
            let colour = (look & 0xF) << 4;
            for y in top.max(first as i32)..(top + high).min(end as i32) {
                let mut row = (y - top) as usize;
                if flip_y {
                    row = 16 * rows - 1 - row;
                }
                let line = &mut band[(y as usize - first) * WIDTH..][..WIDTH];
                for column in 0..columns {
                    let from = if flip_x { columns - 1 - column } else { column };
                    let tile = (usize::from(code) + 8 * from + row / 16) % count;
                    let dots = &rows_of(pens)[tile * 16 + row % 16];
                    let start = left + 16 * column as i32;
                    let inside = usize::try_from(start).ok();
                    if let Some(line) = inside.and_then(|x| line[x.min(WIDTH)..].first_chunk_mut())
                    {
                        draw_dots(line, dots, flip_x, colour);
                        continue;
                    }
                    for (n, x) in (start..start + 16).enumerate() {
                        let pen = dots[if flip_x { 15 - n } else { n }];
                        if pen != 0
                            && let Some(dot) = usize::try_from(x).ok().and_then(|x| line.get_mut(x))
                            && *dot & HIDES == 0
                        {
                            *dot = colour | u16::from(pen);
                        }
                    }
                }
            }
        }
    }

    /// The last picture, turned upright: size and RGB bytes.
    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        let mut bytes = vec![0; WIDTH * HEIGHT * 3];
        let out = bytes.as_chunks_mut::<3>().0;
        let rgb = |dot: u32| {
            let [_, r, g, b] = dot.to_be_bytes();
            [r, g, b]
        };
        if !self.vertical {
            for (out, &dot) in out.iter_mut().zip(&self.frame) {
                *out = rgb(dot);
            }
            return (WIDTH as u32, HEIGHT as u32, bytes);
        }
        // a quarter turn to the left: the right edge of the raster is the top of the picture
        // 16 lines at a time, which stay in the cache together
        let lines = self.frame.as_chunks::<WIDTH>().0.as_chunks::<16>().0;
        for (block, lines) in lines.iter().enumerate() {
            for (row, x) in out
                .as_chunks_mut::<HEIGHT>()
                .0
                .iter_mut()
                .zip((0..WIDTH).rev())
            {
                for (dot, line) in row[block * 16..].iter_mut().zip(lines) {
                    *dot = rgb(line[x]);
                }
            }
        }
        (HEIGHT as u32, WIDTH as u32, bytes)
    }
}

/// A line of a tile, eight dots at a time, a byte each: what [`Dots`] holds of them. The dots of its group that lie above
/// the sprites lie below the other layer if `low`.
fn tile_line(tile: &[u8; 8], colour: u16, flip_x: bool, group: u16, low: bool) -> [u64; 2] {
    let mut dots = u64::from_le_bytes(*tile);
    if flip_x {
        dots = dots.swap_bytes();
    }
    // what carries a pen above the sprites into bit 4: none, the upper eight, all but pen 0
    let mut place = (dots + [0, 8, 15, 15][usize::from(group)] * EACH) & (0x10 * EACH);
    if low {
        place |= place << 1;
    }
    [dots | (u64::from(colour) * (0x10 * EACH)), place]
}

/// Eight dots of both layers together, each given as [`Dots`] has them: the colour numbers, with [`HIDES`].
fn mix([front, front_place]: [u64; 2], [back, back_place]: [u64; 2]) -> [u16; 8] {
    // these have bit 0 of each byte
    let front_high = front_place >> 4 & EACH;
    let back_high = back_place >> 4 & EACH;
    let back_wins = back_high & !(back_place >> 5);
    let front_drawn = ((front & PENS) + PENS) >> 4 & EACH;
    let in_front = (front_high | front_drawn & !back_wins) * 0xFF;
    let shown = (front & in_front | back & !in_front).to_le_bytes();
    let high = (front_high | back_high).to_le_bytes();
    std::array::from_fn(|n| TILES | u16::from(shown[n]) | u16::from(high[n]) << 15)
}

/// A sprite ROM's lines of 16 dots.
fn rows_of(pens: &[u8]) -> &[[u8; 16]] {
    pens.as_chunks().0
}

/// Sixteen dots of a sprite, where no tile hides them.
fn draw_dots(line: &mut [u16; 16], dots: &[u8; 16], flip_x: bool, colour: u16) {
    let mut dots = *dots;
    if flip_x {
        dots.reverse();
    }
    for (dot, pen) in line.iter_mut().zip(dots) {
        let shown = (pen != 0) & (*dot & HIDES == 0);
        *dot = if shown { colour | u16::from(pen) } else { *dot };
    }
}

/// On a dot of a line being drawn: sprites are hidden here.
const HIDES: u16 = 0x8000;

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule of [`tile_line`] and [`mix`] for one dot.
    fn dot(front: (u8, u16, u16), back: (u8, u16, u16), low: bool) -> u16 {
        let above = |(pen, _, group): (u8, u16, u16)| pen >= [16, 8, 1, 1][usize::from(group)];
        let layer = if above(front) {
            front
        } else if above(back) && !low {
            back
        } else if front.0 != 0 {
            front
        } else {
            back
        };
        let hides = if above(front) || above(back) {
            HIDES
        } else {
            0
        };
        TILES | layer.1 << 4 | u16::from(layer.0) | hides
    }

    #[test]
    fn a_rom_is_unpacked_plane_by_plane_and_half_sprite_by_half_sprite() {
        // one sprite: 32 bytes a plane; the dot at 9, 2 is bit 6 of byte 16 + 2
        let mut rom = vec![0; 128];
        rom[18] = 0x40;
        rom[2 * 32 + 18] = 0x40;
        rom[3 * 32] = 0x80;
        let pens = unpack(&rom, 16);
        assert_eq!(pens.len(), 256);
        assert_eq!((pens[2 * 16 + 9], pens[0]), (0b0101, 0b1000));
        assert_eq!(pens.iter().filter(|&&pen| pen != 0).count(), 2);
    }

    #[test]
    fn eight_dots_at_a_time_are_what_each_dot_is_on_its_own() {
        // a different pen pair at each place, over all pairs, groups and flips
        for n in 0..256u32 * 16 * 8 {
            let tile = |step: u32| std::array::from_fn(|x| (n / step + x as u32 * 7) as u8 & 0xF);
            let (front, back): ([u8; 8], [u8; 8]) = (tile(1), tile(16));
            let (front_group, back_group) = ((n >> 8 & 3) as u16, (n >> 10 & 3) as u16);
            let (flip, low) = (n >> 12 & 1 != 0, n >> 13 & 1 != 0);
            let mixed = mix(
                tile_line(&front, 5, flip, front_group, false),
                tile_line(&back, 9, false, back_group, low),
            );
            for (x, mixed) in mixed.into_iter().enumerate() {
                let pen = front[if flip { 7 - x } else { x }];
                let want = dot((pen, 5, front_group), (back[x], 9, back_group), low);
                assert_eq!(mixed, want, "{n} {x}");
            }
        }
    }

    #[test]
    fn sixteen_dots_of_a_sprite_are_what_each_dot_is_on_its_own() {
        let dots: [u8; 16] = std::array::from_fn(|x| (x as u8 * 5 + 3) % 16);
        let line: [u16; 16] = std::array::from_fn(|x| if x % 3 == 0 { HIDES | 7 } else { 0x142 });
        for flip in [false, true] {
            let mut out = line;
            draw_dots(&mut out, &dots, flip, 0x60);
            for x in 0..16 {
                let pen = dots[if flip { 15 - x } else { x }];
                let hidden = pen == 0 || x % 3 == 0;
                assert_eq!(
                    out[x],
                    if hidden {
                        line[x]
                    } else {
                        0x60 | u16::from(pen)
                    }
                );
            }
        }
    }
}
