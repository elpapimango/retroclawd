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

#[derive(Clone)]
pub(crate) struct Video {
    gfx: Arc<Vec<u8>>,
    config: &'static Config,
    frame: Vec<u8>,
}

/// One line being drawn.
struct Line {
    pens: [u16; WIDTH],
    /// The pixels of the layer under the sprites that cover them.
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

impl Video {
    pub(crate) fn new(gfx: Arc<Vec<u8>>, config: &'static Config) -> Video {
        Video {
            gfx,
            config,
            frame: vec![0; WIDTH * HEIGHT * 3],
        }
    }

    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        (WIDTH as u32, HEIGHT as u32, self.frame.clone())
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
        let last = last_object(&bus.objects);
        for row in 0..HEIGHT {
            let y = TOP + row;
            let mut line = Line {
                pens: [BACKGROUND; WIDTH],
                covers: [false; WIDTH],
            };
            for (i, &layer) in order.iter().enumerate() {
                if layer == 0 {
                    self.sprites(bus, y, last, &mut line);
                } else if shown[usize::from(layer) - 1] {
                    let under_sprites = order.get(i + 1) == Some(&0);
                    self.tiles(bus, usize::from(layer) - 1, y, under_sprites, &mut line);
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

    fn tiles(&self, bus: &Bus, n: usize, y: usize, under_sprites: bool, line: &mut Line) {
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
        // rows of tiles in one 2 KB page of the map
        let page_rows = 256 / size;
        let tiles = WIDTH / size + 1;
        for t in 0..=tiles {
            let col = (start / size + t) % 64;
            let index = (row % page_rows) + col * page_rows + (row / page_rows) * 64 * page_rows;
            let mut code = u32::from(bus.video_word(base, 2 * index));
            if n == 2 {
                code &= 0x3FFF;
            }
            let attr = bus.video_word(base, 2 * index + 1);
            let x = (t * size) as isize - (start % size) as isize;
            if x >= WIDTH as isize {
                break;
            }
            let tile = self.config.mapper.map(layer.kind, layer.shift, code);
            let flip_x = attr & 0x20 != 0;
            let tile_y = if attr & 0x40 != 0 {
                size - 1 - fine_y
            } else {
                fine_y
            };
            let priority = bus.cps_b[self.config.cps_b.priority[usize::from(attr >> 7) & 3] / 2];
            let colours = layer.colours + (attr & 0x1F) * 16;
            // an 8 x 8 tile takes half of each 8 byte row, the half by the column (C14)
            let (bytes, row_bytes, half) = match size {
                8 => (64, 8, (index >> 5) & 1),
                16 => (128, 8, 0),
                _ => (512, 16, 0),
            };
            for part in 0..size / 8 {
                let row_pens = match tile {
                    Some(tile) => {
                        let from = (tile as usize * bytes + tile_y * row_bytes + (part + half) * 4)
                            % self.gfx.len();
                        pens(&self.gfx[from..from + 4])
                    }
                    None => BLANK,
                };
                // much of a layer is empty: nothing to draw and nothing to hide a sprite with
                if row_pens == BLANK && !(under_sprites && priority >> TRANSPARENT & 1 != 0) {
                    continue;
                }
                for (i, &pen) in row_pens.to_le_bytes().iter().enumerate() {
                    let px = part * 8 + i;
                    let px = if flip_x { size - 1 - px } else { px };
                    let Some(screen) = usize::try_from(x + px as isize).ok().filter(|&s| s < WIDTH)
                    else {
                        continue;
                    };
                    if pen != TRANSPARENT {
                        line.pens[screen] = colours + u16::from(pen);
                    }
                    if under_sprites && priority >> pen & 1 != 0 {
                        line.covers[screen] = true;
                    }
                }
            }
        }
    }

    /// The sprites of one line: the first of the list is on top (C15).
    fn sprites(&self, bus: &Bus, y: usize, last: Option<usize>, line: &mut Line) {
        let mut found = [NO_SPRITE; WIDTH];
        let count = last.map_or(0, |l| l + 1);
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
                if !(top..top + 16).contains(&y) {
                    continue;
                }
                let fine = y - top;
                let fine = if flip_y { 15 - fine } else { fine };
                let row_code = if flip_y { high - 1 - row } else { row };
                for column in 0..wide {
                    let left = (usize::from(x) + column as usize * 16) & 0x1FF;
                    let column_code = if flip_x { wide - 1 - column } else { column };
                    let tile = if attr & 0xFF00 != 0 {
                        (first & !0xF) + ((first + column_code) & 0xF) + 16 * row_code
                    } else {
                        first
                    };
                    let from = (tile as usize * 128 + fine * 8) % self.gfx.len();
                    for part in 0..2 {
                        let row_pens = pens(&self.gfx[from + part * 4..]);
                        if row_pens == BLANK {
                            continue;
                        }
                        for (i, &pen) in row_pens.to_le_bytes().iter().enumerate() {
                            let px = part * 8 + i;
                            let screen = left + if flip_x { 15 - px } else { px };
                            if pen == TRANSPARENT || !(LEFT..LEFT + WIDTH).contains(&screen) {
                                continue;
                            }
                            let slot = &mut found[screen - LEFT];
                            if *slot == NO_SPRITE {
                                *slot = colours + u16::from(pen);
                            }
                        }
                    }
                }
            }
        }
        for ((pen, &covered), &sprite) in line.pens.iter_mut().zip(&line.covers).zip(&found) {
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
