//! Drawing the picture from the video RAM, the palette and the graphics ROMs (facts N29-N33): the fix layer and the sprites, one
//! scanline at a time.

use neo_set::carts::FixBanks;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 224;

/// How a 16x16 sprite tile is stored in the interleaved pair (fact N31): which stored 8x8 block holds each quadrant, which
/// of the four bytes of a line holds each bitplane, and whether bit 7 is the leftmost pixel.
#[derive(Clone, Copy, Debug)]
pub struct SpriteLayout {
    /// For the quadrants top-left, top-right, bottom-left, bottom-right: the block's number in the tile.
    pub blocks: [u8; 4],
    /// For bitplanes 0 to 3: the byte (0-3) of a stored line that holds it.
    pub planes: [u8; 4],
    pub msb_left: bool,
}

impl Default for SpriteLayout {
    fn default() -> Self {
        SpriteLayout {
            blocks: [2, 0, 3, 1],
            planes: [0, 2, 1, 3],
            msb_left: false,
        }
    }
}

/// What a frame is drawn from.
pub struct Sources<'a> {
    pub vram: &'a [u16],
    /// The visible palette bank, 8 KiB (4096 colours as 16-bit big-endian words).
    pub palette: &'a [u8],
    /// The fix layer's tiles (the board's `sfix` or the cartridge's S ROM).
    pub fix: &'a [u8],
    /// How the program picks one of the 128 KiB banks of `fix` (fact N54).
    pub fix_banks: FixBanks,
    /// The sprite data, the C ROM pairs already interleaved (`neo_set::NeoSet::c`).
    pub sprites: &'a [u8],
    pub layout: SpriteLayout,
    /// The vertical shrink table (`000-lo.lo`: 256 rows of 256 source lines, `$FF` for none).
    pub lo: &'a [u8],
    /// The auto-animation counter (fact N34).
    pub anim: u8,
    /// The screen shadow, switched by the system latch (fact N65).
    pub shadow: bool,
    /// The layers a debugger keeps out of the picture: bit 0 the sprites, bit 1 the fix layer.
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
}

impl Sources<'_> {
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
}

/// A palette word as 0x00RRGGBB (fact N29).
pub fn colour(word: u16) -> u32 {
    let dark = u32::from(word >> 15);
    // the lowest bit of each channel is stored apart (bits 14-12), the other four in each nibble
    let channel = |low: u16, high: u16| -> u32 {
        let v = u32::from(high << 1 | low) & 0x1F; // 5 bits
        let v = (v << 3) | (v >> 2); // to 8 bits
        // a pull-down of 8200 ohms on a ladder of 119 ohms (fact N65)
        if dark == 1 { (v * 986 + 500) / 1000 } else { v }
    };
    let r = channel((word >> 14) & 1, (word >> 8) & 0xF);
    let g = channel((word >> 13) & 1, (word >> 4) & 0xF);
    let b = channel((word >> 12) & 1, word & 0xF);
    r << 16 | g << 8 | b
}

fn palette_colour(src: &Sources, palette: usize, index: usize) -> u32 {
    let at = (palette * 16 + index) * 2;
    let c = colour(u16::from(src.palette[at]) << 8 | u16::from(src.palette[at + 1]));
    if src.shadow { shadowed(c) } else { c }
}

/// A colour with the screen shadow on: a pull-down of 150 ohms on every channel (fact N65).
fn shadowed(c: u32) -> u32 {
    [16, 8, 0]
        .iter()
        .map(|s| (((c >> s & 0xFF) * 557 + 500) / 1000) << s)
        .sum()
}

/// The 4-bit pixel (x, y) of an 8x8 fix tile (fact N30).
fn fix_pixel(fix: &[u8], tile: usize, x: usize, y: usize) -> u8 {
    let at = tile * 32 + column_byte(x) * 8 + y;
    let byte = fix.get(at).copied().unwrap_or(0);
    if x & 1 == 0 { byte & 0xF } else { byte >> 4 }
}

/// Which of the four stored columns holds pixel `x` of a fix tile.
fn column_byte(x: usize) -> usize {
    [2, 2, 3, 3, 0, 0, 1, 1][x]
}

/// The 4-bit pixel (x, y) of a 16x16 sprite tile (fact N31).
pub fn sprite_pixel(sprites: &[u8], layout: &SpriteLayout, tile: usize, x: usize, y: usize) -> u8 {
    let block = usize::from(layout.blocks[(y / 8) * 2 + x / 8]);
    // the board decodes as many address lines as the ROMs need: a tile number past them wraps, and one in the gap behind chips that
    // do not fill the space is empty (fact N43)
    let tiles = (sprites.len() / 128).next_power_of_two();
    let base = (tile & (tiles - 1)) * 128 + block * 32 + (y % 8) * 4;
    let bit = if layout.msb_left { 7 - (x % 8) } else { x % 8 };
    let mut v = 0u8;
    for (plane, byte) in layout.planes.iter().enumerate() {
        let b = sprites.get(base + usize::from(*byte)).copied().unwrap_or(0);
        v |= ((b >> bit) & 1) << plane;
    }
    v
}

