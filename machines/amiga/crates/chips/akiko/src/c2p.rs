//! The chunky to planar converter at `$B80038` (fact AK8): eight longwords in (32 pixels of a byte each), eight longwords out, one per
//! bit plane.

use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct C2p {
    pixels: [u32; 8],
    /// The longword the next write fills and the next read returns (each counts by itself, modulo 8).
    written: u8,
    read: u8,
}

impl C2p {
    /// A write of the part of the longword `mask` covers; the count moves on with the last byte. A write starts the reads again at plane 0.
    pub fn write(&mut self, value: u32, mask: u32) {
        let p = &mut self.pixels[usize::from(self.written & 7)];
        *p = *p & !mask | value & mask;
        if mask & 0xFF != 0 {
            self.written = (self.written + 1) & 7;
        }
        self.read = 0;
    }

    /// The next plane; reading its last byte moves on. A read starts the writes again at pixel 0.
    pub fn read(&mut self, mask: u32) -> u32 {
        let plane = self.peek();
        if mask & 0xFF != 0 {
            self.read = (self.read + 1) & 7;
        }
        self.written = 0;
        plane
    }

    /// The plane the next read returns: bit 31 is pixel 0's bit.
    #[must_use]
    pub fn peek(&self) -> u32 {
        let plane = self.read & 7;
        self.pixels
            .iter()
            .flat_map(|l| l.to_be_bytes())
            .fold(0, |v, px| v << 1 | u32::from(px >> plane & 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = u32::MAX;

    #[test]
    fn pixels_0_to_31_come_out_as_the_reference_shows() {
        let mut c = C2p::default();
        for i in 0..8u32 {
            c.write(0x0001_0203 + i * 0x0404_0404, ALL);
        }
        let planes = [
            0x5555_5555,
            0x3333_3333,
            0x0F0F_0F0F,
            0x00FF_00FF,
            0x0000_FFFF,
            0,
            0,
            0,
        ];
        for turn in 0..2 {
            for (n, want) in planes.iter().enumerate() {
                assert_eq!(c.read(ALL), *want, "plane {n}, turn {turn}");
            }
        }
    }

    #[test]
    fn the_test_the_rom_runs_passes() {
        let mut c = C2p::default();
        for _ in 0..8 {
            c.write(0x5555_0000, ALL);
        }
        let got: Vec<u32> = (0..8).map(|_| c.read(ALL)).collect();
        assert_eq!(
            got,
            [
                0xCCCC_CCCC,
                0,
                0xCCCC_CCCC,
                0,
                0xCCCC_CCCC,
                0,
                0xCCCC_CCCC,
                0
            ]
        );
    }

    #[test]
    fn two_word_accesses_are_one_longword_access() {
        let (mut a, mut b) = (C2p::default(), C2p::default());
        for i in 0..8u32 {
            let v = i.wrapping_mul(0x1234_5679);
            a.write(v, ALL);
            b.write(v, 0xFFFF_0000);
            b.write(v, 0xFFFF);
        }
        for _ in 0..8 {
            let hi = b.read(0xFFFF_0000) & 0xFFFF_0000;
            assert_eq!(a.read(ALL), hi | b.read(0xFFFF) & 0xFFFF);
        }
    }
}
