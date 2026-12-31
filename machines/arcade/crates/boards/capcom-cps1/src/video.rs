//! The CPS1 picture: the three tile layers and the sprites, in the order the layer control register gives, with the
//! layer below the sprites able to hide them pen by pen (facts C10-C19), and the star fields behind them all (C51). A
//! whole frame is drawn at the vertical blank, except on the one board with a raster interrupt.

use std::sync::Arc;

use cps_video::{
    BACKGROUND, CLEAR, COLOUR, GROUP, Gfx, HEIGHT, LEFT, Look, NO_SPRITE, SpriteBuffer, TOP,
    TileLayers, WIDTH,
};

use crate::bus::{Bus, OBJECTS};
use crate::config::{Config, Mapper, SPRITES};

#[derive(Clone)]
pub(crate) struct Video {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    pub hidden_layers: u32,
    config: Config,
    layers: TileLayers<&'static Mapper>,
    /// `0x00RRGGBB`.
    frame: Vec<u32>,
    sprites: SpriteBuffer,
    /// The two star fields, nearest first: a star's place in its 32 pixels and its colour, 256 to a column.
    stars: Option<Arc<[Vec<u8>; 2]>>,
    /// What is behind the layers while a picture with stars is drawn.
    sky: Vec<u16>,
    /// The lines drawn before the vertical blank, and their pens: they get the colours of the blank.
    drawn: usize,
    pens: Vec<u16>,
}

/// Stars in a field: 16 columns, 32 pixels apart, of 256.
const STARS: usize = 0x1000;
/// The byte of a place without a star.
const NO_STAR: u8 = 0x0F;
/// The first colour of each field, and its scroll registers.
const STAR_COLOURS: [u16; 2] = [0x800, 0xA00];
const STAR_SCROLL: usize = 12;

/// One line being drawn.
struct Line {
    pens: [u16; WIDTH],
    /// The layer under the sprites, as its map has it; nothing until one is drawn there.
    under: Option<[u16; WIDTH]>,
    /// The pixels where it hides the sprite there; only those with a sprite are looked at.
    covers: [bool; WIDTH],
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

    pub(crate) fn new(gfx: &[u8], config: Config) -> Video {
        let stars = config.stars.and_then(|at| {
            let fields = gfx.get(at..at + 8 * STARS)?.as_chunks::<8>().0;
            Some(Arc::new(
                [0, 4].map(|n| fields.iter().map(|f| f[n]).collect()),
            ))
        });
        Video {
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            config,
            layers: TileLayers::new(Gfx::new(gfx), config.mapper),
            frame: vec![0; WIDTH * HEIGHT],
            sprites: SpriteBuffer::default(),
            stars,
            sky: Vec::new(),
            drawn: 0,
            pens: Vec::new(),
        }
    }

