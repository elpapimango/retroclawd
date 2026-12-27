//! What differs between B-boards: the CPS-B chip's register layout and the PAL that maps tile codes to the graphics
//! ROMs (facts C20-C22).

/// The kinds of tile a PAL tells apart.
pub(crate) const SPRITES: u8 = 1;
pub(crate) const SCROLL1: u8 = 2;
pub(crate) const SCROLL2: u8 = 4;
pub(crate) const SCROLL3: u8 = 8;

/// A range of tile codes, counted in 64 byte units, and the ROM bank that answers it for the kinds in `kinds`.
pub(crate) struct Range {
    kinds: u8,
    first: u32,
    last: u32,
    bank: usize,
}

const fn range(kinds: u8, first: u32, last: u32, bank: usize) -> Range {
    Range {
        kinds,
        first,
        last,
        bank,
    }
}

pub(crate) struct Mapper {
    /// The size of each ROM bank in 64 byte units, each a power of two.
    bank_sizes: &'static [u32],
    ranges: &'static [Range],
}

impl Mapper {
    /// The tile of the graphics ROM that shows `code` of a layer whose tiles are `1 << shift` units; `None` where the
    /// PAL enables no ROM.
    pub(crate) fn map(&self, kind: u8, shift: u32, code: u32) -> Option<u32> {
        let code = code << shift;
        let range = self
            .ranges
            .iter()
            .find(|r| r.kinds & kind != 0 && (r.first..=r.last).contains(&code))?;
        let base: u32 = self.bank_sizes[..range.bank].iter().sum();
        Some((base + (code & (self.bank_sizes[range.bank] - 1))) >> shift)
    }
}

/// Register offsets in the CPS-B chip, in bytes.
pub(crate) struct CpsB {
    /// The register that answers with the chip's number, and the number.
    pub id: (usize, u16),
    pub layer_control: usize,
    pub priority: [usize; 4],
    pub palette_control: usize,
    /// The bits of the layer control register that switch scroll 1, 2 and 3 on.
    pub enable: [u16; 3],
}

pub(crate) struct Config {
    pub cps_b: &'static CpsB,
    pub mapper: &'static Mapper,
}

const CPS_B_03: CpsB = CpsB {
    id: (0x24, 0x0003),
    layer_control: 0x30,
    priority: [0x2E, 0x2C, 0x2A, 0x28],
    palette_control: 0x26,
    enable: [0x20, 0x10, 0x08],
};

const WL24B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x4000],
    ranges: &[
        range(SPRITES, 0x0000, 0x4FFF, 0),
        range(SCROLL3, 0x5000, 0x6FFF, 0),
        range(SCROLL1, 0x7000, 0x7FFF, 0),
        range(SCROLL2, 0x0000, 0x3FFF, 1),
    ],
};

const WL22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x0000, 0x3FFF, 0),
        range(SPRITES, 0x4000, 0x4FFF, 1),
        range(SCROLL3, 0x5000, 0x6FFF, 1),
        range(SCROLL1, 0x7000, 0x7FFF, 1),
        range(SCROLL2, 0x0000, 0x3FFF, 2),
    ],
};

const WILLOW: Config = Config {
    cps_b: &CPS_B_03,
    mapper: &WL24B,
};

const WILLOW_JAPAN: Config = Config {
    cps_b: &CPS_B_03,
    mapper: &WL22B,
};

/// The B-board of a game, by its MAME set name.
pub(crate) fn config(game: &str) -> Option<&'static Config> {
    match game {
        "willow" | "willowu" | "willowuo" => Some(&WILLOW),
        "willowj" => Some(&WILLOW_JAPAN),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_go_to_their_bank_and_out_of_range_ones_nowhere() {
        // a 16 x 16 sprite is two units, a 32 x 32 tile eight
        assert_eq!(WL24B.map(SPRITES, 1, 0x1234), Some(0x1234));
        assert_eq!(WL24B.map(SCROLL2, 1, 0x0001), Some(0x4001));
        assert_eq!(WL24B.map(SCROLL3, 3, 0x0A00), Some(0x0A00));
        assert_eq!(WL24B.map(SCROLL1, 0, 0x7123), Some(0x7123));
        assert_eq!(WL24B.map(SCROLL1, 0, 0x0000), None);
        // the Japanese board's three smaller ROM sets hold the same graphics
        for code in 0..0x4000 {
            assert_eq!(WL22B.map(SPRITES, 1, code), WL24B.map(SPRITES, 1, code));
        }
    }
}
