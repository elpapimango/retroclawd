//! The CPS2 picture (facts P5, P30-P34): the tile layers of the CPS-A and CPS-B chips with the board's own sprites over
//! them, drawn in strips where the game changes registers on the way down.

use cps_video::{
    BACKGROUND, CLEAR, COLOUR, Chips, Gfx, HEIGHT, LEFT, Layer, Look, NO_SPRITE, Place,
    SpriteBuffer, TOP, TileLayers, WIDTH,
};

use crate::bus::{Bus, OBJECT_BANK, cps_b, output};
use crate::config::Cabinet;

/// The graphics ROMs' address lines are turned round within blocks of this many bytes (P30).
pub(crate) const SHUFFLED: usize = 0x20_0000;
/// Where a drawn pixel says which of the three layers show there (bit 12 the lowest one) or, in the sprite buffer, the
/// sprite's priority.
const ABOVE: u32 = 12;
const PEN: u16 = 0xFFF;

/// The scroll layers' graphics are the second 8 MB (P31).
#[derive(Clone)]
struct SecondBank;

impl Place for SecondBank {
    fn place(&self, layer: Layer, code: u32) -> Option<u32> {
        Some(code + (0x2_0000 >> layer.shift()))
    }
}

#[derive(Clone)]
pub(crate) struct Video {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
    cabinet: &'static Cabinet,
    layers: TileLayers<SecondBank>,
    /// The picture being drawn, as pens: colours are looked up when it is done.
    pens: Vec<u16>,
    /// The first raster line not drawn yet.
    next: usize,
    frame: Vec<u32>,
    sprites: SpriteBuffer,
    /// The sprite list, the offsets and whether the buffer shows them.
    drawn: Option<(Vec<u8>, [u16; 2])>,
}

/// What the board copies at the vertical blank for the next picture (P33).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Latched {
    pub objects: Vec<u8>,
    pub priority: u16,
}

impl Latched {
    pub(crate) fn new() -> Latched {
        Latched {
            objects: vec![0; OBJECT_BANK],
            priority: 0,
        }
    }
}

/// The graphics in the order the pictures use them.
fn unshuffle(rom: &[u8]) -> Vec<u8> {
    let units = SHUFFLED / 8;
    let mut ordered = vec![0; rom.len()];
    for (block, from) in ordered
        .as_chunks_mut::<SHUFFLED>()
        .0
        .iter_mut()
        .zip(rom.as_chunks::<SHUFFLED>().0)
    {
        for (n, unit) in block.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let at = ((n * 2) | (n / (units / 2))) % units * 8;
            unit.copy_from_slice(&from[at..at + 8]);
        }
    }
    ordered
}

