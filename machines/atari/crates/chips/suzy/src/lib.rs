//! Suzy, the Lynx's sprite and arithmetic chip.
//! Source: Epyx's "Handy" hardware notes as transcribed at <http://www.monlynx.de/lynx/hardware.html> (register
//! map), `lynx6.html` (sprite engine, with its data format figure) and `lynx9.html` (multiply and divide).
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const WIDTH: i32 = 160;
pub const HEIGHT: i32 = 102;

// word registers, by index (address / 2)
const HOFF: usize = 2;
const VOFF: usize = 3;
const VIDBAS: usize = 4;
const COLLBAS: usize = 5;
const SCBNEXT: usize = 8;
const SPRDLINE: usize = 9;
const HPOSSTRT: usize = 10;
const VPOSSTRT: usize = 11;
const SPRHSIZ: usize = 12;
const SPRVSIZ: usize = 13;
const STRETCH: usize = 14;
const TILT: usize = 15;
const COLLOFF: usize = 18;
const HSIZOFF: usize = 20;
const VSIZOFF: usize = 21;
const SCBADR: usize = 22;

/// The most sprites and lines one start may process, so that a list which loops ends.
const SPRITE_LIMIT: u32 = 4096;
const TICK_LIMIT: u64 = 4_000_000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Suzy {
    words: [u16; 24],
    /// `$FC52-$FC6F`, the arithmetic registers.
    math: [u8; 32],
    sprctl0: u8,
    sprctl1: u8,
    sprcoll: u8,
    sprsys: u8,
    sprgo: u8,
    bus_enable: u8,
    pens: [u8; 8],
    /// Signs taken off the factors of a signed multiply.
    negative: [bool; 2],
    overflow: bool,
}

impl Default for Suzy {
    fn default() -> Self {
        let mut words = [0; 24];
        words[HSIZOFF] = 0x7f;
        words[VSIZOFF] = 0x7f;
        Self {
            words,
            math: [0; 32],
            sprctl0: 0,
            sprctl1: 0,
            sprcoll: 0,
            sprsys: 0,
            sprgo: 0,
            bus_enable: 0,
            pens: [0; 8],
            negative: [false; 2],
            overflow: false,
        }
    }
}

// offsets into the arithmetic registers from $FC52
const D: usize = 0;
const C: usize = 1;
const B: usize = 2;
const A: usize = 3;
const P: usize = 4;
const N: usize = 5;
const H: usize = 14;
const G: usize = 15;
const F: usize = 16;
const E: usize = 17;
const M: usize = 26;
const L: usize = 27;
const K: usize = 28;
const J: usize = 29;

impl Suzy {
    /// A register read; the joystick, switches and cartridge ports belong to the machine.
    pub fn read(&self, address: u8) -> u8 {
        match address {
            0x00..=0x2f => (self.words[usize::from(address >> 1)] >> ((address & 1) * 8)) as u8,
            0x52..=0x6f => self.math[usize::from(address - 0x52)],
            0x88 => 0x01,
            // arithmetic and sprites are finished by the time the CPU can ask
            0x92 => (self.sprsys & 0x18) | u8::from(self.overflow) << 6,
            _ => 0xff,
        }
    }

    pub fn write(&mut self, address: u8, value: u8) {
        match address {
            0x00..=0x2f => {
                let word = &mut self.words[usize::from(address >> 1)];
                // writing a low byte clears the high one
                *word = if address & 1 == 0 {
                    u16::from(value)
                } else {
                    *word & 0x00ff | u16::from(value) << 8
                };
            }
            0x52..=0x6f => self.write_math(usize::from(address - 0x52), value),
            0x80 => self.sprctl0 = value,
            0x81 => self.sprctl1 = value,
            0x82 => self.sprcoll = value,
            0x90 => self.bus_enable = value & 1,
            0x91 => self.sprgo = value & 5,
            0x92 => self.sprsys = value,
            _ => {}
        }
    }

