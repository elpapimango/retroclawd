//! The CPS-A and CPS-B picture: three scrolling tile layers and the sprites, in the order the layer control register
//! gives, with the layer below the sprites able to hide them pen by pen (facts C10-C19). A whole frame is drawn at
//! the vertical blank.

use std::sync::Arc;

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
/// Spare pixels left and right of a line, as wide as the widest tile, so that a tile cut by the edge of the picture is
/// written whole.
const MARGIN: usize = 32;
const LINE: usize = MARGIN + WIDTH + MARGIN;
/// A line of sprites covers every raster position a sprite can have (0-511) and the 16 pixels it can run past them.
const SPRITE_LINE: usize = 512 + 16;
/// The tile number the bank mapper has no tile for.
const NO_TILE: usize = usize::MAX;

#[derive(Clone)]
pub(crate) struct Video {
    /// The graphics as pens, decoded once: the 8 pixels of every 4 bytes of the ROM, one to a byte of a word.
    gfx: Arc<Vec<u64>>,
    config: &'static Config,
    frame: Vec<u8>,
    /// The sprites of the whole frame, a line of `SPRITE_LINE` pens for every line of the picture.
    sprite_pens: Vec<u16>,
}

/// One line being drawn: the picture's pixels start at `MARGIN`.
struct Line {
    pens: [u16; LINE],
    /// The pixels of the layer under the sprites that cover them.
    covers: [bool; LINE],
}

/// What a tile's map entry says, the same on every line the tile is on.
#[derive(Clone, Copy)]
struct Tile {
    /// Where the tile's first row is in the graphics, or `NO_TILE`.
    from: usize,
    colours: u16,
    /// The pens that hide a sprite, one bit each.
    priority: u16,
    flip_x: bool,
    flip_y: bool,
}

/// The tiles of one row of a layer's map, each looked up when a line first needs it.
struct TileRow {
    row: usize,
    tiles: [Option<Tile>; 64],
}

impl TileRow {
    const EMPTY: TileRow = TileRow {
        row: usize::MAX,
        tiles: [None; 64],
    };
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
        let mut rows = [TileRow::EMPTY; 3];
        for row in 0..HEIGHT {
            let y = TOP + row;
            let mut line = Line {
                pens: [BACKGROUND; LINE],
                covers: [false; LINE],
            };
            for (i, &layer) in order.iter().enumerate() {
                if layer == 0 {
                    self.merge_sprites(row, &mut line);
                } else if shown[usize::from(layer) - 1] {
                    let n = usize::from(layer) - 1;
                    let under_sprites = order.get(i + 1) == Some(&0);
                    self.tiles(bus, n, y, under_sprites, &mut rows[n], &mut line);
                }
            }
            // a flipped screen is the picture turned by half a circle
            let pens = &mut line.pens[MARGIN..MARGIN + WIDTH];
            if flip {
                pens.reverse();
            }
            let to = if flip { HEIGHT - 1 - row } else { row } * WIDTH * 3;
            let (pixels, _) = self.frame[to..to + WIDTH * 3].as_chunks_mut::<3>();
            for (pixel, &pen) in pixels.iter_mut().zip(pens.iter()) {
                let colour = bus.palette[usize::from(pen)].to_be_bytes();
                pixel.copy_from_slice(&colour[1..]);
            }
        }
    }

    fn tiles(
        &self,
        bus: &Bus,
        n: usize,
        y: usize,
        under_sprites: bool,
        cache: &mut TileRow,
        line: &mut Line,
    ) {
        let layer = LAYERS[n];
        let size = layer.size;
        // 64 x 64 tiles
        let span = 64 * size;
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
        let (row, fine_y) = (map_y / size, map_y % size);
        let start = (LEFT + scroll_x) % span;
        if cache.row != row {
            *cache = TileRow {
                row,
                ..TileRow::EMPTY
            };
        }
        // an 8 x 8 tile takes half of each 8 byte row (C14)
        let row_bytes = if size == 32 { 16 } else { 8 };
        let parts = size / 8;
        let mut at = MARGIN - start % size;
        let mut col = start / size;
        while at < MARGIN + WIDTH {
            let tile = *cache.tiles[col].get_or_insert_with(|| self.tile(bus, n, base, row, col));
            let tile_y = if tile.flip_y {
                size - 1 - fine_y
            } else {
                fine_y
            };
            // much of a layer is empty: nothing to draw and nothing to hide a sprite with
            let hides_blank = under_sprites && tile.priority >> TRANSPARENT & 1 != 0;
            for part in 0..parts {
                let mut row_pens = if tile.from == NO_TILE {
                    BLANK
                } else {
                    let from = tile.from + tile_y * row_bytes + part * 4;
                    row_of(&self.gfx, from)
                };
                if row_pens == BLANK && !hides_blank {
                    continue;
                }
                let mut place = part;
                if tile.flip_x {
                    row_pens = row_pens.swap_bytes();
                    place = parts - 1 - part;
                }
                let to = at + place * 8;
                let row_pens = row_pens.to_le_bytes();
                for (slot, &pen) in line.pens[to..to + 8].iter_mut().zip(&row_pens) {
                    if pen != TRANSPARENT {
                        *slot = tile.colours + u16::from(pen);
                    }
                }
                if under_sprites {
                    for (covered, &pen) in line.covers[to..to + 8].iter_mut().zip(&row_pens) {
                        *covered |= tile.priority >> pen & 1 != 0;
                    }
                }
            }
            at += size;
            col = (col + 1) % 64;
        }
    }

    /// The map entry of the tile in one row and column of a layer.
    fn tile(&self, bus: &Bus, n: usize, base: usize, row: usize, col: usize) -> Tile {
        let layer = LAYERS[n];
        let size = layer.size;
        // rows of tiles in one 2 KB page of the map
        let page_rows = 256 / size;
        let index = (row % page_rows) + col * page_rows + (row / page_rows) * 64 * page_rows;
        let mut code = u32::from(bus.video_word(base, 2 * index));
        if n == 2 {
            code &= 0x3FFF;
        }
        let attr = bus.video_word(base, 2 * index + 1);
        // the half of an 8 byte row an 8 x 8 tile takes goes by the column (C14)
        let (bytes, half) = match size {
            8 => (64, (index >> 5) & 1),
            16 => (128, 0),
            _ => (512, 0),
        };
        let mapped = self.config.mapper.map(layer.kind, layer.shift, code);
        Tile {
            from: mapped.map_or(NO_TILE, |tile| tile as usize * bytes + half * 4),
            colours: layer.colours + (attr & 0x1F) * 16,
            priority: bus.cps_b[self.config.cps_b.priority[usize::from(attr >> 7) & 3] / 2],
            flip_x: attr & 0x20 != 0,
            flip_y: attr & 0x40 != 0,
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

    /// Puts the sprites of one line over what is drawn, except where the layer under them covers them.
    fn merge_sprites(&self, row: usize, line: &mut Line) {
        let found = &self.sprite_pens[row * SPRITE_LINE + LEFT..][..WIDTH];
        let pens = &mut line.pens[MARGIN..MARGIN + WIDTH];
        for ((pen, &covered), &sprite) in pens.iter_mut().zip(&line.covers[MARGIN..]).zip(found) {
            if sprite != NO_SPRITE && !covered {
                *pen = sprite;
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
