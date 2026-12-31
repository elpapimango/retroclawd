//! The picture (A14-A26): a scrolling background, sprites and a text layer, drawn whole when the vertical blank starts.
//! Coordinates here are the raster's; the monitor is turned when the picture is read out.

use crate::Bus;
use std::sync::Arc;

const WIDTH: usize = 256;
const HEIGHT: usize = 224;
/// The first raster line that shows (A2).
const TOP: usize = 16;
/// The first line after the picture, where the vertical blank starts.
pub(crate) const BLANK: usize = TOP + HEIGHT;

#[derive(Clone, Default)]
pub(crate) struct Video {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
    chars: Arc<Vec<u8>>,
    tiles: Arc<Vec<u8>>,
    sprites: Arc<Vec<u8>>,
    colours: Arc<Vec<[u8; 3]>>,
    char_lut: Arc<Vec<u8>>,
    tile_lut: Arc<Vec<u8>>,
    sprite_lut: Arc<Vec<u8>>,
    /// A colour number for every visible pixel of the raster.
    pixels: Vec<u8>,
    /// The picture is turned round (A23).
    flip: bool,
}

fn level(nibble: u8) -> u8 {
    [0x0E, 0x1F, 0x43, 0x8F]
        .iter()
        .enumerate()
        .filter(|(bit, _)| nibble & (1 << bit) != 0)
        .map(|(_, weight)| weight)
        .sum()
}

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

    /// `proms` are red, green and blue in one piece, then the three lookup tables.
    pub(crate) fn new(
        chars: Arc<Vec<u8>>,
        tiles: Arc<Vec<u8>>,
        sprites: Arc<Vec<u8>>,
        palette: &[u8],
        char_lut: Arc<Vec<u8>>,
        tile_lut: Arc<Vec<u8>>,
        sprite_lut: Arc<Vec<u8>>,
    ) -> Video {
        let colours = (0..256)
            .map(|i| [0, 1, 2].map(|gun| level(palette[gun * 256 + i])))
            .collect();
        Video {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            chars,
            tiles,
            sprites,
            colours: Arc::new(colours),
            char_lut,
            tile_lut,
            sprite_lut,
            pixels: vec![0; WIDTH * HEIGHT],
            flip: false,
        }
    }

    /// Draws the picture from what the video memories and registers hold now.
    pub(crate) fn draw(&mut self, bus: &Bus) {
        for y in TOP..BLANK {
            let mut line = [0u8; WIDTH];
            if !self.hides(0) {
                self.background(y, bus, &mut line);
            }
            if !self.hides(1) {
                self.sprites(y, bus, &mut line);
            }
            if !self.hides(2) {
                self.text(y, bus, &mut line);
            }
            self.pixels[(y - TOP) * WIDTH..(y - TOP + 1) * WIDTH].copy_from_slice(&line);
        }
        self.flip = bus.control & 0x80 != 0;
    }

    fn background(&self, y: usize, bus: &Bus, line: &mut [u8; WIDTH]) {
        let row = y / 16;
        for (x, out) in line.iter_mut().enumerate() {
            let map_x = (x + usize::from(bus.scroll)) % 512;
            let at = map_x / 16 * 32 + row;
            let attr = bus.bg_ram[at + 16];
            let code = usize::from(bus.bg_ram[at]) + (usize::from(attr & 0x80) << 1);
            let px = (map_x % 16) ^ if attr & 0x20 != 0 { 15 } else { 0 };
            let py = (y % 16) ^ if attr & 0x40 != 0 { 15 } else { 0 };
            let byte = code * 32 + py + if px >= 8 { 16 } else { 0 };
            let value = (0..3).fold(0, |v, plane| {
                (v << 1) | usize::from((self.tiles[plane * 0x4000 + byte] >> (7 - px % 8)) & 1)
            });
            let lut = self.tile_lut[usize::from(attr & 0x1F) * 8 + value];
            *out = (bus.palette_bank << 4) | (lut & 15);
        }
    }

    fn sprites(&self, y: usize, bus: &Bus, line: &mut [u8; WIDTH]) {
        // the hardware counts lines the other way when flipped, and is one line off either way
        let flip = bus.control & 0x80 != 0;
        let counted = if flip { y + 1 } else { y - 1 };
        let upper = counted & 0x80 == 0;
        let bank = if upper { 16 } else { 24 };
        // from the back, so that the earlier entry wins
        for i in (bank..bank + 8).rev().chain((0..16).rev()) {
            let e = &bus.sprite_ram[i * 4..i * 4 + 4];
            let tall = [1, 2, 4, 16][usize::from(e[1] >> 6)];
            let top = usize::from(e[2]);
            let d = y.wrapping_sub(top) & 0xFF;
            if d >= tall * 16 || top + d > 255 {
                continue;
            }
            let code = usize::from(e[0] & 0x7F)
                | (usize::from(e[1] & 0x20) << 2)
                | (usize::from(e[0] & 0x80) << 1);
            let code = ((code & !(tall - 1)) + d / 16) & 0x1FF;
            let left = i32::from(e[3]) - (i32::from(e[1] & 0x10) << 4);
            for x in 0..16 {
                let Some(out) = usize::try_from(left + x)
                    .ok()
                    .and_then(|at| line.get_mut(at))
                else {
                    continue;
                };
                let x = x as usize;
                let byte = code * 64 + (d % 16) * 2 + (x / 4) % 2 + if x >= 8 { 32 } else { 0 };
                let (first, second) = (self.sprites[byte], self.sprites[0x8000 + byte]);
                let j = x % 4;
                let value = (((second >> (3 - j)) & 1) << 3)
                    | (((second >> (7 - j)) & 1) << 2)
                    | (((first >> (3 - j)) & 1) << 1)
                    | ((first >> (7 - j)) & 1);
                if value != 15 {
                    let colour = usize::from(e[1] & 0x0F);
                    *out = 0x40 | (self.sprite_lut[colour * 16 + usize::from(value)] & 15);
                }
            }
        }
    }

    fn text(&self, y: usize, bus: &Bus, line: &mut [u8; WIDTH]) {
        for (x, out) in line.iter_mut().enumerate() {
            let at = y / 8 * 32 + x / 8;
            let attr = bus.fg_ram[0x400 + at];
            let code = usize::from(bus.fg_ram[at]) + (usize::from(attr & 0x80) << 1);
            let byte = self.chars[code * 16 + (y % 8) * 2 + (x % 8) / 4];
            let j = x % 4;
            let value = (((byte >> (3 - j)) & 1) << 1) | ((byte >> (7 - j)) & 1);
            if value != 0 {
                let lut = self.char_lut[usize::from(attr & 0x3F) * 4 + usize::from(value)];
                *out = 0x80 | (lut & 15);
            }
        }
    }

    /// The picture as the turned monitor shows it: 224 wide, 256 high, RGB (A3).
    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        let mut out = vec![0; HEIGHT * WIDTH * 3];
        for (i, colour) in self.pixels.iter().enumerate() {
            let (x, y) = (i % WIDTH, i / WIDTH);
            let (px, py) = if self.flip {
                (HEIGHT - 1 - y, x)
            } else {
                (y, WIDTH - 1 - x)
            };
            let at = (py * HEIGHT + px) * 3;
            out[at..at + 3].copy_from_slice(&self.colours[usize::from(*colour)]);
        }
        (HEIGHT as u32, WIDTH as u32, out)
    }
}
