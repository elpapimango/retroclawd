//! The CPS-A and CPS-B picture: three scrolling tile layers and the sprites, in the order the layer control register
//! gives, with the layer below the sprites able to hide them pen by pen (facts C10-C19). A whole frame is drawn at
//! the vertical blank.

use std::sync::{Arc, Mutex};

use crate::bus::{Bus, OBJECTS, cps_a};
use crate::config::{Config, SCROLL1, SCROLL2, SCROLL3, SPRITES};

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 224;
/// The raster position of the picture's top left pixel (C2).
const LEFT: usize = 64;
const TOP: usize = 16;
const BACKGROUND: u16 = 0xBFF;
const TRANSPARENT: u8 = 15;
const NO_SPRITE: u16 = 0xFFFF;
/// A line of sprites covers every raster position a sprite can have (0-511) and the 16 pixels it can run past them.
const SPRITE_LINE: usize = 512 + 16;
/// Tiles in a row and in a column of a layer's map.
const TILES: usize = 64;
/// A drawn pixel of a layer: its colour in the low 11 bits, its tile's priority group (C19) from bit 12.
const COLOUR: u16 = 0x7FF;
const GROUP: u32 = 12;
/// Set in a drawn pixel that shows what is below it.
const CLEAR: u16 = 0x8000;
/// The attribute bits that change a tile's look: colours, flips and priority group.
const ATTR: u16 = 0x1FF;
/// No map entry reads like this: `ATTR` leaves its low half's upper bits 0.
const NOT_DRAWN: u32 = u32::MAX;

#[derive(Clone)]
pub(crate) struct Video {
    /// The graphics as pens, decoded once: the 8 pixels of every 4 bytes of the ROM, one to a byte of a word.
    gfx: Arc<Vec<u64>>,
    config: &'static Config,
    frame: Vec<u8>,
    /// The sprites of the whole frame, a line of `SPRITE_LINE` pens for every line of the picture.
    sprite_pens: Vec<u16>,
    /// Shared by copies of the board (run-ahead makes one a frame): each checks every tile it shows against its own video
    /// RAM first.
    maps: Arc<Mutex<[Map; 3]>>,
}

/// A tile layer's whole map, drawn. A tile is drawn again when its map entry is no longer the one it was drawn from,
/// so nothing has to say when video RAM, the map's address or a loaded state changes it.
struct Map {
    pixels: Vec<u16>,
    /// The entry each tile was drawn from: its code and, in the low half, `ATTR`.
    drawn: Vec<u32>,
}

/// One line being drawn.
struct Line {
    pens: [u16; WIDTH],
    /// The layer under the sprites, as its map has it; nothing until one is drawn there.
    under: Option<[u16; WIDTH]>,
    /// The pixels where it hides the sprite there; only those with a sprite are looked at.
    covers: [bool; WIDTH],
}

/// One of the three tile layers.
#[derive(Clone, Copy)]
struct Layer {
    kind: u8,
    /// Tile width and height.
    size: usize,
    /// The tile's size in 64 byte units, as a shift.
    shift: u32,
    /// The first colour of its palette.
    colours: u16,
}

const LAYERS: [Layer; 3] = [
    Layer {
        kind: SCROLL1,
        size: 8,
        shift: 0,
        colours: 0x200,
    },
    Layer {
        kind: SCROLL2,
        size: 16,
        shift: 1,
        colours: 0x400,
    },
    Layer {
        kind: SCROLL3,
        size: 32,
        shift: 3,
        colours: 0x600,
    },
];

/// Every byte's bits, the leftmost pixel first, one to a byte of the word.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut x = 0;
        while x < 8 {
            table[byte] |= ((byte as u64 >> (7 - x)) & 1) << (8 * x);
            x += 1;
        }
        byte += 1;
    }
    table
};
/// Eight transparent pens in one word.
const BLANK: u64 = TRANSPARENT as u64 * 0x0101_0101_0101_0101;

/// The pens of 8 pixels, one to a byte from the left, from 4 bytes holding one bit plane each; the last byte is the
/// top bit (C13).
fn pens(bytes: &[u8]) -> u64 {
    let plane = |n: usize| SPREAD[usize::from(bytes[n])] << n;
    plane(0) | plane(1) | plane(2) | plane(3)
}

/// The pens of the 8 pixels at a byte of the graphics, a multiple of 4; past the end they start again.
fn row_of(gfx: &[u64], from: usize) -> u64 {
    gfx[from / 4 % gfx.len()]
}

