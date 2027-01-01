//! The picture: three 038 tile layers and the sprite chip's picture, put together by priority at the end of a frame
//! (facts V7-V19).

use std::collections::BTreeMap;

use crate::bus::Bus;
use crate::config::{Cabinet, Layer, Screen, TileFormat, Turn};
use crate::sprites::{Painter, Pixels, reg};

/// Words of a tile chip's memory: the maps of 16 x 16 and 8 x 8 tiles and the table of lines.
pub(crate) const TILE_MEMORY: usize = 0x4000;
const LINES: usize = 0x800;
const SMALL_TILES: usize = 0x2000;
/// Pixels of a layer, across and down.
const SIZE: i32 = 512;
/// Room on both sides of a line, so that no tile has to be cut.
const MARGIN: usize = 8;

/// The bits of a tile chip's registers.
mod bit {
    /// In the scroll registers; the layer is turned while this is 0.
    pub const UPRIGHT: u16 = 0x8000;
    pub const BY_LINE: u16 = 0x4000;
    /// In the vertical one.
    pub const BIG_TILES: u16 = 0x2000;
    /// In the third register.
    pub const OFF: u16 = 0x10;
}

/// More than there are pens.
const PENS: usize = 0x1_0000;

/// A colour of the palette as `0x00RRGGBB`.
fn colour(value: u16) -> u32 {
    let five = |v: u32| (v << 3 | v >> 2) & 0xFF;
    let v = u32::from(value);
    five(v >> 5 & 31) << 16 | five(v >> 10 & 31) << 8 | five(v & 31)
}

/// Where a layer is against the sprites with nothing scrolled.
const LEFT: i32 = 0x13;
const TOP: i32 = -0x12;

/// What a debugger can hide, as bits of `Video::hidden`.
#[cfg(feature = "debug")]
const HIDE_SPRITES: u32 = 1;

#[derive(Clone)]
pub(crate) struct Video {
    cabinet: &'static Cabinet,
    /// A row of eight pixels for every line of every tile, the left one in the lowest byte.
    tiles: [Vec<u64>; 3],
    pixels: Pixels,
    /// The finished picture, `0x00RRGGBB`.
    frame: Vec<u32>,
    /// The palette as last seen, and its colours as they are on the screen.
    palette: Vec<u16>,
    colours: Vec<u32>,
    #[cfg(feature = "debug")]
    pub(crate) hidden: u32,
}

fn tile_rows(layer: &Layer, region: &[u8]) -> Vec<u64> {
    let region = region.get(layer.skip..).unwrap_or_default();
    let nibble = |byte: u8, low: bool| if low { byte & 15 } else { byte >> 4 };
    let row = |pixel: &dyn Fn(usize) -> u8| u64::from_le_bytes(std::array::from_fn(pixel));
    match layer.format {
        TileFormat::Four => region
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| row(&|n| nibble(b[n / 2], n % 2 != 0)))
            .collect(),
        TileFormat::Six => {
            let (fine, rest) = region.split_at(region.len() / 2);
            let coarse = &rest[rest.len() / 2..];
            fine.as_chunks::<4>()
                .0
                .iter()
                .zip(coarse.as_chunks::<2>().0)
                .map(|(f, c)| {
                    row(&|n| (c[n / 4] >> (2 * (n % 4)) & 3) << 4 | nibble(f[n / 2], n % 2 != 0))
                })
                .collect()
        }
        TileFormat::Eight => region
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                row(&|n| {
                    let (pair, low) = (n / 2 * 2, n % 2 != 0);
                    nibble(b[pair + 1], low) << 4 | nibble(b[pair], low)
                })
            })
            .collect(),
    }
}

/// A line being put together: the colour of each pixel and the priority of the tile it is from, plus one.
struct Line {
    pens: Vec<u16>,
    priority: Vec<u8>,
}

/// An entry of a layer's map.
#[derive(Clone, Copy, Default)]
struct Tile {
    /// Where its eight rows of pixels begin.
    rows: u32,
    /// The colour of its pen 0.
    base: u16,
    priority: u8,
}

/// The tiles a line shows, kept for the next line: seven times of eight it shows the same ones.
struct Row {
    /// The first tile's column and the row.
    of: Option<(i32, i32)>,
    tiles: Vec<Tile>,
}

/// A tile layer as its registers have it for a frame.
struct LayerView<'a> {
    layer: &'static Layer,
    memory: &'a [u16],
    rows: &'a [u64],
    big: bool,
    turned: [bool; 2],
    /// The layer's place, and whether the table of lines says which lines are shown and how far each is scrolled.
    at: [i32; 2],
    select: bool,
    scroll: bool,
}

