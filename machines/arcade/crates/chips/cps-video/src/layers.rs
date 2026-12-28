//! The graphics ROMs as pens, and the three tile layers, kept drawn.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::{Chips, LEFT, WIDTH, cps_a};

pub const TRANSPARENT: u8 = 15;
/// Eight transparent pens in one word.
pub const BLANK: u64 = TRANSPARENT as u64 * 0x0101_0101_0101_0101;
/// Tiles in a row and in a column of a layer's map.
const TILES: usize = 64;
/// A drawn pixel of a layer: its colour in the low 11 bits, its tile's priority group (C19) from bit 12.
pub const COLOUR: u16 = 0x7FF;
pub const GROUP: u32 = 12;
/// Set in a drawn pixel that shows what is below it.
pub const CLEAR: u16 = 0x8000;
/// The attribute bits that change a tile's look: colours, flips and priority group.
const ATTR: u16 = 0x1FF;
/// No map entry reads like this: `ATTR` leaves its low half's upper bits 0.
const NOT_DRAWN: u32 = u32::MAX;

/// The graphics as pens, decoded once: the 8 pixels of every 4 bytes of the ROM, one to a byte of a word.
#[derive(Clone)]
pub struct Gfx(Arc<Vec<u64>>);

/// One of the three tile layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Scroll1,
    Scroll2,
    Scroll3,
}

const LAYERS: [Layer; 3] = [Layer::Scroll1, Layer::Scroll2, Layer::Scroll3];

impl Layer {
    /// Tile width and height.
    pub const fn size(self) -> usize {
        match self {
            Layer::Scroll1 => 8,
            Layer::Scroll2 => 16,
            Layer::Scroll3 => 32,
        }
    }

    /// The tile's size in 64 byte units, as a shift.
    pub const fn shift(self) -> u32 {
        match self {
            Layer::Scroll1 => 0,
            Layer::Scroll2 => 1,
            Layer::Scroll3 => 3,
        }
    }

    /// The first colour of its palette.
    const fn colours(self) -> u16 {
        match self {
            Layer::Scroll1 => 0x200,
            Layer::Scroll2 => 0x400,
            Layer::Scroll3 => 0x600,
        }
    }
}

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

/// The pens of 8 pixels, one to a byte from the left, from 4 bytes holding one bit plane each; the last byte is the
/// top bit (C13).
fn pens(bytes: &[u8]) -> u64 {
    let plane = |n: usize| SPREAD[usize::from(bytes[n])] << n;
    plane(0) | plane(1) | plane(2) | plane(3)
}

impl Gfx {
    pub fn new(rom: &[u8]) -> Gfx {
        Gfx(Arc::new(
            rom.as_chunks::<4>().0.iter().map(|b| pens(b)).collect(),
        ))
    }

    /// The pens of the 8 pixels at a byte of the graphics, a multiple of 4; past the end they start again.
    pub fn row(&self, from: usize) -> u64 {
        let at = from / 4;
        match self.0.get(at) {
            Some(&pens) => pens,
            None => self.0[at % self.0.len()],
        }
    }
}

/// A tile layer's whole map, drawn. A tile is drawn again when its map entry is no longer the one it was drawn from,
/// so nothing has to say when video RAM, the map's address or a loaded state changes it.
struct Map {
    pixels: Vec<u16>,
    /// The entry each tile was drawn from: its code and, in the low half, `ATTR`.
    drawn: Vec<u32>,
}

/// A board's graphics PAL.
pub trait Place {
    /// The tile of the graphics ROMs, counted in tiles of the layer's size, that shows `code`; `None` where the board
    /// draws nothing.
    fn place(&self, layer: Layer, code: u32) -> Option<u32>;
}

/// The three layers of a board whose graphics PAL is `place`.
#[derive(Clone)]
pub struct TileLayers<P> {
    gfx: Gfx,
    place: P,
    /// Shared by copies of the board (run-ahead makes one a frame): each checks every tile it shows against its own video
    /// RAM first.
    maps: Arc<Mutex<[Map; 3]>>,
}