impl Video {
    pub(crate) fn new(gfx: &[u8], config: &'static Config) -> Video {
        let gfx = Arc::new(gfx.as_chunks::<4>().0.iter().map(|b| pens(b)).collect());
        Video {
            gfx,
            config,
            frame: vec![0; WIDTH * HEIGHT * 3],
            sprite_pens: vec![NO_SPRITE; SPRITE_LINE * HEIGHT],
            maps: Arc::new(Mutex::new(LAYERS.map(|layer| Map {
                pixels: vec![0; (TILES * layer.size).pow(2)],
                drawn: vec![NOT_DRAWN; TILES * TILES],
            }))),
        }
    }

    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        if !self.config.vertical {
            return (WIDTH as u32, HEIGHT as u32, self.frame.clone());
        }
        // a quarter turn to the left: the right edge of the raster is the top of the picture
        // built in the order of the turned picture, a column of the raster at a time
        let mut turned = Vec::with_capacity(self.frame.len());
        let (pixels, _) = self.frame.as_chunks::<3>();
        for x in (0..WIDTH).rev() {
            turned.extend(pixels[x..].iter().step_by(WIDTH).flatten());
        }
        (HEIGHT as u32, WIDTH as u32, turned)
    }

    pub(crate) fn draw(&mut self, bus: &Bus) {
        let control = bus.cps_b[self.config.cps_b.layer_control / 2];
        let order: [u16; 4] = std::array::from_fn(|i| (control >> (6 + 2 * i)) & 3);
        let video_control = bus.cps_a[cps_a::VIDEO_CONTROL];
        let enable = self.config.cps_b.enable;
        let shown = [
            control & enable[0] != 0,
            control & enable[1] != 0 && video_control & 4 != 0,
            control & enable[2] != 0 && video_control & 8 != 0,
        ];
        let flip = video_control & 0x8000 != 0;
        if order.contains(&0) {
            self.draw_sprites(bus);
        }
        let priority = self.config.cps_b.priority.map(|at| bus.cps_b[at / 2]);
        let maps = Arc::clone(&self.maps);
        let mut maps = maps.lock().expect("no other copy failed while drawing");
        // the tiles of each row of each map known to be up to date, a bit for each column
        let mut checked = [[0; TILES]; 3];
        for row in 0..HEIGHT {
            let y = TOP + row;
            let mut line = Line {
                pens: [BACKGROUND; WIDTH],
                under: None,
                covers: [false; WIDTH],
            };
            for (i, &layer) in order.iter().enumerate() {
                if layer == 0 {
                    self.merge_sprites(row, &priority, &mut line);
                } else if shown[usize::from(layer) - 1] {
                    let n = usize::from(layer) - 1;
                    let under_sprites = order.get(i + 1) == Some(&0);
                    self.tiles(
                        bus,
                        n,
                        y,
                        under_sprites,
                        &mut maps[n],
                        &mut checked[n],
                        &mut line,
                    );
                }
            }
            // a flipped screen is the picture turned by half a circle
            if flip {
                line.pens.reverse();
            }
            let to = if flip { HEIGHT - 1 - row } else { row } * WIDTH * 3;
            let (pixels, _) = self.frame[to..to + WIDTH * 3].as_chunks_mut::<3>();
            for (pixel, &pen) in pixels.iter_mut().zip(&line.pens) {
                let colour = bus.palette[usize::from(pen)].to_be_bytes();
                pixel.copy_from_slice(&colour[1..]);
            }
        }
    }

    /// Puts one line of a tile layer over what is drawn.
    #[expect(clippy::too_many_arguments)]
    fn tiles(
        &self,
        bus: &Bus,
        n: usize,
        y: usize,
        under_sprites: bool,
        map: &mut Map,
        checked: &mut [u64; TILES],
        line: &mut Line,
    ) {
        let size = LAYERS[n].size;
        let span = TILES * size;
        let base = bus.video_base(cps_a::SCROLL1 + n, 0x4000);
        let mut scroll_x = usize::from(bus.cps_a[cps_a::SCROLL + 2 * n]);
        let scroll_y = usize::from(bus.cps_a[cps_a::SCROLL + 2 * n + 1]);
        if n == 1 && bus.cps_a[cps_a::VIDEO_CONTROL] & 1 != 0 {
            // row scroll: every line of the screen has its own offset (C18)
            let other = bus.video_base(cps_a::OTHER, 0x800);
            let first = usize::from(bus.cps_a[cps_a::ROW_SCROLL]);
            scroll_x += usize::from(bus.video_word(other, (first + y) & 0x3FF));
        }
        let map_y = (y + scroll_y) % span;
        let start = (LEFT + scroll_x) % span;

        let row = map_y / size;
        let first = start / size;
        let columns = (start + WIDTH - 1) / size - first + 1;
        let seen = ((1_u64 << columns) - 1).rotate_left(first as u32);
        let mut unchecked = seen & !checked[row];
        checked[row] |= seen;
        while unchecked != 0 {
            self.update_tile(bus, n, map, base, row, unchecked.trailing_zeros() as usize);
            unchecked &= unchecked - 1;
        }

        // the map goes round: what does not fit before its right edge comes from its left one
        let pixels = &map.pixels[map_y * span..][..span];
        let (left, right) = line.pens.split_at_mut(WIDTH.min(span - start));
        for (pens, from) in [(left, start), (right, 0)] {
            for (pen, &pixel) in pens.iter_mut().zip(&pixels[from..]) {
                *pen = if pixel & CLEAR != 0 {
                    *pen
                } else {
                    pixel & COLOUR
                };
            }
        }
        if under_sprites {
            let (left, right) = line
                .under
                .insert([0; WIDTH])
                .split_at_mut(WIDTH.min(span - start));
            left.copy_from_slice(&pixels[start..][..left.len()]);
            right.copy_from_slice(&pixels[..right.len()]);
        }
    }

    /// Draws the tile in one row and column of a layer's map again if its map entry has changed.
    fn update_tile(&self, bus: &Bus, n: usize, map: &mut Map, base: usize, row: usize, col: usize) {
        let layer = LAYERS[n];
        let size = layer.size;
        // rows of tiles in one 2 KB page of the map
        let page_rows = 256 / size;
        let index = (row % page_rows) + col * page_rows + (row / page_rows) * TILES * page_rows;
        let code = bus.video_word(base, 2 * index);
        let attr = bus.video_word(base, 2 * index + 1) & ATTR;
        let entry = u32::from(code) << 16 | u32::from(attr);
        if map.drawn[row * TILES + col] == entry {
            return;
        }
        map.drawn[row * TILES + col] = entry;

        let code = u32::from(if n == 2 { code & 0x3FFF } else { code });
        // the half of an 8 byte row an 8 x 8 tile takes goes by the column (C14)
        let (row_bytes, half) = match size {
            8 => (8, (index >> 5) & 1),
            16 => (8, 0),
            _ => (16, 0),
        };
        let first = self
            .config
            .mapper
            .map(layer.kind, layer.shift, code)
            .map(|tile| tile as usize * size * row_bytes + half * 4);
        let colours = (layer.colours + (attr & 0x1F) * 16) | ((attr >> 7) << GROUP);
        let (flip_x, flip_y) = (attr & 0x20 != 0, attr & 0x40 != 0);
        let span = TILES * size;
        for y in 0..size {
            let tile_y = if flip_y { size - 1 - y } else { y };
            let to = (row * size + y) * span + col * size;
            let (parts, _) = map.pixels[to..to + size].as_chunks_mut::<8>();
            let count = parts.len();
            for (part, pixels) in parts.iter_mut().enumerate() {
                let part = if flip_x { count - 1 - part } else { part };
                let mut row_pens = first.map_or(BLANK, |first| {
                    row_of(&self.gfx, first + tile_y * row_bytes + part * 4)
                });
                if flip_x {
                    row_pens = row_pens.swap_bytes();
                }
                for (pixel, pen) in pixels.iter_mut().zip(row_pens.to_le_bytes()) {
                    let clear = if pen == TRANSPARENT { CLEAR } else { 0 };
                    *pixel = clear | colours | u16::from(pen);
                }
            }
        }
    }

    /// Draws every sprite of the list once: the first of the list is on top (C15).
    fn draw_sprites(&mut self, bus: &Bus) {
        self.sprite_pens.fill(NO_SPRITE);
        let count = last_object(&bus.objects).map_or(0, |l| l + 1);
        for &[x, sprite_y, code, attr] in bus.objects.as_chunks::<4>().0.iter().take(count) {
            let Some(first) = self.config.mapper.map(SPRITES, 1, u32::from(code)) else {
                continue;
            };
            let colours = (attr & 0x1F) * 16;
            let (flip_x, flip_y) = (attr & 0x20 != 0, attr & 0x40 != 0);
            // a block of up to 16 x 16 tiles, one code to the right and 16 codes down
            let (wide, high) = if attr & 0xFF00 != 0 {
                (u32::from(attr >> 8 & 15) + 1, u32::from(attr >> 12) + 1)
            } else {
                (1, 1)
            };
            for row in 0..high {
                let top = (usize::from(sprite_y) + row as usize * 16) & 0x1FF;
                let row_code = if flip_y { high - 1 - row } else { row };
                for y in top.max(TOP)..(top + 16).min(TOP + HEIGHT) {
                    let fine = y - top;
                    let fine = if flip_y { 15 - fine } else { fine };
                    let found = &mut self.sprite_pens[(y - TOP) * SPRITE_LINE..][..SPRITE_LINE];
                    for column in 0..wide {
                        let left = (usize::from(x) + column as usize * 16) & 0x1FF;
                        if left >= LEFT + WIDTH || left + 16 <= LEFT {
                            continue;
                        }
                        let column_code = if flip_x { wide - 1 - column } else { column };
                        let tile = if attr & 0xFF00 != 0 {
                            (first & !0xF) + ((first + column_code) & 0xF) + 16 * row_code
                        } else {
                            first
                        };
                        let from = tile as usize * 128 + fine * 8;
                        for part in 0..2 {
                            let mut row_pens = row_of(&self.gfx, from + part * 4);
                            if row_pens == BLANK {
                                continue;
                            }
                            let mut place = part;
                            if flip_x {
                                row_pens = row_pens.swap_bytes();
                                place = 1 - part;
                            }
                            let to = left + place * 8;
                            for (slot, &pen) in
                                found[to..to + 8].iter_mut().zip(&row_pens.to_le_bytes())
                            {
                                if pen != TRANSPARENT && *slot == NO_SPRITE {
                                    *slot = colours + u16::from(pen);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Puts the sprites of one line over what is drawn, except where the layer under them covers them. `priority` has
    /// a bit for every pen that does, a word for each priority group (C19).
    fn merge_sprites(&self, row: usize, priority: &[u16; 4], line: &mut Line) {
        let found = &self.sprite_pens[row * SPRITE_LINE + LEFT..][..WIDTH];
        for (x, &sprite) in found.iter().enumerate() {
            if sprite == NO_SPRITE {
                continue;
            }
            if let Some(under) = &line.under {
                let hiding = priority[usize::from(under[x] >> GROUP & 3)];
                line.covers[x] |= hiding >> (under[x] & 15) & 1 != 0;
            }
            if !line.covers[x] {
                line.pens[x] = sprite;
            }
        }
    }
}

/// The last sprite of the list: the one before the first entry whose attribute has $FF in its high byte (C15).
fn last_object(objects: &[u16]) -> Option<usize> {
    let count = objects
        .as_chunks::<4>()
        .0
        .iter()
        .position(|entry| entry[3] & 0xFF00 == 0xFF00)
        .unwrap_or(OBJECTS / 4);
    count.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::config;

    /// Numbers with no pattern, the same in every run.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (self.0 >> 33) as usize
        }

        fn word(&mut self) -> u16 {
            self.next() as u16
        }
    }

    /// The pen of a tile layer at one raster position and whether it hides a sprite, straight from facts C12-C14, C18
    /// and C19.
    fn layer_pixel(video: &Video, bus: &Bus, n: usize, x: usize, y: usize) -> (Option<u16>, bool) {
        let size = [8, 16, 32][n];
        let mut map_x = x + usize::from(bus.cps_a[cps_a::SCROLL + 2 * n]);
        if n == 1 && bus.cps_a[cps_a::VIDEO_CONTROL] & 1 != 0 {
            let table = bus.video_base(cps_a::OTHER, 0x800);
            let at = (usize::from(bus.cps_a[cps_a::ROW_SCROLL]) + y) & 0x3FF;
            map_x += usize::from(bus.video_word(table, at));
        }
        let map_y = y + usize::from(bus.cps_a[cps_a::SCROLL + 2 * n + 1]);
        let (col, row) = (map_x / size % 64, map_y / size % 64);
        let rows = 256 / size;
        let index = row % rows + col * rows + row / rows * 64 * rows;
        let base = bus.video_base(cps_a::SCROLL1 + n, 0x4000);
        let code = bus.video_word(base, 2 * index) & [0xFFFF, 0xFFFF, 0x3FFF][n];
        let attr = bus.video_word(base, 2 * index + 1);
        let flip = |at: usize, bit: u16| {
            if attr & bit != 0 { size - 1 - at } else { at }
        };
        let (fine_x, fine_y) = (flip(map_x % size, 0x20), flip(map_y % size, 0x40));
        let layer = LAYERS[n];
        let tile = video
            .config
            .mapper
            .map(layer.kind, layer.shift, code.into());
        let pen = tile.map_or(TRANSPARENT, |tile| {
            let row_bytes = [8, 8, 16][n];
            let half = if n == 0 { index / 32 % 2 * 4 } else { 0 };
            let at = tile as usize * size * row_bytes + fine_y * row_bytes + half + fine_x / 8 * 4;
            row_of(&video.gfx, at).to_le_bytes()[fine_x % 8]
        });
        let group = usize::from(attr >> 7 & 3);
        let hiding = bus.cps_b[video.config.cps_b.priority[group] / 2];
        let colours = [0x200, 0x400, 0x600][n] + (attr & 0x1F) * 16;
        (
            (pen != TRANSPARENT).then(|| colours + u16::from(pen)),
            hiding >> pen & 1 != 0,
        )
    }

    /// The whole picture, a pixel at a time. The sprites are those `video` has drawn.
    fn reference(video: &Video, bus: &Bus) -> Vec<u8> {
        let cps_b = &video.config.cps_b;
        let control = bus.cps_b[cps_b.layer_control / 2];
        let order: [usize; 4] = std::array::from_fn(|i| usize::from(control >> (6 + 2 * i)) & 3);
        let video_control = bus.cps_a[cps_a::VIDEO_CONTROL];
        let shown = |n: usize| control & cps_b.enable[n] != 0 && video_control & [!0, 4, 8][n] != 0;
        let mut picture = Vec::new();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let (mut pen, mut covered) = (BACKGROUND, false);
                for (i, &layer) in order.iter().enumerate() {
                    if layer == 0 {
                        let sprite = video.sprite_pens[y * SPRITE_LINE + LEFT + x];
                        if sprite != NO_SPRITE && !covered {
                            pen = sprite;
                        }
                    } else if shown(layer - 1) {
                        let (found, hides) = layer_pixel(video, bus, layer - 1, LEFT + x, TOP + y);
                        pen = found.unwrap_or(pen);
                        covered |= hides && order.get(i + 1) == Some(&0);
                    }
                }
                picture.push(bus.palette[usize::from(pen)]);
            }
        }
        if video_control & 0x8000 != 0 {
            picture.reverse();
        }
        picture
            .iter()
            .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8])
            .collect()
    }

    #[test]
    fn kept_tiles_show_what_video_ram_holds() {
        let config = config("sf2").unwrap();
        let mut noise = Noise(1);
        // half of the graphics is empty, as in a game
        let gfx: Vec<u8> = (0..0x8_0000)
            .flat_map(|_| {
                if noise.next().is_multiple_of(2) {
                    [0xFF; 4]
                } else {
                    (noise.next() as u32).to_le_bytes()
                }
            })
            .collect();
        let mut bus = Bus::new(Arc::new(Vec::new()), config);
        let mut video = Video::new(&gfx, config);
        bus.gfx_ram.fill_with(|| noise.word() as u8);
        for frame in 0..40 {
            // like a game: most of the maps stay as they are, the registers move
            for _ in 0..2000 {
                let at = noise.next() % bus.gfx_ram.len();
                bus.gfx_ram[at] = noise.word() as u8;
            }
            bus.cps_a[cps_a::SCROLL..=cps_a::ROW_SCROLL].fill_with(|| noise.word());
            if frame % 8 == 7 {
                bus.cps_a[cps_a::SCROLL1 + noise.next() % 3] = noise.word();
            }
            bus.cps_a[cps_a::VIDEO_CONTROL] = noise.word() | if frame % 4 != 0 { 0xC } else { 0 };
            for at in config.cps_b.priority {
                bus.cps_b[at / 2] = noise.word();
            }
            let enable = config.cps_b.enable.iter().fold(0, |all, bits| all | bits);
            bus.cps_b[config.cps_b.layer_control / 2] =
                noise.word() | if frame % 4 != 1 { enable } else { 0 };
            bus.palette.fill_with(|| noise.next() as u32 & 0xFF_FFFF);
            bus.objects.fill_with(|| noise.word() & 0x33FF);
            // a copy of the board draws other pictures with the same kept tiles
            if frame % 5 == 4 {
                let mut other = bus.clone();
                other.gfx_ram.fill_with(|| noise.word() as u8);
                video.clone().draw(&other);
            }
            video.draw(&bus);
            assert!(video.frame == reference(&video, &bus), "frame {frame}");
        }
    }

    #[test]
    fn eight_pens_at_once_are_the_pens_taken_bit_by_bit() {
        for n in 0..=0xFFFF_u32 {
            let bytes = (n.wrapping_mul(0x9E37_79B9)).to_le_bytes();
            let one_by_one: [u8; 8] = std::array::from_fn(|x| {
                (0..4).fold(0, |pen, plane| {
                    pen | ((bytes[plane] >> (7 - x)) & 1) << plane
                })
            });
            assert_eq!(pens(&bytes).to_le_bytes(), one_by_one);
        }
    }
}