impl LayerView<'_> {
    fn table(&self, line: i32, second: bool) -> i32 {
        let at = (line & (SIZE - 1)) as usize * 2 + usize::from(second);
        i32::from(self.memory[LINES + at])
    }

    /// Tile `column` of the row of tiles that line `y` of the layer is in.
    fn tile(&self, column: i32, y: i32) -> Tile {
        let (column, row) = ((column & 63) as usize, (y & 511) as usize / 8);
        let (entry, code) = if self.big {
            let at = (row / 2 * 32 + column / 2) * 2;
            let code = usize::from(self.memory[at + 1]) * 4 + column % 2 + row % 2 * 2;
            (self.memory[at], code)
        } else {
            let at = SMALL_TILES + (row * 64 + column) * 2;
            let entry = self.memory[at];
            let code = usize::from(entry & 3) << 16 | usize::from(self.memory[at + 1]);
            (entry, code)
        };
        Tile {
            rows: (code * 8) as u32,
            base: self.layer.base
                + (entry >> 8 & 0x3F) % self.layer.palettes * self.layer.granularity,
            priority: (entry >> 14) as u8 + 1,
        }
    }

    /// Draws line `y` of the screen over what is there.
    fn draw(&self, y: usize, screen: &Screen, row: &mut Row, line: &mut Line) {
        let y = y as i32;
        // the line counted from the layer's own top
        let y = if self.turned[1] {
            screen.lines as i32 - 1 - y
        } else {
            y
        };
        let beside = self.at[1] + y + if self.turned[1] { 1 } else { -1 };
        let down = if self.select {
            self.table(beside, true)
        } else {
            self.at[1] + y
        };
        let across = self.at[0]
            + if self.scroll {
                self.table(beside, false)
            } else {
                0
            };
        let shown = &screen.shown;
        let count = shown.len();
        let first = if self.turned[0] {
            shown.end as i32 - 1 + across
        } else {
            shown.start as i32 + across
        };
        let (column, step, cut) = if self.turned[0] {
            (first >> 3, -1, 7 - (first & 7))
        } else {
            (first >> 3, 1, first & 7)
        };
        let of = Some((column, down >> 3));
        if row.of != of {
            row.of = of;
            // one more than fits, for the line whose first tile is cut off
            let count = (count / 8 + 1) as i32;
            row.tiles.clear();
            row.tiles
                .extend((0..count).map(|n| self.tile(column + n * step, down)));
        }
        let start = MARGIN - cut as usize;
        for (tile, x) in row.tiles.iter().zip((start..).step_by(8)) {
            let mut at = tile.rows as usize + (down & 7) as usize;
            // nearly always in range, and a division for every tile would show
            if at >= self.rows.len() {
                at %= self.rows.len();
            }
            let Tile { base, priority, .. } = *tile;
            let mut pixels = self.rows[at];
            if pixels != 0 {
                if self.turned[0] {
                    pixels = pixels.swap_bytes();
                }
                let pens: &mut [u16; 8] = (&mut line.pens[x..x + 8]).try_into().expect("8");
                let old: &mut [u8; 8] = (&mut line.priority[x..x + 8]).try_into().expect("8");
                for ((pen, old), pixel) in pens.iter_mut().zip(old).zip(pixels.to_le_bytes()) {
                    let over = pixel != 0 && priority >= *old;
                    *pen = if over { base + u16::from(pixel) } else { *pen };
                    *old = if over { priority } else { *old };
                }
            }
        }
    }
}

