//! MARIA, the Atari 7800's video chip: display lists, the line RAM and the colour registers.
//! Source: "7800 Software Guide" (<https://7800.8bitdev.org/index.php/7800_Software_Guide>): the display list and
//! display list list formats, the six graphics modes and appendix 3, DMA timing.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;

/// Cells of the line RAM; a cell is two pixels wide on the 320-pixel line.
pub const CELLS: usize = 160;
/// MARIA cycles in a line.
pub const LINE_CYCLES: u32 = 454;
/// The cycle of a line at which DMA starts.
pub const DMA_START: u32 = 28;
/// A display list that asks for more than the line has is cut off here.
const DMA_LIMIT: u32 = LINE_CYCLES - DMA_START - 8;

/// One line of the line RAM: bits 4-2 the palette, bits 1-0 the colour.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line(#[serde(with = "BigArray")] pub [u8; CELLS]);

impl Default for Line {
    fn default() -> Self {
        Self([0; CELLS])
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Maria {
    /// Registers `$20-$3F`.
    registers: [u8; 32],
    /// The next entry of the display list list.
    dll: u16,
    /// The zone's display list, its line counter (counting down to 0) and its flags.
    dl: u16,
    offset: u8,
    holey16: bool,
    holey8: bool,
    /// The write mode of the last long header.
    write_mode: bool,
    /// The line being shown and the one DMA is building.
    pub shown: Line,
    built: Line,
}

/// What a line's DMA did.
#[derive(Clone, Copy, Default)]
pub struct Dma {
    /// MARIA cycles the CPU is halted.
    pub cycles: u32,
    /// An interrupt is due when DMA ends.
    pub interrupt: bool,
}

impl Maria {
    pub fn register(&self, address: u8) -> u8 {
        self.registers[usize::from(address & 31)]
    }
    pub fn write(&mut self, address: u8, value: u8) {
        self.registers[usize::from(address & 31)] = value;
    }

    /// Whether the control register asks for DMA.
    pub fn dma_on(&self) -> bool {
        self.register(0x3c) & 0x60 == 0x40
    }

    /// The end of a line's display: what was built becomes what is shown.
    pub fn swap(&mut self) {
        self.shown = self.built;
        self.built = Line::default();
    }

    /// Reads the display list list's next entry; returns its interrupt flag.
    fn zone(&mut self, read: &mut impl FnMut(u16) -> u8) -> bool {
        let first = read(self.dll);
        let high = read(self.dll.wrapping_add(1));
        let low = read(self.dll.wrapping_add(2));
        self.dll = self.dll.wrapping_add(3);
        self.dl = u16::from_be_bytes([high, low]);
        self.offset = first & 15;
        self.holey16 = first & 0x40 != 0;
        self.holey8 = first & 0x20 != 0;
        first & 0x80 != 0
    }

    /// The DMA of one line. `first` marks the first line of the frame.
    pub fn line(&mut self, first: bool, read: &mut impl FnMut(u16) -> u8) -> Dma {
        let mut dma = Dma::default();
        if !self.dma_on() {
            return dma;
        }
        if first {
            self.dll = u16::from_be_bytes([self.register(0x2c), self.register(0x30)]);
            dma.interrupt = self.zone(read);
            dma.cycles += 8;
        }
        let last = self.offset == 0;
        dma.cycles += if last { 24 } else { 16 };
        let mut header = self.dl;
        while dma.cycles < DMA_LIMIT {
            let low = read(header);
            let second = read(header.wrapping_add(1));
            if second & 0x5f == 0 {
                break;
            }
            let high = read(header.wrapping_add(2));
            let (palette, width, position, indirect);
            if second & 0x1f == 0 {
                // the long header: write mode, indirect mode, then palette and width
                self.write_mode = second & 0x80 != 0;
                indirect = second & 0x20 != 0;
                let fourth = read(header.wrapping_add(3));
                palette = fourth >> 5;
                width = 32 - (fourth & 0x1f);
                position = read(header.wrapping_add(4));
                header = header.wrapping_add(5);
                dma.cycles += 10;
            } else {
                indirect = false;
                palette = second >> 5;
                width = 32 - (second & 0x1f);
                position = read(header.wrapping_add(3));
                header = header.wrapping_add(4);
                dma.cycles += 8;
            }
            let address = u16::from_be_bytes([high, low]);
            let mut x = position;
            if indirect {
                let wide = self.register(0x3c) & 0x10 != 0;
                let base = self.register(0x34).wrapping_add(self.offset);
                for i in 0..u16::from(width) {
                    let character = read(address.wrapping_add(i));
                    let at = u16::from_be_bytes([base, character]);
                    dma.cycles += if wide { 9 } else { 6 };
                    for byte in 0..1 + u16::from(wide) {
                        x = self.graphics(at.wrapping_add(byte), palette, x, read);
                    }
                    if dma.cycles >= DMA_LIMIT {
                        break;
                    }
                }
            } else {
                let at = address.wrapping_add(u16::from(self.offset) << 8);
                for i in 0..u16::from(width) {
                    x = self.graphics(at.wrapping_add(i), palette, x, read);
                    dma.cycles += 3;
                }
            }
        }
        if last {
            dma.interrupt |= self.zone(read);
        } else {
            self.offset -= 1;
        }
        dma
    }

    /// One byte of graphics into the line RAM; returns the next cell.
    fn graphics(
        &mut self,
        address: u16,
        palette: u8,
        x: u8,
        read: &mut impl FnMut(u16) -> u8,
    ) -> u8 {
        let hole = address & 0x8000 != 0
            && ((self.holey16 && address & 0x1000 != 0) || (self.holey8 && address & 0x800 != 0));
        let kangaroo = self.register(0x3c) & 4 != 0;
        let byte = if hole { 0 } else { read(address) };
        // (palette, colour) of each cell the byte covers
        let cells: [(u8, u8); 4];
        let count = if self.write_mode {
            let high = palette & 4;
            cells = [
                (high | ((byte >> 2) & 3), byte >> 6),
                (high | (byte & 3), (byte >> 4) & 3),
                (0, 0),
                (0, 0),
            ];
            2
        } else {
            cells = [
                (palette, byte >> 6),
                (palette, (byte >> 4) & 3),
                (palette, (byte >> 2) & 3),
                (palette, byte & 3),
            ];
            4
        };
        for (i, &(palette, colour)) in cells.iter().take(count).enumerate() {
            let at = usize::from(x.wrapping_add(i as u8));
            if !hole && (colour != 0 || kangaroo) && at < CELLS {
                self.built.0[at] = (palette << 2) | colour;
            }
        }
        x.wrapping_add(count as u8)
    }

    /// The colour of palette entry `colour` (1-3); 0 is the background.
    fn colour(&self, palette: u8, colour: u8) -> u8 {
        if colour == 0 {
            self.register(0x20)
        } else {
            self.register(0x20 + palette * 4 + colour)
        }
    }

    /// The 320 pixels of the shown line as colour codes.
    pub fn render(&self, pixels: &mut [u8]) {
        let control = self.register(0x3c);
        for (cell, pair) in self.shown.0.iter().zip(pixels.as_chunks_mut::<2>().0) {
            let (palette, colour) = (cell >> 2, cell & 3);
            let (left, right) = match control & 3 {
                // 320B and 320D: each pixel has one colour bit and one palette bit
                2 => (
                    self.colour(palette & 4, (colour & 2) | (palette >> 1 & 1)),
                    self.colour(palette & 4, ((colour & 1) << 1) | (palette & 1)),
                ),
                // 320A and 320C: a pixel that is on has colour 2
                3 => (
                    self.colour(palette, colour & 2),
                    self.colour(palette, (colour & 1) << 1),
                ),
                _ => {
                    let both = self.colour(palette, colour);
                    (both, both)
                }
            };
            pair[0] = left;
            pair[1] = right;
        }
    }

    /// Whether the fields of a loaded state are ones the chip can have.
    pub fn valid(&self) -> bool {
        self.offset < 16 && self.shown.0.iter().chain(&self.built.0).all(|&c| c < 32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One zone of two lines with an object of one byte per line, then the same as a character map.
    fn memory() -> [u8; 0x10000] {
        let mut m = [0; 0x10000];
        // DLL: 2 lines, list at $2000, and an interrupting entry after it
        m[0x1800..0x1806].copy_from_slice(&[0x01, 0x20, 0x00, 0x80, 0x20, 0x10]);
        // direct: data $3000, palette 1, width 1, x 10
        m[0x2000..0x2006].copy_from_slice(&[0x00, 0x3f, 0x30, 10, 0x00, 0x00]);
        m[0x3000] = 0b0001_1011;
        m[0x3100] = 0b1100_0000;
        m
    }

    fn maria() -> Maria {
        let mut maria = Maria::default();
        maria.write(0x3c, 0x40);
        maria.write(0x2c, 0x18);
        maria.write(0x20, 7);
        for (i, register) in [0x25, 0x26, 0x27].into_iter().enumerate() {
            maria.write(register, 0x41 + i as u8);
        }
        maria
    }

    #[test]
    fn a_direct_object_counts_its_offset_down_and_the_next_zone_interrupts() {
        let memory = memory();
        let mut read = |a: u16| memory[usize::from(a)];
        let mut maria = maria();
        let first = maria.line(true, &mut read);
        assert_eq!((first.cycles, first.interrupt), (8 + 16 + 8 + 3, false));
        maria.swap();
        // line 1 of the zone reads the page above
        assert_eq!(maria.shown.0[10], 4 | 3);
        let second = maria.line(false, &mut read);
        assert_eq!((second.cycles, second.interrupt), (24 + 8 + 3, true));
        maria.swap();
        let mut pixels = [0; 320];
        maria.render(&mut pixels);
        assert_eq!(
            pixels[18..28],
            [7, 7, 7, 7, 0x41, 0x41, 0x42, 0x42, 0x43, 0x43]
        );
    }

    #[test]
    fn the_320_modes_split_a_cell_into_two_pixels() {
        let mut maria = maria();
        maria.shown.0[0] = 4 | 2;
        let mut pixels = [0; 320];
        maria.write(0x3c, 0x43);
        maria.render(&mut pixels);
        assert_eq!(pixels[..2], [0x42, 7]);
        maria.shown.0[0] = 2;
        maria.write(0x22, 9);
        maria.write(0x3c, 0x42);
        maria.render(&mut pixels);
        assert_eq!(pixels[..2], [9, 7]);
    }
}
