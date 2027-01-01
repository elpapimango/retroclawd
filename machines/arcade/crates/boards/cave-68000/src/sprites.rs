//! The 013 sprite chip: it draws the whole list into a picture once a frame (facts V20-V29).

use crate::config::{Cabinet, SpriteFormat};

/// Words of one list, of which the sprite RAM holds four.
pub(crate) const LIST: usize = 0x2000;
const WORDS: usize = 8;
/// Pixels of a unit of the sprites' size.
const UNIT: usize = 16;

/// The sprite chip's registers, as word indices.
pub(crate) mod reg {
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const BANK: usize = 4;
    pub const POSITIONS: usize = 5;
}
const FLIP: u16 = 0x8000;

/// Sign extends the lower ten bits.
fn ten_bits(value: i32) -> i32 {
    value << 22 >> 22
}

/// The sprites' pixels, a byte each, as many as a power of two.
#[derive(Clone)]
pub(crate) struct Pixels(Vec<[u8; UNIT]>);

impl Pixels {
    pub(crate) fn new(region: &[u8], format: SpriteFormat) -> Pixels {
        let first = usize::from(format == SpriteFormat::Four);
        let mut units: Vec<[u8; UNIT]> = region
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| std::array::from_fn(|n| b[n / 2] >> (4 * ((n + first) % 2)) & 15))
            .collect();
        units.resize(units.len().next_power_of_two(), [0; UNIT]);
        Pixels(units)
    }

    fn unit(&self, at: usize) -> &[u8; UNIT] {
        &self.0[at & (self.0.len() - 1)]
    }
}

/// One sprite, in pixels of the picture.
#[derive(Debug, Clone, Copy)]
struct Sprite {
    /// The first unit of its data.
    unit: usize,
    /// The priority and the palette, in the upper byte.
    colour: u16,
    x: i32,
    y: i32,
    flip: [bool; 2],
    size: [usize; 2],
    /// Picture pixels for a pixel of the data, in 256ths.
    zoom: [i32; 2],
}

const WHOLE: i32 = 0x100;

/// What draws a list.
pub(crate) struct Painter<'a> {
    pub cabinet: &'a Cabinet,
    pub pixels: &'a Pixels,
    pub registers: &'a [u16],
    /// The picture, a word a pixel: priority, palette and colour, 0 for none.
    pub picture: &'a mut [u16],
}

