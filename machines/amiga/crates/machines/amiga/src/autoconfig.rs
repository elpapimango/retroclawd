//! Zorro II autoconfig for one fast RAM board (facts M4-M6, `libraries/configregs.h` of the 2.04 includes).
//!
//! The board's `ExpansionRom` is presented at `$E80000` one nibble per word in D15-D12. All nibbles but the first pair (`er_Type`) read
//! inverted. The system writes the base address (bits 23-16) at `ec_BaseAddress` (`$E80048`), the low nibble first at `$E8004A`.

/// What the autoconfig window answers.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Zorro2Ram {
    size_kib: u32,
    /// `Some(base)` once the system has assigned the board an address; the board is then off the configuration chain.
    base: Option<u32>,
    shut_up: bool,
    low_nibble: u8,
}

/// The er_Type memory size code for a size in KiB (ERT_MEMMASK: 0 = 8 MiB, 1 = 64 KiB ... 7 = 4 MiB).
#[must_use]
pub fn size_code(size_kib: u32) -> u8 {
    match size_kib {
        64 => 1,
        128 => 2,
        256 => 3,
        512 => 4,
        1024 => 5,
        2048 => 6,
        4096 => 7,
        _ => 0,
    }
}

/// The manufacturer number the board declares: the "hacker" test ID the includes reserve (2011, `$07DB`); the product number is 1.
pub const MANUFACTURER: u16 = 0x07DB;
pub const PRODUCT: u8 = 1;

impl Zorro2Ram {
    #[must_use]
    pub fn new(size_kib: u32) -> Self {
        Self {
            size_kib,
            base: None,
            shut_up: false,
            low_nibble: 0,
        }
    }

    #[must_use]
    pub fn size_kib(&self) -> u32 {
        self.size_kib
    }

    /// The assigned base address, once the system wrote one.
    #[must_use]
    pub fn base(&self) -> Option<u32> {
        self.base
    }

    fn on_chain(&self) -> bool {
        self.base.is_none() && !self.shut_up && self.size_kib != 0
    }

    /// The 32 logical bytes of the ExpansionRom, un-inverted as the board stores them in the sense of the *logical* value.
    fn rom_byte(&self, i: usize) -> u8 {
        // er_Type: Zorro II board (11), memory to be linked into the free list (ERTF_MEMLIST), no diag area, not chained, size code.
        let er_type = 0xC0 | 0x20 | size_code(self.size_kib);
        match i {
            0 => er_type,
            1 => PRODUCT,
            2 => 0, // er_Flags: can be shut up
            3 => 0,
            4 => (MANUFACTURER >> 8) as u8,
            5 => MANUFACTURER as u8,
            _ => 0,
        }
    }

    /// A word read in `$E80000-$E8FFFF`: `None` when no board answers (the caller returns the floating bus).
    #[must_use]
    pub fn read_word(&self, offset: u32) -> Option<u16> {
        if !self.on_chain() || offset >= 0x80 {
            return None;
        }
        let nibble_index = (offset / 2) as usize;
        let byte = self.rom_byte(nibble_index / 2);
        let nib = if nibble_index.is_multiple_of(2) {
            byte >> 4
        } else {
            byte & 0xF
        };
        // Everything but er_Type (nibbles 0 and 1) is stored inverted.
        let nib = if nibble_index < 2 { nib } else { !nib & 0xF };
        Some(u16::from(nib) << 12 | 0x0FFF)
    }

    /// A word or byte write in `$E80000-$E8FFFF`. Returns the newly assigned base address when this write completed the assignment.
    pub fn write(&mut self, offset: u32, value: u16) -> Option<u32> {
        if !self.on_chain() {
            return None;
        }
        match offset {
            0x4A => self.low_nibble = (value >> 12) as u8 & 0xF,
            0x48 => {
                let hi = (value >> 8) as u8;
                // The full byte is written second; its low nibble repeats the first write (checked, a mismatch is ignored).
                if hi & 0xF == self.low_nibble || self.low_nibble == 0 {
                    let base = u32::from(hi) << 16;
                    self.base = Some(base);
                    return Some(base);
                }
            }
            0x4C => self.shut_up = true,
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn byte_at(z: &Zorro2Ram, i: u32) -> u8 {
        let hi = z.read_word(i * 4).unwrap() >> 12;
        let lo = z.read_word(i * 4 + 2).unwrap() >> 12;
        (hi << 4 | lo) as u8
    }

    #[test]
    fn autoconfig_reports_size_and_manufacturer_nibbles() {
        let z = Zorro2Ram::new(1024);
        // er_Type is not inverted: $C0 | MEMLIST | size code 5.
        assert_eq!(byte_at(&z, 0), 0xC0 | 0x20 | 5);
        // The rest is inverted: product 1 reads $FE, manufacturer $07DB reads $F824.
        assert_eq!(byte_at(&z, 1), 0xFE);
        assert_eq!(byte_at(&z, 4), 0xF8);
        assert_eq!(byte_at(&z, 5), 0x24);
    }

    #[test]
    fn fast_ram_appears_after_base_write() {
        let mut z = Zorro2Ram::new(1024);
        assert_eq!(z.base(), None);
        assert_eq!(z.write(0x4A, 0x0000), None);
        assert_eq!(z.write(0x48, 0x2000), Some(0x20_0000));
        assert_eq!(z.base(), Some(0x20_0000));
    }

    #[test]
    fn second_read_of_window_after_assignment_shows_no_board() {
        let mut z = Zorro2Ram::new(1024);
        z.write(0x4A, 0);
        z.write(0x48, 0x2000);
        assert_eq!(z.read_word(0), None);
    }

    #[test]
    fn no_fast_ram_means_no_board() {
        assert_eq!(Zorro2Ram::new(0).read_word(0), None);
    }

    #[test]
    fn size_codes() {
        assert_eq!(size_code(64), 1);
        assert_eq!(size_code(1024), 5);
        assert_eq!(size_code(8192), 0);
    }
}