    fn write_math(&mut self, at: usize, value: u8) {
        self.math[at] = value;
        match at {
            D | B | H | F => self.math[at + 1] = 0,
            P => self.math[N] = 0,
            K => self.math[J] = 0,
            M => {
                self.math[L] = 0;
                self.overflow = false;
            }
            _ => {}
        }
        let signed = self.sprsys & 0x80 != 0;
        if signed && (at == A || at == C) {
            let low = if at == A { B } else { D };
            let word = u16::from_le_bytes([self.math[low], value]);
            // the chip tests bit 15 of the value less one, so it takes 0 for negative and $8000 for positive
            let negative = word.wrapping_sub(1) & 0x8000 != 0;
            self.negative[usize::from(at == A)] = negative;
            if negative {
                [self.math[low], self.math[at]] = word.wrapping_neg().to_le_bytes();
            }
        }
        if at == A {
            self.multiply();
        }
        if at == E {
            self.divide();
        }
    }

    fn math_word(&self, low: usize) -> u16 {
        u16::from_le_bytes([self.math[low], self.math[low + 1]])
    }

    fn set_math(&mut self, at: usize, value: u32) {
        self.math[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn multiply(&mut self) {
        let mut product = u32::from(self.math_word(B)) * u32::from(self.math_word(D));
        if self.sprsys & 0x80 != 0 && self.negative[0] != self.negative[1] {
            product = product.wrapping_neg();
        }
        self.set_math(H, product);
        if self.sprsys & 0x40 != 0 {
            let total =
                u32::from_le_bytes([self.math[M], self.math[L], self.math[K], self.math[J]]);
            let (sum, carry) = total.overflowing_add(product);
            self.overflow |= carry;
            self.set_math(M, sum);
        }
    }

    fn divide(&mut self) {
        let dividend = u32::from_le_bytes([self.math[H], self.math[G], self.math[F], self.math[E]]);
        let divisor = u32::from(self.math_word(P));
        let (quotient, remainder) = match divisor {
            0 => (u32::MAX, 0),
            d => (dividend / d, dividend % d),
        };
        self.overflow = divisor == 0;
        self.set_math(D, quotient);
        self.set_math(M, remainder);
    }

    /// Whether the sprite engine is ready to take the bus.
    pub fn started(&self) -> bool {
        self.sprgo & 1 != 0 && self.bus_enable != 0
    }

    /// Paints the sprite list and returns the ticks the bus was busy.
    pub fn run(&mut self, ram: &mut [u8]) -> u64 {
        let mut ticks = 0;
        let mut count = 0;
        while self.words[SCBNEXT] >> 8 != 0 && count < SPRITE_LIMIT && ticks < TICK_LIMIT {
            count += 1;
            ticks += self.sprite(ram);
        }
        self.sprgo &= !1;
        ticks
    }

    fn sprite(&mut self, ram: &mut [u8]) -> u64 {
        let byte = |ram: &[u8], at: u16| ram[usize::from(at)];
        let word = |ram: &[u8], at: u16| {
            u16::from_le_bytes([byte(ram, at), byte(ram, at.wrapping_add(1))])
        };
        let scb = self.words[SCBNEXT];
        self.words[SCBADR] = scb;
        self.sprctl0 = byte(ram, scb);
        self.sprctl1 = byte(ram, scb.wrapping_add(1));
        self.sprcoll = byte(ram, scb.wrapping_add(2));
        self.words[SCBNEXT] = word(ram, scb.wrapping_add(3));
        if self.sprctl1 & 4 != 0 {
            return 30;
        }
        self.words[SPRDLINE] = word(ram, scb.wrapping_add(5));
        self.words[HPOSSTRT] = word(ram, scb.wrapping_add(7));
        self.words[VPOSSTRT] = word(ram, scb.wrapping_add(9));
        let mut at = scb.wrapping_add(11);
        let depth = self.sprctl1 >> 4 & 3;
        let reload: &[usize] = match depth {
            0 => &[],
            1 => &[SPRHSIZ, SPRVSIZ],
            2 => &[SPRHSIZ, SPRVSIZ, STRETCH],
            _ => &[SPRHSIZ, SPRVSIZ, STRETCH, TILT],
        };
        for &register in reload {
            self.words[register] = word(ram, at);
            at = at.wrapping_add(2);
        }
        if self.sprctl1 & 8 == 0 {
            for i in 0..8 {
                self.pens[usize::from(i)] = byte(ram, at.wrapping_add(i));
            }
        }
        let mut paint = Paint {
            kind: self.sprctl0 & 7,
            number: self.sprcoll & 15,
            collide: self.sprcoll & 0x20 == 0
                && self.sprsys & 0x20 == 0
                && !matches!(self.sprctl0 & 7, 1 | 5),
            video: self.words[VIDBAS],
            collision: self.words[COLLBAS],
            highest: 0,
            seen: false,
        };
        let mut ticks = 100;
        let bpp = u32::from(self.sprctl0 >> 6) + 1;
        let literal = self.sprctl1 & 0x80 != 0;
        // the quadrants in painting order as (left, up): down/right, up/right, up/left, down/left
        const QUADRANTS: [(bool, bool); 4] =
            [(false, false), (false, true), (true, true), (true, false)];
        let first = (self.sprctl1 & 1 != 0, self.sprctl1 & 2 != 0);
        let start = QUADRANTS.iter().position(|&q| q == first).unwrap_or(0);
        let flip = (self.sprctl0 & 0x20 != 0, self.sprctl0 & 0x10 != 0);
        let origin_x = self.words[HPOSSTRT].wrapping_sub(self.words[HOFF]) as i16;
        let origin_y = self.words[VPOSSTRT].wrapping_sub(self.words[VOFF]) as i16;
        let mut quadrant = 0;
        // the direction of the first quadrant, from which the others keep one pixel away
        let (first_left, first_up) = (first.0 ^ flip.0, first.1 ^ flip.1);
        let mut lines = 0u32;
        'quadrants: while quadrant < 4 {
            let (left, up) = QUADRANTS[(start + quadrant) % 4];
            let (left, up) = (left ^ flip.0, up ^ flip.1);
            let dx = if left { -1 } else { 1 };
            let dy = if up { -1 } else { 1 };
            let mut x = i32::from(origin_x) + if left != first_left { dx } else { 0 };
            let mut y = i32::from(origin_y) + if up != first_up { dy } else { 0 };
            let mut tilt = 0u16;
            let mut tall = if up { 0 } else { self.words[VSIZOFF] & 0xff };
            loop {
                lines += 1;
                if lines > SPRITE_LIMIT || ticks >= TICK_LIMIT {
                    break 'quadrants;
                }
                let line = self.words[SPRDLINE];
                let offset = byte(ram, line);
                ticks += 8;
                match offset {
                    0 => break 'quadrants,
                    1 => {
                        self.words[SPRDLINE] = line.wrapping_add(1);
                        quadrant += 1;
                        continue 'quadrants;
                    }
                    _ => {}
                }
                self.words[SPRDLINE] = line.wrapping_add(u16::from(offset));
                tall = tall.wrapping_add(self.words[SPRVSIZ]);
                let height = tall >> 8;
                tall &= 0xff;
                for _ in 0..height {
                    let wide = if left { 0 } else { self.words[HSIZOFF] & 0xff };
                    let data = Line {
                        at: line.wrapping_add(1),
                        bits: (u32::from(offset) - 1) * 8,
                        used: 0,
                    };
                    ticks += self.line(ram, &mut paint, data, (x, y, dx), wide, bpp, literal);
                    y += dy;
                    if depth >= 2 {
                        self.words[SPRHSIZ] = self.words[SPRHSIZ].wrapping_add(self.words[STRETCH]);
                        if self.sprsys & 0x10 != 0 {
                            self.words[SPRVSIZ] =
                                self.words[SPRVSIZ].wrapping_add(self.words[STRETCH]);
                        }
                    }
                    if depth == 3 {
                        tilt = tilt.wrapping_add(self.words[TILT]);
                        x += i32::from((tilt >> 8) as u8 as i8);
                        tilt &= 0xff;
                    }
                    if ticks >= TICK_LIMIT {
                        break 'quadrants;
                    }
                }
            }
        }
        // the depository: the highest number met, and whether the sprite was never on the screen
        let everon = self.sprgo & 4 != 0;
        if paint.collide || everon {
            let depository = scb.wrapping_add(self.words[COLLOFF]);
            let mut result = if paint.collide { paint.highest } else { 0 };
            if everon && !paint.seen {
                result |= 0x80;
            }
            ram[usize::from(depository)] = result;
        }
        ticks
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &self,
        ram: &mut [u8],
        paint: &mut Paint,
        mut data: Line,
        (mut x, y, dx): (i32, i32, i32),
        mut wide: u16,
        bpp: u32,
        literal: bool,
    ) -> u64 {
        let mut ticks = 0;
        let mut put = |ram: &mut [u8], index: u8| {
            wide = wide.wrapping_add(self.words[SPRHSIZ]);
            let width = wide >> 8;
            wide &= 0xff;
            let pair = self.pens[usize::from(index >> 1)];
            let pen = if index & 1 == 0 { pair >> 4 } else { pair & 15 };
            // every step costs time, on the screen or off it, so that the limit on a sprite list bounds the work
            for _ in 0..width {
                if (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y) {
                    paint.pixel(ram, x as usize, y as usize, pen);
                    ticks += 1;
                }
                x += dx;
                ticks += 1;
            }
            ticks += 1;
        };
        if literal {
            while let Some(index) = data.take(ram, bpp) {
                put(ram, index);
            }
        } else {
            while let Some(header) = data.take(ram, 5) {
                let count = header & 15;
                if header & 16 != 0 {
                    for _ in 0..=count {
                        let Some(index) = data.take(ram, bpp) else {
                            break;
                        };
                        put(ram, index);
                    }
                } else {
                    // a packed header of zero ends the line
                    if count == 0 {
                        break;
                    }
                    let Some(index) = data.take(ram, bpp) else {
                        break;
                    };
                    for _ in 0..=count {
                        put(ram, index);
                    }
                }
            }
        }
        ticks
    }

    /// The console is held the other way round when this is clear; it swaps the joypad's directions.
    pub fn left_handed(&self) -> bool {
        self.sprsys & 0x08 != 0
    }

    pub fn valid(&self) -> bool {
        self.sprgo & !5 == 0
    }
}

/// One line of sprite data, read bit by bit from the top of each byte.
struct Line {
    at: u16,
    bits: u32,
    used: u32,
}

impl Line {
    fn take(&mut self, ram: &[u8], count: u32) -> Option<u8> {
        if self.used + count > self.bits {
            return None;
        }
        let mut value = 0;
        for _ in 0..count {
            let byte = ram[usize::from(self.at.wrapping_add((self.used / 8) as u16))];
            value = value << 1 | (byte >> (7 - self.used % 8) & 1);
            self.used += 1;
        }
        Some(value)
    }
}

struct Paint {
    kind: u8,
    number: u8,
    collide: bool,
    video: u16,
    collision: u16,
    highest: u8,
    seen: bool,
}

impl Paint {
    /// The byte and bit position of a pixel in a buffer of 80 bytes a line.
    fn nibble(base: u16, x: usize, y: usize) -> (usize, u32) {
        let at = usize::from(base.wrapping_add((y * 80 + x / 2) as u16));
        (at, if x & 1 == 0 { 4 } else { 0 })
    }