    pub(crate) fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        cps_video::rgb(&self.frame, self.config.vertical)
    }

    /// Draws the picture's lines above the line `end` of the raster that are not drawn yet, as the board is now.
    pub(crate) fn draw_to(&mut self, end: usize, bus: &Bus) {
        let end = end.clamp(TOP, TOP + HEIGHT) - TOP;
        if self.drawn < end {
            self.pens.resize(WIDTH * HEIGHT, BACKGROUND);
            let mut pens = std::mem::take(&mut self.pens);
            self.draw(bus, self.drawn..end, |to, line| {
                pens[to..to + WIDTH].copy_from_slice(line);
            });
            self.pens = pens;
            self.drawn = end;
        }
    }

    /// Draws the rest of the picture at the vertical blank; it is the `number`th.
    pub(crate) fn finish(&mut self, bus: &Bus, number: u64) {
        // as long as a pen can say, so that looking one up needs no check
        let mut palette = [0; 0x1000];
        palette[..bus.chips.palette.len()].copy_from_slice(&bus.chips.palette);
        let mut frame = std::mem::take(&mut self.frame);
        let mut colour = |to: usize, pens: &[u16]| {
            for (pixel, &pen) in frame[to..to + WIDTH].iter_mut().zip(pens) {
                *pixel = palette[usize::from(pen & 0xFFF)];
            }
        };
        let drawn = std::mem::take(&mut self.drawn);
        for (row, pens) in self.pens.chunks(WIDTH).take(drawn).enumerate() {
            colour(row * WIDTH, pens);
        }
        self.draw_sky(bus, number);
        self.draw(bus, drawn..HEIGHT, colour);
        self.frame = frame;
    }

    /// Puts the star fields that are on into `sky`; none leave it empty.
    fn draw_sky(&mut self, bus: &Bus, number: u64) {
        self.sky.clear();
        if self.hides(4) {
            return;
        }
        let Some(stars) = &self.stars else {
            return;
        };
        let chips = &bus.chips;
        let control = chips.cps_b[self.config.cps_b.layer_control / 2];
        // a flipped picture is turned round when it is done, but its stars are one place further on
        let turned = usize::from(chips.flipped());
        for field in [1, 0] {
            // the switches are the other way round
            if control & self.config.cps_b.stars[1 - field] == 0 {
                continue;
            }
            self.sky.resize(WIDTH * HEIGHT, BACKGROUND);
            let scroll = |n: usize| usize::from(chips.cps_a[STAR_SCROLL + 2 * field + n]);
            for (n, &star) in stars[field].iter().enumerate() {
                if star & 0x1F == NO_STAR {
                    continue;
                }
                let x = (n / 256 * 32 + usize::from(star & 0x1F)).wrapping_sub(scroll(0)) & 0x1FF;
                let y = (n % 256).wrapping_sub(scroll(1)) & 0xFF;
                // its colours take turns
                let turns = if star & 0x80 != 0 { 15 } else { 16 };
                let pen = u16::from(star & 0xE0) / 2 + (number / 16 % turns) as u16;
                let place = |at: usize, first: usize, size: usize| {
                    at.checked_sub(first + turned).filter(|&at| at < size)
                };
                if let (Some(x), Some(y)) = (place(x, LEFT, WIDTH), place(y, TOP, HEIGHT)) {
                    self.sky[y * WIDTH + x] = STAR_COLOURS[field] + pen;
                }
            }
        }
    }

    /// Draws the `rows` of the picture and gives each to `put` with its place in the frame.
    fn draw(
        &mut self,
        bus: &Bus,
        rows: std::ops::Range<usize>,
        mut put: impl FnMut(usize, &[u16]),
    ) {
        let chips = &bus.chips;
        let control = chips.cps_b[self.config.cps_b.layer_control / 2];
        let order: [u16; 4] = std::array::from_fn(|i| (control >> (6 + 2 * i)) & 3);
        let shown = chips.shown(control, &self.config.cps_b.enable);
        let flip = chips.flipped();
        let hides: [bool; 4] = std::array::from_fn(|layer| self.hides(layer as u32));
        if order.contains(&0) {
            self.draw_sprites(bus);
        }
        let priority = self.config.cps_b.priority;
        let priority = priority.map_or([0; 4], |at| at.map(|at| chips.cps_b[at / 2]));
        let mut painter = self.layers.painter(chips);
        for shown_row in rows {
            let row = if flip {
                HEIGHT - 1 - shown_row
            } else {
                shown_row
            };
            let mut line = Line {
                pens: [BACKGROUND; WIDTH],
                under: None,
                covers: [false; WIDTH],
            };
            if let Some(sky) = self.sky.get(row * WIDTH..(row + 1) * WIDTH) {
                line.pens.copy_from_slice(sky);
            }
            for (i, &layer) in order.iter().enumerate() {
                if hides[usize::from(layer)] {
                    continue;
                }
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
            put(shown_row * WIDTH, &line.pens);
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
                        let hiding = chips.cps_b[cps_b.priority.unwrap()[group] / 2];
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
        let mut bus = Bus::new(Arc::new(Vec::new()), &config);
        let mut video = Video::new(&gfx, config);
        bus.chips.gfx_ram.fill_with(|| noise.word() as u8);
        for frame in 0..24_u64 {
            let chips = &mut bus.chips;
            chips.cps_a[cps_a::SCROLL..=cps_a::ROW_SCROLL].fill_with(|| noise.word());
            chips.cps_a[cps_a::VIDEO_CONTROL] = noise.word() | if frame % 4 != 0 { 0xC } else { 0 };
            for at in config.cps_b.priority.unwrap() {
                chips.cps_b[at / 2] = noise.word();
            }
            let enable = config.cps_b.enable.iter().fold(0, |all, bits| all | bits);
            chips.cps_b[config.cps_b.layer_control / 2] =
                noise.word() | if frame % 4 != 1 { enable } else { 0 };
            chips.palette.fill_with(|| noise.next() as u32 & 0xFF_FFFF);
            bus.objects.fill_with(|| noise.word() & 0x33FF);
            // in one piece or in three, a picture is the same
            if frame % 3 == 0 {
                video.draw_to(TOP + 7, &bus);
                video.draw_to(TOP + 100, &bus);
            }
            video.finish(&bus, frame);
            assert!(video.frame == reference(&video, &bus), "frame {frame}");
        }
    }
}