/// Line `y` of a 16x16 sprite tile: `sprite_pixel` for its 16 columns.
fn sprite_row(sprites: &[u8], layout: &SpriteLayout, tile: usize, y: usize) -> [u8; 16] {
    let tiles = (sprites.len() / 128).next_power_of_two();
    let base = (tile & (tiles - 1)) * 128 + (y % 8) * 4;
    let mut out = [0; 16];
    for (half, pixels) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let at = base + usize::from(layout.blocks[(y / 8) * 2 + half]) * 32;
        let Some(bytes) = sprites.get(at..at + 4) else {
            continue;
        };
        let planes = layout.planes.map(|p| bytes[usize::from(p)]);
        if planes == [0; 4] {
            continue;
        }
        for (x, px) in pixels.iter_mut().enumerate() {
            let bit = if layout.msb_left { 7 - x } else { x };
            *px = (planes[0] >> bit & 1)
                | (planes[1] >> bit & 1) << 1
                | (planes[2] >> bit & 1) << 2
                | (planes[3] >> bit & 1) << 3;
        }
    }
    out
}

/// Draws one frame into `out` (WIDTH x HEIGHT, 0x00RRGGBB).
pub fn render(src: &Sources, out: &mut [u32]) {
    for (y, line) in out.chunks_mut(WIDTH).enumerate() {
        render_line(src, y, line);
    }
}

/// Draws the picture's line `y`.
pub fn render_line(src: &Sources, y: usize, line: &mut [u32]) {
    // the last colour of the last palette (fact N29)
    line.fill(palette_colour(src, 255, 15));
    if !src.hides(0) {
        draw_sprites(src, y, line);
    }
    if !src.hides(1) {
        draw_fix(src, &fix_rows(src), y, line);
    }
}

/// The bank of each visible row of fix tiles for a cartridge that picks them by row (fact N54): the list from `$7500` has a word
/// `$0200` where the bank changes, and the word `$80` further on is then `$FF00` and the new bank, which holds from that row's
/// second entry on.
fn fix_rows(src: &Sources) -> [usize; 32] {
    let mut rows = [0; 32];
    if src.fix_banks != FixBanks::Rows {
        return rows;
    }
    let (mut bank, mut y) = (0, 0);
    for k in (0..64).step_by(2) {
        let change = src.vram[0x7580 + k];
        if src.vram[0x7500 + k] == 0x0200 && change & 0xFF00 == 0xFF00 {
            bank = usize::from(change & 3);
            rows[y] = bank;
            y += 1;
        }
        if y >= 32 {
            break;
        }
        rows[y] = bank;
        y += 1;
        if y >= 32 {
            break;
        }
    }
    rows
}

/// The bank of the fix tile in column `col` of tile row `row` (rows count from the top of the map, the visible ones from 2).
fn fix_bank(src: &Sources, rows: &[usize; 32], col: usize, row: usize) -> usize {
    match src.fix_banks {
        FixBanks::None => 0,
        FixBanks::Rows => rows[(row - 2) & 31] ^ 3,
        FixBanks::Tiles => {
            let word = src.vram[0x7500 + ((row - 1) & 31) + 32 * (col / 6)];
            usize::from(word >> ((5 - col % 6) * 2) & 3) ^ 3
        }
    }
}

fn draw_fix(src: &Sources, rows: &[usize; 32], y: usize, line: &mut [u32]) {
    let row = y / 8 + 2; // the visible rows start at 2 (fact N30)
    for col in 0..40 {
        let entry = src.vram[0x7000 + col * 32 + row];
        let palette = usize::from(entry >> 12);
        let tile = usize::from(entry & 0xFFF) + 0x1000 * fix_bank(src, rows, col, row);
        for x in 0..8 {
            let px = fix_pixel(src.fix, tile, x, y % 8);
            if px != 0 {
                line[col * 8 + x] = palette_colour(src, palette, usize::from(px));
            }
        }
    }
}

/// The most sprites on one line (fact N67).
const SPRITES_PER_LINE: usize = 96;

/// The line of the sprite's 32 tiles (0-511) that its output line `rel` shows: the vertical shrink table is for 16 tiles, and the
/// lower 16 are its mirror image, read from the sprite's bottom line up; a height of 33 repeats the shrunk picture (fact N67).
fn source_line(lo: &[u8], rel: usize, height: usize, vshrink: usize) -> usize {
    let mut line = rel & 0xFF;
    let mut mirrored = rel & 0x100 != 0;
    if mirrored {
        line ^= 0xFF;
    }
    if height > 32 {
        line %= (vshrink + 1) * 2;
        if line > vshrink {
            line = (vshrink + 1) * 2 - 1 - line;
            mirrored = !mirrored;
        }
    }
    let source = usize::from(lo.get(vshrink * 256 + line).copied().unwrap_or(line as u8));
    if mirrored { source ^ 0x1FF } else { source }
}