/// The layers in drawing order, 0 for none, and for every sprite priority the combinations of layers (a bit for each)
/// that hide a sprite pixel (P34).
fn priorities(control: u16, register: u16) -> ([usize; 3], [u8; 8]) {
    let mut order: [u16; 4] = std::array::from_fn(|i| control >> (6 + 2 * i) & 3);
    let mut levels = order.map(|layer| register >> (4 * layer) & 0xF);
    for i in 0..3 {
        if order[i] == 0 {
            order[i] = std::mem::take(&mut order[i + 1]);
            levels[i] = levels[i + 1];
        }
    }
    // the combinations with layer 1, 2, 3 in them
    let with = [0xAA, 0xCC, 0xF0];
    let hiding = std::array::from_fn(|priority| {
        let covers = |n: usize| priority as u16 <= levels[n];
        if priority == 0 {
            return 0xFF;
        }
        if (0..3).all(covers) {
            return 0xFE;
        }
        // a lower layer does not count where one above it shows that has the smaller level
        (0..3).filter(|&n| covers(n)).fold(0, |all, n| {
            let beaten = (n + 1..3)
                .filter(|&above| levels[n] > levels[above])
                .fold(0, |b, above| b | with[above]);
            all | with[n] & !beaten
        })
    });
    ([order[0], order[1], order[2]].map(usize::from), hiding)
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

    pub(crate) fn new(gfx: &[u8], cabinet: &'static Cabinet) -> Video {
        Video {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            cabinet,
            layers: TileLayers::new(Gfx::new(&unshuffle(gfx)), SecondBank),
            pens: vec![BACKGROUND; WIDTH * HEIGHT],
            next: 0,
            frame: vec![0; WIDTH * HEIGHT],
            sprites: SpriteBuffer::default(),
            drawn: None,
        }
    }

    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        cps_video::rgb(&self.frame, self.cabinet.vertical)
    }

    /// The picture is complete: gives it the colours of this moment and starts the next one.
    pub(crate) fn finish(&mut self, chips: &Chips) {
        for (pixel, &pen) in self.frame.iter_mut().zip(&self.pens) {
            *pixel = chips.palette[usize::from(pen)];
        }
        self.next = 0;
    }

    /// Forgets the strips drawn so far.
    pub(crate) fn restart(&mut self) {
        self.next = 0;
    }

    /// Draws the raster lines not drawn yet that come before `end`, with the registers as they are.
    pub(crate) fn draw_to(&mut self, end: usize, bus: &Bus, latched: &Latched) {
        let first = self.next.max(TOP);
        let end = end.min(TOP + HEIGHT);
        self.next = self.next.max(end);
        if first >= end {
            return;
        }
        let offsets = [bus.output[output::X_OFFSET], bus.output[output::Y_OFFSET]];
        self.draw_sprites(&latched.objects, offsets);

        let chips = &bus.chips;
        let control = chips.cps_b[cps_b::LAYER_CONTROL / 2];
        let (order, hiding) = priorities(control, latched.priority);
        let shown = chips.shown(control, &cps_b::ENABLE);
        let flip = chips.flipped();
        let hides: [bool; 4] = std::array::from_fn(|layer| self.hides(layer as u32));
        let mut painter = self.layers.painter(chips);
        for y in first..end {
            // a flipped screen shows the lines from the other end, each from right to left
            let source = if flip { 255 - y } else { y };
            let pens = &mut self.pens[(y - TOP) * WIDTH..][..WIDTH];
            pens.fill(BACKGROUND);
            for (n, &layer) in order.iter().enumerate() {
                if layer != 0 && shown[layer - 1] && !hides[layer] {
                    put_layer(
                        pens,
                        painter.line(layer - 1, source),
                        1 << (ABOVE + n as u32),
                    );
                }
            }
            // the marks have to go even without the sprites
            let line = self.sprites.line(source - TOP);
            put_sprites(
                pens,
                if hides[0] { &[NO_SPRITE; WIDTH] } else { line },
                &hiding,
            );
            if flip {
                pens.reverse();
            }
        }
    }

    /// Draws the sprite list into its buffer: the last of the list is on top (P32).
    fn draw_sprites(&mut self, objects: &[u8], offsets: [u16; 2]) {
        if self
            .drawn
            .as_ref()
            .is_some_and(|(list, at)| *at == offsets && list == objects)
        {
            return;
        }
        self.drawn = Some((objects.to_vec(), offsets));
        self.sprites.clear();
        let entries = objects.as_chunks::<8>().0;
        let count = entries
            .iter()
            .position(|e| e[2] >= 0x80 || e[6] == 0xFF)
            .unwrap_or(entries.len());
        for entry in entries[..count].iter().rev() {
            let [x, y, code, attr]: [u16; 4] =
                std::array::from_fn(|n| u16::from_be_bytes([entry[2 * n], entry[2 * n + 1]]));
            let look = Look {
                flip_x: attr & 0x20 != 0,
                flip_y: attr & 0x40 != 0,
                colours: (x >> 13 << ABOVE) | ((attr & 0x1F) * 16),
            };
            let code = u32::from(code) | u32::from(y & 0x6000) << 3;
            let at = |value: u16, corner: usize, offset: u16| {
                let offset = if attr & 0x80 != 0 { 0 } else { offset };
                usize::from(value.wrapping_add(corner as u16).wrapping_sub(offset))
            };
            let (left, top) = (at(x, LEFT, offsets[0]), at(y, TOP, offsets[1]));
            // a block of up to 16 x 16 tiles, one code to the right and 16 codes down
            let (wide, high) = (u32::from(attr >> 8 & 15) + 1, u32::from(attr >> 12) + 1);
            for row in 0..high {
                let y = (top + row as usize * 16) & 0x3FF;
                if y >= TOP + HEIGHT {
                    continue;
                }
                let row_code = if look.flip_y { high - 1 - row } else { row };
                for column in 0..wide {
                    let x = (left + column as usize * 16) & 0x3FF;
                    let across = if look.flip_x {
                        code + wide - 1 - column
                    } else if look.flip_y {
                        code + column
                    } else {
                        code & !0xF | (code + column) & 0xF
                    };
                    self.sprites
                        .tile(self.layers.gfx(), across + 16 * row_code, x, y, look);
                }
            }
        }
    }
}

