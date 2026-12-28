//! ULAplus: a 64-entry palette and an attribute decode that picks entries from it.
//!
//! Source for every rule here: the ULAplus specification version 1.1 by Andrew Owen, as copied on the
//! Sinclair Wiki (https://sinclair.wiki.zxnet.co.uk/wiki/ULAplus, revision of 10 May 2020). Rules the page
//! does not give are marked "decision" and listed in `machines/sinclair/docs/ulaplus.md`.

/// Register select port (write only).
pub(crate) const REGISTER_PORT: u16 = 0xBF3B;
/// Data port (read and write).
pub(crate) const DATA_PORT: u16 = 0xFF3B;

/// Group 0 of the register byte (bits 7-6 clear): bits 5-0 name a palette entry.
const GROUP_PALETTE: u8 = 0b00;
/// Group 1: the mode register (bit 0 switches the palette on).
const GROUP_MODE: u8 = 0b01;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct UlaPlus {
    register: u8,
    /// One G3R3B2 byte per entry: bits 7-5 green, 4-2 red, 1-0 blue.
    palette: Vec<u8>,
    on: bool,
    /// Mode bit 1. Not in the state's ULAplus part (states from before it must load): `save_state::Extras` has it.
    #[serde(skip)]
    gray: bool,
}

impl Default for UlaPlus {
    fn default() -> Self {
        Self {
            register: 0,
            palette: vec![0; 64],
            on: false,
            gray: false,
        }
    }
}

impl UlaPlus {
    /// Write to the register select port.
    pub(crate) fn select(&mut self, value: u8) {
        self.register = value;
    }

    /// Write to the data port: goes to the palette entry or the mode register that `select` named.
    /// Groups 2 and 3 are not described by the specification: the write is ignored (decision).
    pub(crate) fn write_data(&mut self, value: u8) {
        match self.register >> 6 {
            GROUP_PALETTE => self.palette[usize::from(self.register & 0x3F)] = value,
            GROUP_MODE => {
                self.on = value & 1 != 0;
                self.gray = value & 2 != 0;
            }
            _ => {}
        }
    }

    /// Read from the data port. The specification leaves the read to the implementation (decision: it
    /// returns what was written to the selected register; a group that holds nothing reads 0xFF).
    pub(crate) fn read_data(&self) -> u8 {
        match self.register >> 6 {
            GROUP_PALETTE => self.palette[usize::from(self.register & 0x3F)],
            GROUP_MODE => u8::from(self.on) | u8::from(self.gray) << 1,
            _ => 0xFF,
        }
    }

    /// Grayscale: a palette entry is an intensity, the standard colours lose their colour.
    pub(crate) fn is_gray(&self) -> bool {
        self.gray
    }

    pub(crate) fn set_gray(&mut self, on: bool) {
        self.gray = on;
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// RGB of palette entry `index` (0-63). Red and green are three bits widened by repeating the pattern
    /// "hmlhmlhm" (111 gives 255, 100 gives 146, 011 gives 109); blue has two bits and its missing low bit is
    /// the OR of the other two, then widens the same way.
    pub(crate) fn rgb(&self, index: usize) -> [u8; 3] {
        let value = self.palette[index & 0x3F];
        if self.gray {
            return [value; 3];
        }
        let green = (value >> 5) & 7;
        let red = (value >> 2) & 7;
        let b2 = value & 3;
        let blue = (b2 << 1) | u8::from(b2 != 0);
        [widen(red), widen(green), widen(blue)]
    }

    /// Entry for an ink pixel of an attribute: `(FLASH*2 + BRIGHT) * 16 + INK`.
    pub(crate) fn ink_entry(attr: u8) -> usize {
        usize::from(attr >> 6) * 16 + usize::from(attr & 7)
    }

    /// Entry for a paper pixel: `(FLASH*2 + BRIGHT) * 16 + PAPER + 8`.
    pub(crate) fn paper_entry(attr: u8) -> usize {
        usize::from(attr >> 6) * 16 + usize::from((attr >> 3) & 7) + 8
    }

    /// The border colour `n` (0-7) is the PAPER entry `n` of the first colour table: entry `8 + n`.
    pub(crate) fn border_entry(color: u8) -> usize {
        8 + usize::from(color & 7)
    }
}

/// Three bits to eight: the bits repeated, "hmlhmlhm" cut to eight.
fn widen(v: u8) -> u8 {
    (v << 5) | (v << 2) | (v >> 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(u: &mut UlaPlus, index: u8, value: u8) {
        u.select(index);
        u.write_data(value);
    }

    #[test]
    fn widening_follows_the_specification_examples() {
        assert_eq!(widen(0b111), 255);
        assert_eq!(widen(0b100), 146);
        assert_eq!(widen(0b011), 109);
        assert_eq!(widen(0), 0);
    }

    #[test]
    fn the_missing_blue_bit_is_the_or_of_the_other_two() {
        let mut u = UlaPlus::default();
        for (b2, want) in [
            (0u8, 0u8),
            (1, widen(0b011)),
            (2, widen(0b101)),
            (3, widen(0b111)),
        ] {
            set(&mut u, 0, b2);
            assert_eq!(u.rgb(0)[2], want, "blue {b2}");
        }
    }

    #[test]
    fn a_palette_byte_is_green_red_blue() {
        let mut u = UlaPlus::default();
        set(&mut u, 5, 0xE0);
        assert_eq!(u.rgb(5), [0, 255, 0]);
        set(&mut u, 5, 0x1C);
        assert_eq!(u.rgb(5), [255, 0, 0]);
        set(&mut u, 5, 0x03);
        assert_eq!(u.rgb(5), [0, 0, 255]);
    }

    #[test]
    fn the_palette_is_off_until_the_mode_register_says_so() {
        let mut u = UlaPlus::default();
        assert!(!u.is_on());
        set(&mut u, 0x40, 1);
        assert!(u.is_on());
        set(&mut u, 0x40, 0);
        assert!(!u.is_on());
    }

    #[test]
    fn attribute_bits_pick_the_colour_table_and_half() {
        // FLASH 1, BRIGHT 0, PAPER 5, INK 3: table 2.
        let attr = 0xAB;
        assert_eq!(UlaPlus::ink_entry(attr), 2 * 16 + 3);
        assert_eq!(UlaPlus::paper_entry(attr), 2 * 16 + 5 + 8);
        // FLASH 1, BRIGHT 1: table 3.
        assert_eq!(UlaPlus::ink_entry(0b11_000_000), 3 * 16);
        assert_eq!(UlaPlus::paper_entry(0b11_111_000), 3 * 16 + 15);
    }

    #[test]
    fn the_border_is_the_paper_half_of_the_first_table() {
        assert_eq!(UlaPlus::border_entry(0), 8);
        assert_eq!(UlaPlus::border_entry(7), 15);
    }

    #[test]
    fn a_read_returns_the_selected_register() {
        let mut u = UlaPlus::default();
        set(&mut u, 63, 0xA5);
        u.select(63);
        assert_eq!(u.read_data(), 0xA5);
        set(&mut u, 0x40, 1);
        u.select(0x40);
        assert_eq!(u.read_data(), 1);
        u.select(0x80);
        assert_eq!(u.read_data(), 0xFF);
        u.write_data(7); // group 2: ignored
        assert_eq!(u.palette.iter().filter(|&&b| b != 0).count(), 1);
    }
}