fn draw_sprites(src: &Sources, y: usize, line: &mut [u32]) {
    // a chain of sticky sprites keeps the first one's height, Y and vertical shrink (fact N32); each continues to the right of the
    // previous one by that one's shrunk width (fact N36)
    let mut height = 0usize;
    let mut sx = 0i32;
    let mut sy = 0i32;
    let mut vshrink = 0xFFusize;
    let mut prev_width = 16i32;
    let mut shown = 0;
    for n in 0..381usize {
        let scb2 = src.vram[0x8000 + n];
        let scb3 = src.vram[0x8200 + n];
        let scb4 = src.vram[0x8400 + n];
        let width = usize::from((scb2 >> 8) & 0xF) + 1;
        if scb3 & 0x40 == 0 {
            height = usize::from(scb3 & 0x3F);
            sy = i32::from(scb3 >> 7);
            sx = i32::from(scb4 >> 7);
            vshrink = usize::from(scb2 & 0xFF);
        } else {
            sx += prev_width;
        }
        prev_width = width as i32;
        if height == 0 {
            continue;
        }
        let top = (496 - sy) & 0x1FF; // the sprite's top line on the screen (fact N32)
        let rel = (y as i32 - top) & 0x1FF;
        if height < 32 && rel as usize >= height * 16 {
            continue;
        }
        // the line buffer holds this many sprites; the later ones are not drawn (fact N67)
        shown += 1;
        if shown > SPRITES_PER_LINE {
            break;
        }
        let source = source_line(src.lo, rel as usize, height, vshrink);
        let (tile_row, py) = (source / 16, source % 16);
        let entry = n * 64 + tile_row * 2;
        let (lo, attr) = (usize::from(src.vram[entry]), src.vram[entry + 1]);
        let mut tile = lo | usize::from((attr >> 4) & 0xF) << 16;
        // auto-animation: the low two or three bits of the tile come from the counter (fact N34)
        if attr & 8 != 0 {
            tile = (tile & !7) | usize::from(src.anim & 7);
        } else if attr & 4 != 0 {
            tile = (tile & !3) | usize::from(src.anim & 3);
        }
        let palette = usize::from(attr >> 8);
        let (hflip, vflip) = (attr & 1 != 0, attr & 2 != 0);
        let py = if vflip { 15 - py } else { py };
        // the whole tile row is off the screen
        if (WIDTH as i32..=0x1F0).contains(&(sx & 0x1FF)) {
            continue;
        }
        let pixels = sprite_row(src.sprites, &src.layout, tile, py);
        if pixels == [0; 16] {
            continue;
        }
        for dx in 0..width {
            let screen = (sx + dx as i32) & 0x1FF;
            let screen = if screen >= 0x1F0 {
                screen - 0x200
            } else {
                screen
            };
            if !(0..WIDTH as i32).contains(&screen) {
                continue;
            }
            // the columns kept of the 16 for this horizontal shrink (fact N57)
            let x = if width == 16 {
                dx
            } else {
                kept_column(width, dx)
            };
            let px = pixels[if hflip { 15 - x } else { x }];
            if px != 0 {
                line[screen as usize] = palette_colour(src, palette, usize::from(px));
            }
        }
    }
}

/// For each horizontal shrink value (a sprite `value + 1` pixels wide) the 16 columns of a tile it draws: the
/// leftmost bit is column 0 (fact N57).
const HSHRINK: [u16; 16] = [
    0b0000000010000000,
    0b0000100010000000,
    0b0000100010001000,
    0b0010100010001000,
    0b0010100010001010,
    0b0010101010001010,
    0b0010101010101010,
    0b1010101010101010,
    0b1010101011101010,
    0b1011101011101010,
    0b1011101011101011,
    0b1011101111101011,
    0b1011101111101111,
    0b1111101111101111,
    0b1111101111111111,
    0b1111111111111111,
];

