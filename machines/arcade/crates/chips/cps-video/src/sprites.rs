//! The sprites of a frame, drawn once into a buffer of their own.

use crate::{BLANK, Gfx, HEIGHT, LEFT, TOP, TRANSPARENT, WIDTH};

/// A buffer pixel no sprite covers.
pub const NO_SPRITE: u16 = 0xFFFF;
/// A line of the buffer covers the picture and the 16 pixels a tile can stick out on either side.
const LINE: usize = 16 + WIDTH + 16;

/// How a tile is drawn: turned, and what its pixels say besides the pen (the low 4 bits must be 0).
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub flip_x: bool,
    pub flip_y: bool,
    pub colours: u16,
}

#[derive(Clone)]
pub struct SpriteBuffer(Vec<u16>);

impl Default for SpriteBuffer {
    fn default() -> Self {
        SpriteBuffer(vec![NO_SPRITE; LINE * HEIGHT])
    }
}

impl SpriteBuffer {
    pub fn clear(&mut self) {
        self.0.fill(NO_SPRITE);
    }

    /// The pixels of one line of the picture.
    pub fn line(&self, row: usize) -> &[u16] {
        &self.0[row * LINE + 16..][..WIDTH]
    }

    /// Draws the 16 x 16 tile `code` with its corner at a raster position, under what is there already.
    pub fn tile(&mut self, gfx: &Gfx, code: u32, x: usize, y: usize, look: Look) {
        // the buffer's columns start 16 pixels left of the picture
        let Some(column) = (x + 16).checked_sub(LEFT) else {
            return;
        };
        if column >= WIDTH + 16 {
            return;
        }
        for line in y.max(TOP)..(y + 16).min(TOP + HEIGHT) {
            let fine = line - y;
            let fine = if look.flip_y { 15 - fine } else { fine };
            let from = code as usize * 128 + fine * 8;
            let slots = &mut self.0[(line - TOP) * LINE + column..][..16];
            let (halves, _) = slots.as_chunks_mut::<8>();
            for (half, slots) in halves.iter_mut().enumerate() {
                let part = if look.flip_x { 1 - half } else { half };
                let mut pens = gfx.row(from + part * 4);
                if pens == BLANK {
                    continue;
                }
                if look.flip_x {
                    pens = pens.swap_bytes();
                }
                for (slot, pen) in slots.iter_mut().zip(pens.to_le_bytes()) {
                    let new = look.colours | u16::from(pen);
                    let free = pen != TRANSPARENT && *slot == NO_SPRITE;
                    *slot = if free { new } else { *slot };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_goes_under_what_is_there_and_is_cut_at_the_edges() {
        // tile 0 is pen 1 all over, tile 1 has pen 2 in its left half and nothing in the right one
        let mut rom = vec![0u8; 256];
        rom[..128].as_chunks_mut::<4>().0.fill([0xFF, 0, 0, 0]);
        for (n, part) in rom[128..].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *part = if n % 2 == 0 {
                [0, 0xFF, 0, 0]
            } else {
                [0xFF; 4]
            };
        }
        let gfx = Gfx::new(&rom);
        let mut buffer = SpriteBuffer::default();
        let look = |flip_x, colours| Look {
            flip_x,
            flip_y: false,
            colours,
        };
        buffer.tile(&gfx, 1, LEFT - 4, TOP - 8, look(false, 0x10));
        buffer.tile(&gfx, 1, LEFT + 8, TOP, look(true, 0x20));
        buffer.tile(&gfx, 0, LEFT, TOP + 4, look(false, 0x30));
        buffer.tile(
            &gfx,
            0,
            LEFT + WIDTH - 1,
            TOP + HEIGHT - 1,
            look(false, 0x40),
        );
        buffer.tile(&gfx, 0, LEFT + WIDTH, TOP, look(false, 0x50));
        buffer.tile(&gfx, 0, LEFT - 16, TOP, look(false, 0x50));
        let line = |row: usize| buffer.line(row)[..25].to_vec();
        let run = |parts: &[(u16, usize)]| {
            let pixels = parts.iter().flat_map(|&(p, n)| std::iter::repeat_n(p, n));
            pixels.collect::<Vec<_>>()
        };
        let none = NO_SPRITE;
        assert_eq!(line(0), run(&[(0x12, 4), (none, 12), (0x22, 8), (none, 1)]));
        assert_eq!(line(4), run(&[(0x12, 4), (0x31, 12), (0x22, 8), (none, 1)]));
        assert_eq!(line(8), run(&[(0x31, 16), (0x22, 8), (none, 1)]));
        assert_eq!(buffer.line(HEIGHT - 1)[WIDTH - 2..], [none, 0x41]);
        assert_eq!(buffer.line(0)[WIDTH - 1], none);
    }
}