/// Puts one line of a tile layer over what is drawn, marking its pixels with `mark`.
fn put_layer(pens: &mut [u16], pixels: [&[u16]; 2], mark: u16) {
    let (left, right) = pens.split_at_mut(pixels[0].len());
    for (pens, pixels) in [(left, pixels[0]), (right, pixels[1])] {
        for (pen, &pixel) in pens.iter_mut().zip(pixels) {
            *pen = if pixel & CLEAR != 0 {
                *pen
            } else {
                *pen & !PEN | mark | pixel & COLOUR
            };
        }
    }
}

/// Puts one line of the sprites over the layers and takes the marks away. `hiding` has, for every sprite priority, a bit
/// for each combination of marks that hides the sprite.
fn put_sprites(pens: &mut [u16], sprites: &[u16], hiding: &[u8; 8]) {
    const { assert!(WIDTH.is_multiple_of(16)) };
    let parts = pens.as_chunks_mut::<16>().0.iter_mut();
    for (pens, sprites) in parts.zip(sprites.as_chunks::<16>().0) {
        if *sprites != [NO_SPRITE; 16] {
            for (pen, &sprite) in pens.iter_mut().zip(sprites) {
                let hidden = hiding[usize::from(sprite >> ABOVE & 7)] >> (*pen >> ABOVE) & 1 != 0;
                if sprite != NO_SPRITE && !hidden {
                    *pen = sprite;
                }
            }
        }
        for pen in pens {
            *pen &= PEN;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graphics_address_lines_are_turned_back() {
        let rom: Vec<u8> = (0..SHUFFLED as u32 / 8)
            .flat_map(|n| u64::from(n).to_le_bytes())
            .collect();
        let ordered = unshuffle(&rom);
        let unit = |n: usize| u64::from_le_bytes(ordered[n * 8..n * 8 + 8].try_into().unwrap());
        assert_eq!([0, 1, 2, 3].map(unit), [0, 2, 4, 6]);
        assert_eq!([0x2_0000, 0x2_0001, 0x3_FFFF].map(unit), [1, 3, 0x3_FFFF]);
    }

    /// The rule of fact P34 written out in the combinations of layers it hides behind.
    #[test]
    fn sprites_hide_behind_the_layers_with_a_higher_priority() {
        // scroll 1 at the bottom, then 3, then 2; the CPS1 sprite entry on top is dropped
        let control = 1 << 6 | 3 << 8 | 2 << 10;
        let (order, hiding) = priorities(control, 0x4620);
        assert_eq!(order, [1, 3, 2]);
        // levels 2 (scroll 1), 4 (scroll 3), 6 (scroll 2)
        assert_eq!(hiding[0], 0xFF);
        assert_eq!(hiding[2], 0xFE);
        assert_eq!(hiding[3], 0xFC);
        assert_eq!(hiding[5], 0xF0);
        assert_eq!(hiding[7], 0);
        // the lowest layer has the highest level: it hides a sprite only where no other layer shows
        let (_, hiding) = priorities(1 << 6 | 2 << 8 | 3 << 10, 0x2370);
        assert_eq!(hiding[3], 0x0E);
        assert_eq!(hiding[7], 0x02);
        // a sprite entry in the middle of the order is taken out
        let (order, _) = priorities(3 << 6 | 1 << 10 | 2 << 12, 0);
        assert_eq!(order, [3, 1, 2]);
    }
}