impl Video {
    pub(crate) fn new(
        cabinet: &'static Cabinet,
        regions: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Video, String> {
        let region = |name: &str| {
            regions
                .get(name)
                .filter(|r| !r.is_empty())
                .ok_or_else(|| format!("the game has no region \"{name}\""))
        };
        let mut tiles: [Vec<u64>; 3] = Default::default();
        for (n, rows) in tiles.iter_mut().enumerate() {
            let name = format!("layer{n}");
            *rows = tile_rows(&cabinet.layers[n], region(&name)?);
            if rows.is_empty() || rows.len() % 8 != 0 {
                return Err(format!("the region \"{name}\" is too short"));
            }
        }
        Ok(Video {
            cabinet,
            tiles,
            pixels: Pixels::new(region("sprites0")?, cabinet.sprites.format),
            frame: vec![0; cabinet.screen.shown.len() * cabinet.screen.lines],
            // as long as a page, so that every pen is in it
            palette: vec![0; PENS],
            colours: vec![0; PENS],
            #[cfg(feature = "debug")]
            hidden: 0,
        })
    }

    pub(crate) fn draw_sprites(&self, registers: &[u16], ram: &[u16], picture: &mut [u16]) {
        Painter {
            cabinet: self.cabinet,
            pixels: &self.pixels,
            registers,
            picture,
        }
        .draw(ram);
    }

    fn view<'a>(&'a self, n: usize, bus: &'a Bus) -> Option<LayerView<'a>> {
        let registers = bus.tile_registers[n];
        #[cfg(feature = "debug")]
        if self.hidden >> (n + 1) & 1 != 0 {
            return None;
        }
        if registers[2] & bit::OFF != 0 {
            return None;
        }
        let layer = &self.cabinet.layers[n];
        let big =
            registers[1] & bit::BIG_TILES != 0 && layer.memory == crate::config::TileMemory::Whole;
        let turned = [0, 1].map(|n| registers[n] & bit::UPRIGHT == 0);
        // each layer is a pixel further right than the one before, and small tiles are eight further
        let offsets = [LEFT - (n as i32 + 1) - if big { 0 } else { 8 }, TOP];
        let at = [0, 1].map(|n| {
            let offset = if turned[n] {
                offsets[n] + 2
            } else {
                -offsets[n]
            };
            i32::from(registers[n] & 0x1FF) - i32::from(bus.sprite_registers[[reg::X, reg::Y][n]])
                + offset
        });
        Some(LayerView {
            layer,
            memory: &bus.tiles[n],
            rows: &self.tiles[n],
            big,
            turned,
            at,
            select: registers[1] & bit::BY_LINE != 0,
            scroll: registers[0] & bit::BY_LINE != 0,
        })
    }

    /// Works out the colours that changed.
    fn update_colours(&mut self, palette: &[u16]) {
        const PART: usize = 256;
        let old = self.palette.chunks_mut(PART);
        let colours = self.colours.chunks_mut(PART);
        for ((old, new), colours) in old.zip(palette.chunks(PART)).zip(colours) {
            let old = &mut old[..new.len()];
            if old != new {
                old.copy_from_slice(new);
                for (to, &value) in colours.iter_mut().zip(new) {
                    *to = colour(value);
                }
            }
        }
    }

    /// Puts the picture together with the registers, memories and colours of this moment.
    pub(crate) fn compose(&mut self, bus: &Bus, sprites: &[u16]) {
        self.update_colours(bus.colours());
        let mut frame = std::mem::take(&mut self.frame);
        let screen = &self.cabinet.screen;
        let mut order = [0, 1, 2];
        order.sort_by_key(|&n: &usize| bus.tile_registers[n][2] & 3);
        let views: Vec<LayerView> = order.iter().filter_map(|&n| self.view(n, bus)).collect();
        let mut rows = [const {
            Row {
                of: None,
                tiles: Vec::new(),
            }
        }; 3];
        let count = screen.shown.len();
        let first = &self.cabinet.layers[0];
        let backdrop = first.base + (first.palettes - 1) * first.granularity;
        let mut line = Line {
            pens: vec![0; count + 2 * MARGIN],
            priority: vec![0; count + 2 * MARGIN],
        };
        let granularity = self.cabinet.sprites.granularity;
        let colours: &[u32; PENS] = self.colours[..].try_into().expect("made as long");
        for (y, target) in frame.chunks_exact_mut(count).enumerate() {
            line.pens.fill(backdrop);
            line.priority.fill(0);
            for (view, row) in views.iter().zip(&mut rows) {
                view.draw(y, screen, row, &mut line);
            }
            let sprites = &sprites[y * screen.width..][screen.shown.clone()];
            #[cfg(feature = "debug")]
            let shown = self.hidden & HIDE_SPRITES == 0;
            #[cfg(not(feature = "debug"))]
            let shown = true;
            if shown {
                let pens = &mut line.pens[MARGIN..][..count];
                let priority = &line.priority[MARGIN..][..count];
                for ((pen, &tile), &sprite) in pens.iter_mut().zip(priority).zip(sprites) {
                    let over = sprite != 0 && u16::from(tile) <= sprite >> 14;
                    let own = (sprite >> 8 & 0x3F) * granularity + (sprite & 0xFF);
                    *pen = if over { own } else { *pen };
                }
            }
            for (pixel, &pen) in target.iter_mut().zip(&line.pens[MARGIN..]) {
                *pixel = colours[usize::from(pen)];
            }
        }
        self.frame = frame;
    }

    /// The picture as the turned monitor shows it: width, height and RGB bytes.
    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        turned(&self.frame, &self.cabinet.screen)
    }
}

pub(crate) fn turned(frame: &[u32], screen: &Screen) -> (u32, u32, Vec<u8>) {
    let (w, h) = (screen.shown.len(), screen.lines);
    let mut rgb = vec![0; w * h * 3];
    let (to, _) = rgb.as_chunks_mut::<3>();
    let bytes = |pixel: u32| {
        let [_, r, g, b] = pixel.to_be_bytes();
        [r, g, b]
    };
    let (columns, lines) = (w as u32, h as u32);
    if screen.turn == Turn::None {
        for (to, &pixel) in to.iter_mut().zip(frame) {
            *to = bytes(pixel);
        }
        return (columns, lines, rgb);
    }
    // where the pixel of a row and a column comes from
    let from = |row: usize, column: usize| match screen.turn {
        Turn::Right => (h - 1 - column) * w + row,
        _ => column * w + w - 1 - row,
    };
    // in blocks: a turned line goes down the whole frame
    const BLOCK: usize = 16;
    for (top, block) in to.chunks_mut(h * BLOCK).enumerate() {
        for left in (0..h).step_by(BLOCK) {
            let right = (left + BLOCK).min(h);
            for (n, line) in block.chunks_exact_mut(h).enumerate() {
                for (column, to) in (left..right).zip(&mut line[left..right]) {
                    *to = bytes(frame[from(top * BLOCK + n, column)]);
                }
            }
        }
    }
    (lines, columns, rgb)
}