impl Painter<'_> {
    pub(crate) fn draw(&mut self, ram: &[u16]) {
        self.picture.fill(0);
        let bank = usize::from(self.registers[reg::BANK] & 3);
        let screen = &self.cabinet.screen;
        let shown = screen.shown.len();
        // the time the chip has for a frame
        let limit = if shown > 360 { 512 } else { 448 } * 272 * 2;
        let mut spent = 0;
        for entry in ram[bank * LIST..][..LIST].as_chunks::<WORDS>().0 {
            spent += 32;
            if spent > limit {
                return;
            }
            let (sprite, area) = if self.cabinet.sprites.plain_list {
                let sprite = self.plain(entry);
                let [w, h] = sprite.size;
                // one outside the picture takes no more time
                (sprite, if self.is_seen(&sprite) { w * h } else { 0 })
            } else {
                let sprite = self.zoomed(entry);
                let [w, h] = sprite.size;
                (sprite, w * h)
            };
            spent += area;
            if spent > limit {
                return;
            }
            if area != 0 && self.is_seen(&sprite) {
                self.place(sprite);
            }
        }
    }

    /// The size on the screen.
    fn extent(sprite: &Sprite) -> [i32; 2] {
        [0, 1].map(|n| sprite.size[n] as i32 * sprite.zoom[n] / WHOLE)
    }

    fn is_seen(&self, sprite: &Sprite) -> bool {
        let [w, h] = Self::extent(sprite);
        let screen = &self.cabinet.screen;
        !sprite.size.contains(&0)
            && sprite.x + w > 0
            && sprite.x < screen.width as i32
            && sprite.y + h > 0
            && sprite.y < screen.height as i32
    }

    fn sprite(attribute: u16, code: u16, size: u16) -> Sprite {
        let length = |bits: u16| usize::from(bits & 0x1F) * UNIT;
        Sprite {
            unit: (usize::from(attribute & 3) << 16 | usize::from(code)) * 256 / UNIT,
            colour: (attribute & 0x30) << 10 | attribute & 0x3F00,
            x: 0,
            y: 0,
            flip: [attribute & 8 != 0, attribute & 4 != 0],
            size: [length(size >> 8), length(size)],
            zoom: [WHOLE; 2],
        }
    }

    fn plain(&self, entry: &[u16]) -> Sprite {
        Sprite {
            x: ten_bits(entry[2].into()),
            y: ten_bits(entry[3].into()),
            ..Self::sprite(entry[0], entry[1], entry[4])
        }
    }

    fn zoomed(&self, entry: &[u16]) -> Sprite {
        let mut sprite = Self::sprite(entry[2], entry[3], entry[6]);
        sprite.zoom = [entry[4].into(), entry[5].into()];
        let fine = self.registers[reg::POSITIONS] & 0x3000 != 0;
        let extent = Self::extent(&sprite);
        let place = |n: usize| {
            let whole = sprite.size[n] as i32 * WHOLE;
            let zoomed = sprite.size[n] as i32 * sprite.zoom[n];
            // positions are in 256ths of a pixel, or in 64ths in the list
            let mut at = if fine {
                i32::from(entry[n]) << 2
            } else {
                i32::from(entry[n] & 0x3FF) << 8
            };
            if extent[n] <= 1 {
                at -= 0x80;
            }
            let turned = sprite.flip[n] && sprite.zoom[n] != WHOLE;
            ten_bits(if fine {
                let shift = if turned { whole - zoomed - 0x80 } else { 0 };
                (at + shift) >> 8
            } else {
                let shift = if turned {
                    sprite.size[n] as i32 - extent[n]
                } else {
                    0
                };
                (at >> 8) + shift
            })
        };
        let (x, y) = (place(0), place(1));
        Sprite { x, y, ..sprite }
    }

    /// Draws a sprite that is in the picture, turned with the whole picture where that is.
    fn place(&mut self, mut sprite: Sprite) {
        let [w, h] = Self::extent(&sprite);
        let screen = &self.cabinet.screen;
        if self.registers[reg::X] & FLIP != 0 {
            sprite.x = screen.width as i32 - sprite.x - w;
            sprite.flip[0] = !sprite.flip[0];
        }
        if self.registers[reg::Y] & FLIP != 0 {
            sprite.y = screen.height as i32 - sprite.y - h;
            sprite.flip[1] = !sprite.flip[1];
        }
        if sprite.zoom == [WHOLE; 2] {
            self.paint(&sprite);
        } else {
            self.paint_zoomed(&sprite);
        }
    }

    fn paint(&mut self, sprite: &Sprite) {
        let screen = &self.cabinet.screen;
        let (width, shown) = (screen.width, &screen.shown);
        let [units, rows] = [sprite.size[0] / UNIT, sprite.size[1]];
        for row in 0..rows {
            let y = sprite.y + row as i32;
            if !(0..screen.lines as i32).contains(&y) {
                continue;
            }
            let line = &mut self.picture[y as usize * width..][..width];
            let source = if sprite.flip[1] { rows - 1 - row } else { row };
            let first = sprite.unit + source * units;
            for n in 0..units {
                let x = sprite.x + (n * UNIT) as i32;
                if x + UNIT as i32 <= shown.start as i32 || x >= shown.end as i32 {
                    continue;
                }
                let at = if sprite.flip[0] { units - 1 - n } else { n };
                let mut pixels = *self.pixels.unit(first + at);
                if pixels == [0; UNIT] {
                    continue;
                }
                if sprite.flip[0] {
                    pixels.reverse();
                }
                if let Some(target) = usize::try_from(x)
                    .ok()
                    .and_then(|x| line.get_mut(x..x + UNIT))
                    && x >= shown.start as i32
                {
                    let target: &mut [u16; UNIT] = target.try_into().expect("as long");
                    for (to, pixel) in target.iter_mut().zip(pixels) {
                        let value = u16::from(pixel) | sprite.colour;
                        *to = if pixel == 0 { *to } else { value };
                    }
                } else {
                    for (i, &pixel) in pixels.iter().enumerate() {
                        let x = x + i as i32;
                        if pixel != 0 && shown.contains(&(x as usize)) {
                            line[x as usize] = u16::from(pixel) | sprite.colour;
                        }
                    }
                }
            }
        }
    }

    fn paint_zoomed(&mut self, sprite: &Sprite) {
        let screen = &self.cabinet.screen;
        let (width, shown) = (screen.width, &screen.shown);
        let [columns, rows] = sprite.size;
        // where each pixel of the data goes, by its column
        let places: Vec<i32> = (0..columns as i32)
            .map(|n| ((sprite.x << 8) + n * sprite.zoom[0]) >> 8)
            .collect();
        let start = places.partition_point(|&x| x < shown.start as i32);
        let end = places.partition_point(|&x| x < shown.end as i32);
        for row in 0..rows {
            let y = ((sprite.y << 8) + row as i32 * sprite.zoom[1]) >> 8;
            if !(0..screen.lines as i32).contains(&y) {
                continue;
            }
            let line = &mut self.picture[y as usize * width..][..width];
            let source = if sprite.flip[1] { rows - 1 - row } else { row };
            let first = sprite.unit + source * columns / UNIT;
            for n in start..end {
                let at = if sprite.flip[0] { columns - 1 - n } else { n };
                let pixel = self.pixels.unit(first + at / UNIT)[at % UNIT];
                if pixel != 0 {
                    line[places[n] as usize] = u16::from(pixel) | sprite.colour;
                }
            }
        }
    }
}
