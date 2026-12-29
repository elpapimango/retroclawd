//! The CPS1 picture: the three tile layers and the sprites, in the order the layer control register gives, with the
//! layer below the sprites able to hide them pen by pen (facts C10-C19). A whole frame is drawn at the vertical blank.

use cps_video::{
    BACKGROUND, CLEAR, COLOUR, GROUP, Gfx, HEIGHT, Look, NO_SPRITE, SpriteBuffer, TOP, TileLayers,
    WIDTH,
};

use crate::bus::{Bus, OBJECTS};
use crate::config::{Config, Mapper, SPRITES};

#[derive(Clone)]
pub(crate) struct Video {
    config: &'static Config,
    layers: TileLayers<&'static Mapper>,
    /// `0x00RRGGBB`.
    frame: Vec<u32>,
    sprites: SpriteBuffer,
}

/// One line being drawn.
struct Line {
    pens: [u16; WIDTH],
    /// The layer under the sprites, as its map has it; nothing until one is drawn there.
    under: Option<[u16; WIDTH]>,
    /// The pixels where it hides the sprite there; only those with a sprite are looked at.
    covers: [bool; WIDTH],
}

impl Video {
    pub(crate) fn new(gfx: &[u8], config: &'static Config) -> Video {
        Video {
            config,
            layers: TileLayers::new(Gfx::new(gfx), config.mapper),
            frame: vec![0; WIDTH * HEIGHT],
            sprites: SpriteBuffer::default(),
        }
    }

    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        cps_video::rgb(&self.frame, self.config.vertical)
    }

    pub(crate) fn draw(&mut self, bus: &Bus) {
        let chips = &bus.chips;
        let control = chips.cps_b[self.config.cps_b.layer_control / 2];
        let order: [u16; 4] = std::array::from_fn(|i| (control >> (6 + 2 * i)) & 3);
        let shown = chips.shown(control, &self.config.cps_b.enable);
        let flip = chips.flipped();
        if order.contains(&0) {
            self.draw_sprites(bus);
        }
        let priority = self.config.cps_b.priority.map(|at| chips.cps_b[at / 2]);
        // as long as a pen can say, so that looking one up needs no check
        let mut palette = [0; 0x1000];
        palette[..chips.palette.len()].copy_from_slice(&chips.palette);
        let mut painter = self.layers.painter(chips);
        for row in 0..HEIGHT {
            let mut line = Line {
                pens: [BACKGROUND; WIDTH],
                under: None,
                covers: [false; WIDTH],
            };
            for (i, &layer) in order.iter().enumerate() {
                if layer == 0 {
                    line.merge_sprites(self.sprites.line(row), &priority);
                } else if shown[usize::from(layer) - 1] {
                    let pixels = painter.line(usize::from(layer) - 1, TOP + row);
                    line.put(pixels, order.get(i + 1) == Some(&0));
                }
            }
            if flip {
                line.pens.reverse();
            }
            let to = if flip { HEIGHT - 1 - row } else { row } * WIDTH;
            for (pixel, &pen) in self.frame[to..to + WIDTH].iter_mut().zip(&line.pens) {
                *pixel = palette[usize::from(pen & 0xFFF)];
            }
        }
    }

    /// Draws every sprite of the list once: the first of the list is on top (C15).
    fn draw_sprites(&mut self, bus: &Bus) {
        self.sprites.clear();
        let count = last_object(&bus.objects).map_or(0, |l| l + 1);
        for &[x, y, code, attr] in bus.objects.as_chunks::<4>().0.iter().take(count) {
            let Some(first) = self.config.mapper.map(SPRITES, 1, u32::from(code)) else {
                continue;
            };
            let look = Look {
                flip_x: attr & 0x20 != 0,
                flip_y: attr & 0x40 != 0,
                colours: (attr & 0x1F) * 16,
            };
            // a block of up to 16 x 16 tiles, one code to the right and 16 codes down
            let blocked = attr & 0xFF00 != 0;
            let (wide, high) = if blocked {
                (u32::from(attr >> 8 & 15) + 1, u32::from(attr >> 12) + 1)
            } else {
                (1, 1)
            };
            for row in 0..high {
                let top = (usize::from(y) + row as usize * 16) & 0x1FF;
                let row_code = if look.flip_y { high - 1 - row } else { row };
                for column in 0..wide {
                    let left = (usize::from(x) + column as usize * 16) & 0x1FF;
                    let column_code = if look.flip_x {
                        wide - 1 - column
                    } else {
                        column
                    };
                    let tile = if blocked {
                        (first & !0xF) + ((first + column_code) & 0xF) + 16 * row_code
                    } else {
                        first
                    };
                    self.sprites.tile(self.layers.gfx(), tile, left, top, look);
                }
            }
        }
    }
}

