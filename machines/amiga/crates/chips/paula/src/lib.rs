//! Amiga Paula: the interrupt request and enable registers (`INTENA`, `INTENAR`, `INTREQ`, `INTREQR`) and the 68000 interrupt level they
//! produce. Audio, disk DMA and the UART are separate modules added with their slices.
//!
//! Facts P1-P6 in `machines/amiga/docs/hardware-facts.md` (Amiga Hardware Reference Manual, chapter 7, "Interrupts").
#![forbid(unsafe_code)]

pub mod audio;
pub mod serial;

use serde::{Deserialize, Serialize};

/// INTREQ/INTENA bit numbers.
pub mod bit {
    pub const TBE: u8 = 0;
    pub const DSKBLK: u8 = 1;
    pub const SOFT: u8 = 2;
    pub const PORTS: u8 = 3;
    pub const COPER: u8 = 4;
    pub const VERTB: u8 = 5;
    pub const BLIT: u8 = 6;
    pub const AUD0: u8 = 7;
    pub const AUD1: u8 = 8;
    pub const AUD2: u8 = 9;
    pub const AUD3: u8 = 10;
    pub const RBF: u8 = 11;
    pub const DSKSYN: u8 = 12;
    pub const EXTER: u8 = 13;
    /// The master enable (INTENA only).
    pub const INTEN: u8 = 14;
}

const SET: u16 = 0x8000;
/// The request bits Paula and Agnus can raise (bit 14 is the master enable, bit 15 the set/clear selector).
const REQ_MASK: u16 = 0x3FFF;
const ENA_MASK: u16 = 0x7FFF;

/// The interrupt level of a request bit (the 68000's IPL): fact P3.
#[must_use]
pub fn level_of(bit: u8) -> u8 {
    match bit {
        0..=2 => 1,
        3 => 2,
        4..=6 => 3,
        7..=10 => 4,
        11 | 12 => 5,
        13 => 6,
        _ => 0,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Interrupts {
    ena: u16,
    req: u16,
}

impl Interrupts {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A write to `INTENA`: bit 15 set means the selected bits are set, clear means they are cleared.
    pub fn write_intena(&mut self, v: u16) {
        let bits = v & ENA_MASK;
        if v & SET != 0 {
            self.ena |= bits;
        } else {
            self.ena &= !bits;
        }
    }

    /// A write to `INTREQ`: the same set/clear selector (the processor forces a software interrupt or clears a request once served).
    pub fn write_intreq(&mut self, v: u16) {
        let bits = v & REQ_MASK;
        if v & SET != 0 {
            self.req |= bits;
        } else {
            self.req &= !bits;
        }
    }

    /// `INTENAR`: the enable bits including the master enable; bit 15 has no meaning on the read addresses.
    #[must_use]
    pub fn intenar(&self) -> u16 {
        self.ena
    }

    /// `INTREQR`: the requests; bit 15 has no meaning on the read addresses.
    #[must_use]
    pub fn intreqr(&self) -> u16 {
        self.req
    }

    /// A chip requests the interrupt of this bit.
    pub fn raise(&mut self, bit: u8) {
        self.req |= (1 << bit) & REQ_MASK;
    }

    /// The level the 68000 sees: the highest level with a request that is enabled, 0 when none or when the master enable is clear.
    #[must_use]
    pub fn level(&self) -> u8 {
        if self.ena & (1 << bit::INTEN) == 0 {
            return 0;
        }
        let pending = self.ena & self.req & REQ_MASK;
        (0..14)
            .filter(|b| pending & (1 << b) != 0)
            .map(level_of)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intena_write_bit_15_sets_and_clears() {
        let mut i = Interrupts::new();
        i.write_intena(0x8000 | 0x0021);
        assert_eq!(i.intenar(), 0x0021);
        i.write_intena(0x0001);
        assert_eq!(i.intenar(), 0x0020);
        i.write_intena(0x7FFF);
        assert_eq!(i.intenar(), 0);
    }

    #[test]
    fn intreq_write_sets_and_clears_the_same_way() {
        let mut i = Interrupts::new();
        i.write_intreq(0x8000 | 0x0004);
        assert_eq!(i.intreqr(), 0x0004);
        i.write_intreq(0x0004);
        assert_eq!(i.intreqr(), 0);
    }

    #[test]
    fn read_addresses_carry_no_bit_15() {
        let mut i = Interrupts::new();
        i.write_intena(0xFFFF);
        i.write_intreq(0xFFFF);
        assert_eq!(i.intenar() & 0x8000, 0);
        assert_eq!(i.intreqr() & 0x8000, 0);
    }

    #[test]
    fn level_follows_the_highest_enabled_requested_bit() {
        let mut i = Interrupts::new();
        i.write_intena(0x8000 | 1 << bit::INTEN | 1 << bit::VERTB | 1 << bit::PORTS);
        i.raise(bit::PORTS);
        assert_eq!(i.level(), 2);
        i.raise(bit::VERTB);
        assert_eq!(i.level(), 3);
    }

    #[test]
    fn a_request_that_is_not_enabled_gives_no_level() {
        let mut i = Interrupts::new();
        i.write_intena(0x8000 | 1 << bit::INTEN);
        i.raise(bit::EXTER);
        assert_eq!(i.level(), 0);
    }

    #[test]
    fn the_master_enable_gates_everything() {
        let mut i = Interrupts::new();
        i.write_intena(0x8000 | 1 << bit::EXTER);
        i.raise(bit::EXTER);
        assert_eq!(i.level(), 0);
        i.write_intena(0x8000 | 1 << bit::INTEN);
        assert_eq!(i.level(), 6);
    }

    #[test]
    fn the_levels_of_figure_7_4() {
        let expect = [1, 1, 1, 2, 3, 3, 3, 4, 4, 4, 4, 5, 5, 6];
        for (b, lv) in expect.iter().enumerate() {
            assert_eq!(level_of(b as u8), *lv, "bit {b}");
        }
    }
}