impl<P: Place> TileLayers<P> {
    pub fn new(gfx: Gfx, place: P) -> Self {
        TileLayers {
            gfx,
            place,
            maps: Arc::new(Mutex::new(LAYERS.map(|layer| Map {
                pixels: vec![0; (TILES * layer.size()).pow(2)],
                drawn: vec![NOT_DRAWN; TILES * TILES],
            }))),
        }
    }

    pub fn gfx(&self) -> &Gfx {
        &self.gfx
    }

    /// Draws lines from the chips as they are now; make a new one when video RAM or a register has changed.
    pub fn painter<'a>(&'a self, chips: &'a Chips) -> Painter<'a, P> {
        Painter {
            layers: self,
            chips,
            maps: self
                .maps
                .lock()
                .expect("no other copy failed while drawing"),
            checked: [[0; TILES]; 3],
        }
    }
}

pub struct Painter<'a, P> {
    layers: &'a TileLayers<P>,
    chips: &'a Chips,
    maps: MutexGuard<'a, [Map; 3]>,
    /// The tiles of each row of each map known to be up to date, a bit for each column.
    checked: [[u64; TILES]; 3],
}

impl<P: Place> Painter<'_, P> {
    /// The pixels of layer `n` (0-2) on line `y` of the raster, from the picture's left edge: two pieces, as the map
    /// goes round.
    pub fn line(&mut self, n: usize, y: usize) -> [&[u16]; 2] {
        let chips = self.chips;
        let size = LAYERS[n].size();
        let span = TILES * size;
        let base = chips.base(cps_a::SCROLL1 + n, 0x4000);
        let mut scroll_x = usize::from(chips.cps_a[cps_a::SCROLL + 2 * n]);
        let scroll_y = usize::from(chips.cps_a[cps_a::SCROLL + 2 * n + 1]);
        if n == 1 && chips.cps_a[cps_a::VIDEO_CONTROL] & 1 != 0 {
            // row scroll: every line of the screen has its own offset (C18)
            let other = chips.base(cps_a::OTHER, 0x800);
            let first = usize::from(chips.cps_a[cps_a::ROW_SCROLL]);
            scroll_x += usize::from(chips.word(other, (first + y) & 0x3FF));
        }
        let map_y = (y + scroll_y) % span;
        let start = (LEFT + scroll_x) % span;

        let row = map_y / size;
        let first = start / size;
        let columns = (start + WIDTH - 1) / size - first + 1;
        let seen = ((1_u64 << columns) - 1).rotate_left(first as u32);
        let mut unchecked = seen & !self.checked[n][row];
        self.checked[n][row] |= seen;
        while unchecked != 0 {
            self.update_tile(n, base, row, unchecked.trailing_zeros() as usize);
            unchecked &= unchecked - 1;
        }

        // what does not fit before the map's right edge comes from its left one
        let pixels = &self.maps[n].pixels[map_y * span..][..span];
        let left = WIDTH.min(span - start);
        [&pixels[start..][..left], &pixels[..WIDTH - left]]
    }

    /// Draws the tile in one row and column of a layer's map again if its map entry has changed.
    fn update_tile(&mut self, n: usize, base: usize, row: usize, col: usize) {
        let map = &mut self.maps[n];
        let layer = LAYERS[n];
        let size = layer.size();
        // rows of tiles in one 2 KB page of the map
        let page_rows = 256 / size;
        let index = (row % page_rows) + col * page_rows + (row / page_rows) * TILES * page_rows;
        let code = self.chips.word(base, 2 * index);
        let attr = self.chips.word(base, 2 * index + 1) & ATTR;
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
            .layers
            .place
            .place(layer, code)
            .map(|tile| tile as usize * size * row_bytes + half * 4);
        let colours = (layer.colours() + (attr & 0x1F) * 16) | ((attr >> 7) << GROUP);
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
                    self.layers.gfx.row(first + tile_y * row_bytes + part * 4)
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
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A board that draws no tile whose code ends in 7.
    #[derive(Clone)]
    struct Holes;

    impl Place for Holes {
        fn place(&self, _: Layer, code: u32) -> Option<u32> {
            (code & 7 != 7).then_some(code + 0x100)
        }
    }

    /// A pixel of a tile layer at one raster position, straight from facts C12-C14, C18 and C19.
    fn layer_pixel(gfx: &Gfx, chips: &Chips, n: usize, x: usize, y: usize) -> u16 {
        let layer = LAYERS[n];
        let size = [8, 16, 32][n];
        let mut map_x = x + usize::from(chips.cps_a[cps_a::SCROLL + 2 * n]);
        if n == 1 && chips.cps_a[cps_a::VIDEO_CONTROL] & 1 != 0 {
            let table = chips.base(cps_a::OTHER, 0x800);
            let at = (usize::from(chips.cps_a[cps_a::ROW_SCROLL]) + y) & 0x3FF;
            map_x += usize::from(chips.word(table, at));
        }
        let map_y = y + usize::from(chips.cps_a[cps_a::SCROLL + 2 * n + 1]);
        let (col, row) = (map_x / size % 64, map_y / size % 64);
        let rows = 256 / size;
        let index = row % rows + col * rows + row / rows * 64 * rows;
        let base = chips.base(cps_a::SCROLL1 + n, 0x4000);
        let code = chips.word(base, 2 * index) & [0xFFFF, 0xFFFF, 0x3FFF][n];
        let attr = chips.word(base, 2 * index + 1);
        let flip = |at: usize, bit: u16| {
            if attr & bit != 0 { size - 1 - at } else { at }
        };
        let (fine_x, fine_y) = (flip(map_x % size, 0x20), flip(map_y % size, 0x40));
        let pen = Holes.place(layer, code.into()).map_or(TRANSPARENT, |tile| {
            let row_bytes = [8, 8, 16][n];
            let half = if n == 0 { index / 32 % 2 * 4 } else { 0 };
            let at = tile as usize * size * row_bytes + fine_y * row_bytes + half + fine_x / 8 * 4;
            gfx.row(at).to_le_bytes()[fine_x % 8]
        });
        let clear = if pen == TRANSPARENT { CLEAR } else { 0 };
        let colours = [0x200, 0x400, 0x600][n] + (attr & 0x1F) * 16;
        clear | (attr >> 7 & 3) << GROUP | (colours + u16::from(pen))
    }

    #[test]
    fn kept_tiles_show_what_video_ram_holds() {
        let mut noise = Noise(1);
        // half of the graphics is empty, as in a game
        let rom: Vec<u8> = (0..0x8_0000)
            .flat_map(|_| {
                if noise.next().is_multiple_of(2) {
                    [0xFF; 4]
                } else {
                    (noise.next() as u32).to_le_bytes()
                }
            })
            .collect();
        let gfx = Gfx::new(&rom);
        let layers = TileLayers::new(gfx.clone(), Holes);
        let mut chips = Chips::default();
        chips.gfx_ram.fill_with(|| noise.word() as u8);
        for frame in 0..40 {
            // like a game: most of the maps stay as they are, the registers move
            for _ in 0..2000 {
                let at = noise.next() % chips.gfx_ram.len();
                chips.gfx_ram[at] = noise.word() as u8;
            }
            chips.cps_a[cps_a::SCROLL..=cps_a::ROW_SCROLL].fill_with(|| noise.word());
            if frame % 8 == 7 {
                chips.cps_a[cps_a::SCROLL1 + noise.next() % 3] = noise.word();
            }
            chips.cps_a[cps_a::VIDEO_CONTROL] = noise.word();
            // a copy of the board draws other pictures with the same kept tiles
            if frame % 5 == 4 {
                let mut other = chips.clone();
                other.gfx_ram.fill_with(|| noise.word() as u8);
                let copy = layers.clone();
                let mut painter = copy.painter(&other);
                (0..224).for_each(|y| {
                    painter.line(y % 3, y);
                });
            }
            let mut painter = layers.painter(&chips);
            for y in (16..240).step_by(3) {
                for n in 0..3 {
                    let found = painter.line(n, y).concat();
                    let expected: Vec<u16> = (0..WIDTH)
                        .map(|x| layer_pixel(&gfx, &chips, n, LEFT + x, y))
                        .collect();
                    assert!(found == expected, "frame {frame} layer {n} line {y}");
                }
            }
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