/// The tile column drawn as the `n`-th pixel of a sprite `width` pixels wide (1-16) (fact N57).
fn kept_column(width: usize, n: usize) -> usize {
    let mask = HSHRINK[width.clamp(1, 16) - 1];
    (0..16)
        .filter(|c| mask & (0x8000 >> c) != 0)
        .nth(n)
        .unwrap_or(15)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shrunk_sprite_keeps_the_hardware_s_columns() {
        assert_eq!(kept_column(1, 0), 8);
        assert_eq!(
            (0..2).map(|n| kept_column(2, n)).collect::<Vec<_>>(),
            [4, 8]
        );
        assert_eq!(
            (0..8).map(|n| kept_column(8, n)).collect::<Vec<_>>(),
            [0, 2, 4, 6, 8, 10, 12, 14]
        );
        assert_eq!(
            (0..16).map(|n| kept_column(16, n)).collect::<Vec<_>>(),
            (0..16).collect::<Vec<_>>()
        );
        for (w, mask) in HSHRINK.iter().enumerate() {
            assert_eq!(mask.count_ones() as usize, w + 1);
        }
    }

    #[test]
    fn a_tile_row_is_its_sixteen_pixels() {
        let sprites: Vec<u8> = (0..128 * 3u32).map(|n| (n * 167 + 13) as u8).collect();
        let layout = SpriteLayout::default();
        for (tile, y) in (0..5).flat_map(|t| (0..16).map(move |y| (t, y))) {
            let row = sprite_row(&sprites, &layout, tile, y);
            for (x, px) in row.iter().enumerate() {
                assert_eq!(*px, sprite_pixel(&sprites, &layout, tile, x, y));
            }
        }
    }

    #[test]
    fn the_lower_half_of_a_shrunk_sprite_mirrors_the_table() {
        // a made-up table: row v shows every line up to v and the last line after it
        let lo: Vec<u8> = (0..256 * 256)
            .map(|n| (n % 256).min(n / 256) as u8)
            .collect();
        assert_eq!(source_line(&lo, 100, 32, 255), 100);
        assert_eq!(source_line(&lo, 300, 32, 255), 300);
        assert_eq!(source_line(&lo, 511, 32, 100), 511);
        assert_eq!(source_line(&lo, 500, 32, 100), 500);
        // 33 tiles high: 101 lines down, 101 of the lower half, and again
        assert_eq!(source_line(&lo, 101, 33, 100), 511 - 100);
        assert_eq!(source_line(&lo, 201, 33, 100), 511);
        assert_eq!(source_line(&lo, 202, 33, 100), 0);
    }

    #[test]
    fn the_dark_bit_and_the_shadow_are_pull_downs() {
        assert_eq!(colour(0x7FFF), 0xFF_FFFF);
        assert_eq!(colour(0xFFFF), 0xFB_FBFB);
        assert_eq!(shadowed(0xFF_FF00), 0x8E_8E00);
    }

    #[test]
    fn the_backdrop_is_the_last_colour_of_the_last_palette() {
        // KOF 2001 fades to white by writing 7FFF to that word only; colour 0 of palette 255 stays black (fact N29)
        let mut palette = vec![0u8; 8192];
        let last = (255 * 16 + 15) * 2;
        palette[last] = 0x7F;
        palette[last + 1] = 0xFF;
        let vram = vec![0u16; 0x8800];
        let src = Sources {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            vram: &vram,
            palette: &palette,
            fix: &[],
            fix_banks: FixBanks::None,
            sprites: &[],
            layout: SpriteLayout::default(),
            lo: &[],
            anim: 0,
            shadow: false,
        };
        let mut out = vec![0u32; WIDTH * HEIGHT];
        render(&src, &mut out);
        assert_eq!(out[0], colour(0x7FFF));
        assert_eq!(out[WIDTH * HEIGHT - 1], colour(0x7FFF));
    }

    #[test]
    fn the_fix_banks_come_from_video_ram_by_row_or_by_tile() {
        let mut vram = vec![0u16; 0x8800];
        // bank 2 from the second entry on
        vram[0x7502] = 0x0200;
        vram[0x7582] = 0xFF02;
        // tiles: columns 6-11 of the row whose list entry is 4 have the bits 01 10 11 00 01 10
        vram[0x7500 + 4 + 32] = 0b01_10_11_00_01_10;
        let mut src = Sources {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            vram: &vram,
            palette: &[],
            fix: &[],
            fix_banks: FixBanks::Rows,
            sprites: &[],
            layout: SpriteLayout::default(),
            lo: &[],
            anim: 0,
            shadow: false,
        };
        let rows = fix_rows(&src);
        assert_eq!(rows[..4], [0, 2, 2, 2]);
        // the bank numbers count from the end of the tiles: 0 is the last 128 KiB
        assert_eq!(fix_bank(&src, &rows, 0, 2), 3);
        assert_eq!(fix_bank(&src, &rows, 0, 3), 1);
        src.fix_banks = FixBanks::Tiles;
        let banks: Vec<usize> = (6..12).map(|col| fix_bank(&src, &rows, col, 5)).collect();
        assert_eq!(banks, [2, 1, 0, 3, 2, 1]);
        src.fix_banks = FixBanks::None;
        assert_eq!(fix_bank(&src, &rows, 6, 5), 0);
    }
}