    fn pixel(&mut self, ram: &mut [u8], x: usize, y: usize, pen: u8) {
        self.seen = true;
        // types: 0 background-shadow, 1 background, 2 boundary-shadow, 3 boundary, 4 normal, 5 non-colliding,
        // 6 exclusive-or, 7 shadow
        let opaque = match self.kind {
            0 | 1 => true,
            2 | 3 => pen != 0 && pen != 15,
            _ => pen != 0,
        };
        let (at, shift) = Self::nibble(self.video, x, y);
        if opaque {
            if self.kind == 6 {
                ram[at] ^= pen << shift;
            } else {
                ram[at] = ram[at] & !(15 << shift) | pen << shift;
            }
        }
        if !self.collide {
            return;
        }
        // the shadow circuit is inverted: pen E does not collide in types 0, 2, 6 and 7
        let hits = match self.kind {
            0 => pen != 14,
            2 | 6 | 7 => pen != 0 && pen != 14,
            _ => pen != 0,
        };
        if hits {
            let (at, shift) = Self::nibble(self.collision, x, y);
            if self.kind != 0 {
                self.highest = self.highest.max(ram[at] >> shift & 15);
            }
            ram[at] = ram[at] & !(15 << shift) | self.number << shift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(suzy: &mut Suzy, at: u8, value: u16) {
        suzy.write(at, value as u8);
        suzy.write(at + 1, (value >> 8) as u8);
    }

    #[test]
    fn multiply_accumulates_and_divide_leaves_a_remainder() {
        let mut suzy = Suzy::default();
        suzy.write(0x92, 0x40);
        suzy.write(0x6c, 0);
        suzy.write(0x6e, 0);
        for _ in 0..2 {
            word(&mut suzy, 0x52, 1000);
            word(&mut suzy, 0x54, 300);
        }
        let read = |s: &Suzy, at: [u8; 4]| u32::from_le_bytes(at.map(|a| s.read(a)));
        assert_eq!(read(&suzy, [0x60, 0x61, 0x62, 0x63]), 300_000);
        assert_eq!(read(&suzy, [0x6c, 0x6d, 0x6e, 0x6f]), 600_000);
        word(&mut suzy, 0x56, 7);
        word(&mut suzy, 0x60, 100);
        word(&mut suzy, 0x62, 0);
        assert_eq!(read(&suzy, [0x52, 0x53, 0x54, 0x55]), 14);
        assert_eq!(suzy.read(0x6c), 2);
    }

    #[test]
    fn a_scaled_sprite_paints_and_reports_what_it_hit() {
        let mut ram = vec![0u8; 0x1_0000];
        // one line: a literal packet of the pixels 1 and 2, then the end of the sprite; 4 bits a pixel
        ram[0x2000..0x2004].copy_from_slice(&[3, 0x88, 0x90, 0]);
        let scb = [0xc4, 0x10, 3, 0, 0, 0, 0x20, 10, 0, 5, 0, 0, 2, 0, 1];
        ram[0x1000..0x100f].copy_from_slice(&scb);
        ram[0x100f..0x1017].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
        // something with number 9 is already there
        ram[0x8000 + 5 * 80 + 6] = 0x90;
        let mut suzy = Suzy::default();
        word(&mut suzy, 0x08, 0x4000);
        word(&mut suzy, 0x0a, 0x8000);
        word(&mut suzy, 0x10, 0x1000);
        word(&mut suzy, 0x24, 0x17);
        suzy.write(0x90, 1);
        suzy.write(0x91, 1);
        assert!(suzy.started());
        suzy.run(&mut ram);
        // pen 1 twice from x 10, then pen 2 twice
        assert_eq!(ram[0x4000 + 5 * 80 + 5..][..2], [0x11, 0x22]);
        assert_eq!(ram[0x1017], 9);
        assert!(!suzy.started());
    }
}
