//! The picture: characters from the video RAM, one raster line at a time. The first PETs make their timing from plain logic, the later
//! ones with a 6545 CRTC that the editor ROM programs. Facts PV1-PV6.

use serde::{Deserialize, Serialize};

/// The tallest picture shown; a CRTC can be programmed to more.
pub const MAX_LINES: usize = 312;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crtc {
    pub registers: [u8; 18],
    pub selected: u8,
}

/// What a raster counter has to know: clocks a line, scan lines a character row, rows shown, lines a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub line_clocks: u32,
    pub row_lines: u16,
    pub rows: u16,
    pub lines: u16,
}

/// The logic of the 2001 and 3032: 64 clocks a line, 260 lines, 25 rows of 8 (fact PV1).
pub const DISCRETE: Geometry = Geometry {
    line_clocks: 64,
    row_lines: 8,
    rows: 25,
    lines: 260,
};

impl Crtc {
    pub fn new() -> Self {
        Self {
            registers: [0; 18],
            selected: 0,
        }
    }

    pub fn write(&mut self, value: u8) {
        // the widths of the registers of a 6545
        const MASKS: [u8; 18] = [
            0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0x1F, 0x7F, 0x7F, 0xFF, 0x1F, 0x7F, 0x1F, 0x3F, 0xFF,
            0x3F, 0xFF, 0x3F, 0xFF,
        ];
        if let (Some(r), Some(mask)) = (
            self.registers.get_mut(usize::from(self.selected)),
            MASKS.get(usize::from(self.selected)),
        ) {
            *r = value & mask;
        }
    }

    pub fn read(&self) -> u8 {
        match self.selected {
            14..=17 => self.registers[usize::from(self.selected)],
            _ => 0,
        }
    }

    pub fn start(&self) -> u16 {
        u16::from_be_bytes([self.registers[12], self.registers[13]])
    }

    /// Before the ROM programs the chip it counts as the discrete logic does.
    pub fn geometry(&self) -> Geometry {
        let r = |n: usize| u16::from(self.registers[n]);
        if r(0) < 8 || r(4) == 0 {
            return DISCRETE;
        }
        let row_lines = r(9) + 1;
        Geometry {
            line_clocks: u32::from(r(0)) + 1,
            row_lines,
            rows: r(6).min(r(4) + 1),
            lines: (r(4) + 1) * row_lines + r(5),
        }
    }
}

impl Default for Crtc {
    fn default() -> Self {
        Self::new()
    }
}

/// One line of a character: 8 pixels, the leftmost in bit 7.
pub struct Glyphs<'a> {
    pub rom: &'a [u8],
    pub lower_case: bool,
}

impl Glyphs<'_> {
    pub fn line(&self, code: u8, line: u16) -> u8 {
        let reverse = if code & 0x80 != 0 { 0xFF } else { 0 };
        // the lines below a character are dark, whatever its colours are
        if line > 7 {
            return 0;
        }
        let at =
            usize::from(self.lower_case) << 10 | usize::from(code & 0x7F) << 3 | usize::from(line);
        self.rom[at & (self.rom.len() - 1)] ^ reverse
    }
}