impl Line {
    /// Puts one line of a tile layer over what is drawn.
    fn put(&mut self, pixels: [&[u16]; 2], under_sprites: bool) {
        let (left, right) = self.pens.split_at_mut(pixels[0].len());
        for (pens, pixels) in [(left, pixels[0]), (right, pixels[1])] {
            for (pen, &pixel) in pens.iter_mut().zip(pixels) {
                *pen = if pixel & CLEAR != 0 {
                    *pen
                } else {
                    pixel & COLOUR
                };
            }
        }
        if under_sprites {
            let (left, right) = self.under.insert([0; WIDTH]).split_at_mut(pixels[0].len());
            left.copy_from_slice(pixels[0]);
            right.copy_from_slice(pixels[1]);
        }
    }

    /// Puts the sprites of the line over what is drawn, except where the layer under them covers them. `priority` has
    /// a bit for every pen that does, a word for each priority group (C19).
    fn merge_sprites(&mut self, sprites: &[u16], priority: &[u16; 4]) {
        const { assert!(WIDTH.is_multiple_of(16)) };
        // a layer none of whose pens hides a sprite covers nothing
        let under = self.under.as_ref().filter(|_| *priority != [0; 4]);
        for (part, sprites) in sprites.as_chunks::<16>().0.iter().enumerate() {
            // most of a line has no sprites
            if *sprites == [NO_SPRITE; 16] {
                continue;
            }
            let covers = &mut self.covers.as_chunks_mut::<16>().0[part];
            if let Some(under) = under {
                for (cover, &pixel) in covers.iter_mut().zip(&under.as_chunks::<16>().0[part]) {
                    let hiding = priority[usize::from(pixel >> GROUP & 3)];
                    *cover |= hiding >> (pixel & 15) & 1 != 0;
                }
            }
            let pens = &mut self.pens.as_chunks_mut::<16>().0[part];
            for ((pen, &sprite), &cover) in pens.iter_mut().zip(sprites).zip(&*covers) {
                let shown = (sprite != NO_SPRITE) & !cover;
                *pen = if shown { sprite } else { *pen };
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
    use cps_video::cps_a;
    use std::sync::Arc;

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

    /// The whole picture, a pixel at a time, from the pixels of the layers and sprites (fact C19).
    fn reference(video: &Video, bus: &Bus) -> Vec<u32> {
        let chips = &bus.chips;
        let cps_b = &video.config.cps_b;
        let control = chips.cps_b[cps_b.layer_control / 2];
        let order: [usize; 4] = std::array::from_fn(|i| usize::from(control >> (6 + 2 * i)) & 3);
        let video_control = chips.cps_a[cps_a::VIDEO_CONTROL];
        let shown = |n: usize| control & cps_b.enable[n] != 0 && video_control & [!0, 4, 8][n] != 0;
        let mut painter = video.layers.painter(chips);
        let mut picture = Vec::new();
        for y in 0..HEIGHT {
            let layers: [Vec<u16>; 3] = std::array::from_fn(|n| painter.line(n, TOP + y).concat());
            picture.extend((0..WIDTH).map(|x| {
                let (mut pen, mut covered) = (BACKGROUND, false);
                for (i, &layer) in order.iter().enumerate() {
                    if layer == 0 {
                        let sprite = video.sprites.line(y)[x];
                        if sprite != NO_SPRITE && !covered {
                            pen = sprite;
                        }
                    } else if shown(layer - 1) {
                        let pixel = layers[layer - 1][x];
                        if pixel & CLEAR == 0 {
                            pen = pixel & COLOUR;
                        }
                        let group = usize::from(pixel >> GROUP & 3);
                        let hiding = chips.cps_b[cps_b.priority[group] / 2];
                        covered |= hiding >> (pixel & 15) & 1 != 0 && order.get(i + 1) == Some(&0);
                    }
                }
                chips.palette[usize::from(pen)]
            }));
        }
        if video_control & 0x8000 != 0 {
            picture.reverse();
        }
        picture
    }

    #[test]
    fn a_picture_is_its_layers_and_sprites_in_order() {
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
        bus.chips.gfx_ram.fill_with(|| noise.word() as u8);
        for frame in 0..24 {
            let chips = &mut bus.chips;
            chips.cps_a[cps_a::SCROLL..=cps_a::ROW_SCROLL].fill_with(|| noise.word());
            chips.cps_a[cps_a::VIDEO_CONTROL] = noise.word() | if frame % 4 != 0 { 0xC } else { 0 };
            for at in config.cps_b.priority {
                chips.cps_b[at / 2] = noise.word();
            }
            let enable = config.cps_b.enable.iter().fold(0, |all, bits| all | bits);
            chips.cps_b[config.cps_b.layer_control / 2] =
                noise.word() | if frame % 4 != 1 { enable } else { 0 };
            chips.palette.fill_with(|| noise.next() as u32 & 0xFF_FFFF);
            bus.objects.fill_with(|| noise.word() & 0x33FF);
            video.draw(&bus);
            assert!(video.frame == reference(&video, &bus), "frame {frame}");
        }
    }
}
