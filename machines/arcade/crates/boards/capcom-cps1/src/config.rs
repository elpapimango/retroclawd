//! What differs between B-boards: the CPS-B chip's register layout and the PAL that maps tile codes to the graphics
//! ROMs (facts C20-C22).

use cps_video::{Layer, Place};

/// The kinds of tile a PAL tells apart.
pub(crate) const SPRITES: u8 = 1;
const SCROLL1: u8 = 2;
const SCROLL2: u8 = 4;
const SCROLL3: u8 = 8;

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

impl Place for &'static Mapper {
    fn place(&self, layer: Layer, code: u32) -> Option<u32> {
        let kind = match layer {
            Layer::Scroll1 => SCROLL1,
            Layer::Scroll2 => SCROLL2,
            Layer::Scroll3 => SCROLL3,
        };
        self.map(kind, layer.shift(), code)
    }
}

const TEN_MHZ: u64 = 10_000_000;
/// Where the CPS-B chip answers on all but a few boards.
const CPS_B_AT: u32 = 0x80_0140;

/// For a chip that has no number to answer with.
const NO_ID: (usize, u16) = (usize::MAX, 0);

/// Register offsets in the CPS-B chip, in bytes.
pub(crate) struct CpsB {
    /// The register that answers with the chip's number, and the number.
    pub id: (usize, u16),
    pub layer_control: usize,
    pub priority: [usize; 4],
    pub palette_control: usize,
    /// The bits of the layer control register that switch scroll 1, 2 and 3 on.
    pub enable: [u16; 3],
    /// The registers of a chip that multiplies: two factors, then the low and high word of the product.
    pub multiply: Option<[usize; 4]>,
}

/// The games whose cabinets differ: the meaning of the switches, and which way up the monitor is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Title {
    #[default]
    Willow,
    /// 1941: Counter Attack
    CounterAttack1941,
    FinalFight,
    StreetFighter2,
}

pub(crate) struct Config {
    pub title: Title,
    /// The monitor stands on its side: the picture is turned a quarter turn to the left.
    pub vertical: bool,
    pub cps_b: &'static CpsB,
    pub mapper: &'static Mapper,
    /// The 68000's clock.
    pub clock_hz: u64,
    /// The switch banks as the game leaves the factory.
    pub factory_dips: [u8; 3],
    /// Where the CPS-B chip answers.
    pub cps_b_at: u32,
    /// The register of the CPS-B chip that reads the kick buttons of a six-button cabinet.
    pub kicks: Option<usize>,
}

const CPS_B_01: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x26,
    priority: [0x28, 0x2A, 0x2C, 0x2E],
    palette_control: 0x30,
    enable: [0x02, 0x04, 0x08],
    multiply: None,
};

const CPS_B_02: CpsB = CpsB {
    id: (0x20, 0x0002),
    layer_control: 0x2C,
    priority: [0x2A, 0x28, 0x26, 0x24],
    palette_control: 0x22,
    enable: [0x02, 0x04, 0x08],
    multiply: None,
};

const CPS_B_04: CpsB = CpsB {
    id: (0x20, 0x0004),
    layer_control: 0x2E,
    priority: [0x26, 0x30, 0x28, 0x32],
    palette_control: 0x2A,
    enable: [0x02, 0x04, 0x08],
    multiply: None,
};

const CPS_B_03: CpsB = CpsB {
    id: (0x24, 0x0003),
    layer_control: 0x30,
    priority: [0x2E, 0x2C, 0x2A, 0x28],
    palette_control: 0x26,
    enable: [0x20, 0x10, 0x08],
    multiply: None,
};

const CPS_B_05: CpsB = CpsB {
    id: (0x20, 0x0005),
    layer_control: 0x28,
    priority: [0x2A, 0x2C, 0x2E, 0x30],
    palette_control: 0x32,
    enable: [0x02, 0x08, 0x20],
    multiply: None,
};

const YI24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x0000, 0x1FFF, 0),
        range(SCROLL3, 0x2000, 0x3FFF, 0),
        range(SCROLL1, 0x4000, 0x47FF, 0),
        range(SCROLL2, 0x4800, 0x7FFF, 0),
    ],
};

const YI22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x0000, 0x1FFF, 0),
        range(SCROLL3, 0x2000, 0x3FFF, 0),
        range(SCROLL1, 0x4000, 0x47FF, 1),
        range(SCROLL2, 0x4800, 0x7FFF, 1),
    ],
};

const CPS_B_11: CpsB = CpsB {
    id: (0x32, 0x0401),
    layer_control: 0x26,
    priority: [0x28, 0x2A, 0x2C, 0x2E],
    palette_control: 0x30,
    enable: [0x08, 0x10, 0x20],
    multiply: None,
};

const CPS_B_12: CpsB = CpsB {
    id: (0x20, 0x0402),
    layer_control: 0x2C,
    priority: [0x2A, 0x28, 0x26, 0x24],
    palette_control: 0x22,
    enable: [0x02, 0x04, 0x08],
    multiply: None,
};

const CPS_B_13: CpsB = CpsB {
    id: (0x2E, 0x0403),
    layer_control: 0x22,
    priority: [0x24, 0x26, 0x28, 0x2A],
    palette_control: 0x2C,
    enable: [0x20, 0x02, 0x04],
    multiply: None,
};

const CPS_B_14: CpsB = CpsB {
    id: (0x1E, 0x0404),
    layer_control: 0x12,
    priority: [0x14, 0x16, 0x18, 0x1A],
    palette_control: 0x1C,
    enable: [0x08, 0x20, 0x10],
    multiply: None,
};

const CPS_B_15: CpsB = CpsB {
    id: (0x0E, 0x0405),
    layer_control: 0x02,
    priority: [0x04, 0x06, 0x08, 0x0A],
    palette_control: 0x0C,
    enable: [0x04, 0x02, 0x20],
    multiply: None,
};

const CPS_B_17: CpsB = CpsB {
    id: (0x08, 0x0407),
    layer_control: 0x14,
    priority: [0x12, 0x10, 0x0E, 0x0C],
    palette_control: 0x0A,
    enable: [0x08, 0x14, 0x02],
    multiply: None,
};

const CPS_B_18: CpsB = CpsB {
    id: (0x10, 0x0408),
    layer_control: 0x1C,
    priority: [0x1A, 0x18, 0x16, 0x14],
    palette_control: 0x12,
    enable: [0x10, 0x08, 0x02],
    multiply: None,
};

/// The later chip in its usual wiring: no number, but it multiplies.
const CPS_B_21: CpsB = CpsB {
    id: (0x32, 0xFFFF),
    layer_control: 0x26,
    priority: [0x28, 0x2A, 0x2C, 0x2E],
    palette_control: 0x30,
    enable: [0x02, 0x04, 0x08],
    multiply: Some([0x00, 0x02, 0x04, 0x06]),
};

/// The World Warrior's PAL, and the Champion Edition's, which maps the same.
const STF29: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x07FFF, 0),
        range(SPRITES, 0x08000, 0x0FFFF, 1),
        range(SPRITES, 0x10000, 0x11FFF, 2),
        range(SCROLL3, 0x02000, 0x03FFF, 2),
        range(SCROLL1, 0x04000, 0x04FFF, 2),
        range(SCROLL2, 0x05000, 0x07FFF, 2),
    ],
};

const S224B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x0000, 0x43FF, 0),
        range(SCROLL1, 0x4400, 0x4BFF, 0),
        range(SCROLL3, 0x4C00, 0x5FFF, 0),
        range(SCROLL2, 0x6000, 0x7FFF, 0),
    ],
};

const S222B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x0000, 0x3FFF, 0),
        range(SPRITES, 0x4000, 0x43FF, 1),
        range(SCROLL1, 0x4400, 0x4BFF, 1),
        range(SCROLL3, 0x4C00, 0x5FFF, 1),
        range(SCROLL2, 0x6000, 0x7FFF, 1),
    ],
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
    title: Title::Willow,
    vertical: false,
    cps_b: &CPS_B_03,
    mapper: &WL24B,
    clock_hz: TEN_MHZ,
    factory_dips: [0xFF, 0xFF, 0xFA],
    cps_b_at: CPS_B_AT,
    kicks: None,
};

const WILLOW_JAPAN: Config = Config {
    title: Title::Willow,
    vertical: false,
    cps_b: &CPS_B_03,
    mapper: &WL22B,
    clock_hz: TEN_MHZ,
    factory_dips: [0xFF, 0xFF, 0xFA],
    cps_b_at: CPS_B_AT,
    kicks: None,
};

const COUNTER_ATTACK: Config = Config {
    title: Title::CounterAttack1941,
    vertical: true,
    cps_b: &CPS_B_05,
    mapper: &YI24B,
    clock_hz: TEN_MHZ,
    factory_dips: [0xFF, 0xFC, 0x9F],
    cps_b_at: CPS_B_AT,
    kicks: None,
};

const COUNTER_ATTACK_JAPAN: Config = Config {
    title: Title::CounterAttack1941,
    vertical: true,
    cps_b: &CPS_B_05,
    mapper: &YI22B,
    clock_hz: TEN_MHZ,
    factory_dips: [0xFF, 0xFC, 0x9F],
    cps_b_at: CPS_B_AT,
    kicks: None,
};

const fn final_fight(cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    Config {
        title: Title::FinalFight,
        vertical: false,
        cps_b,
        mapper,
        clock_hz: TEN_MHZ,
        factory_dips: [0xFF, 0xF4, 0x9F],
        cps_b_at: CPS_B_AT,
        kicks: None,
    }
}

const FINAL_FIGHT_01_S224B: Config = final_fight(&CPS_B_01, &S224B);
const FINAL_FIGHT_03_S224B: Config = final_fight(&CPS_B_03, &S224B);
const FINAL_FIGHT_04_S224B: Config = final_fight(&CPS_B_04, &S224B);
const FINAL_FIGHT_05_S224B: Config = final_fight(&CPS_B_05, &S224B);
const FINAL_FIGHT_01_S222B: Config = final_fight(&CPS_B_01, &S222B);
const FINAL_FIGHT_02_S222B: Config = final_fight(&CPS_B_02, &S222B);
const FINAL_FIGHT_03_S222B: Config = final_fight(&CPS_B_03, &S222B);
const FINAL_FIGHT_04_S222B: Config = final_fight(&CPS_B_04, &S222B);
const FINAL_FIGHT_05_S222B: Config = final_fight(&CPS_B_05, &S222B);

const fn world_warrior(cps_b: &'static CpsB) -> Config {
    Config {
        title: Title::StreetFighter2,
        vertical: false,
        cps_b,
        mapper: &STF29,
        clock_hz: TEN_MHZ,
        factory_dips: [0xFF, 0xFC, 0x9F],
        cps_b_at: CPS_B_AT,
        kicks: Some(0x36),
    }
}

/// The revisions of 910228, whose PAL puts the CPS-B chip elsewhere.
const fn moved_world_warrior() -> Config {
    let mut config = world_warrior(&CPS_B_18);
    config.cps_b_at = 0x80_01C0;
    config.kicks = Some(0x3C);
    config
}

const WARRIOR_05: Config = world_warrior(&CPS_B_05);
const WARRIOR_11: Config = world_warrior(&CPS_B_11);
const WARRIOR_12: Config = world_warrior(&CPS_B_12);
const WARRIOR_13: Config = world_warrior(&CPS_B_13);
const WARRIOR_14: Config = world_warrior(&CPS_B_14);
const WARRIOR_15: Config = world_warrior(&CPS_B_15);
const WARRIOR_17: Config = world_warrior(&CPS_B_17);
const WARRIOR_MOVED: Config = moved_world_warrior();

/// Champion Edition and Hyper Fighting.
const CHAMPION: Config = {
    let mut config = world_warrior(&CPS_B_21);
    config.clock_hz = 12_000_000;
    config
};

/// The B-board of a game, by its MAME set name.
pub(crate) fn config(game: &str) -> Option<&'static Config> {
    match game {
        "willow" | "willowu" | "willowuo" => Some(&WILLOW),
        "willowj" => Some(&WILLOW_JAPAN),
        "1941" | "1941r1" | "1941u" => Some(&COUNTER_ATTACK),
        "1941j" => Some(&COUNTER_ATTACK_JAPAN),
        "ffight" | "ffighta" | "ffightu" | "ffightu1" => Some(&FINAL_FIGHT_04_S224B),
        "ffightua" => Some(&FINAL_FIGHT_01_S224B),
        "ffightub" => Some(&FINAL_FIGHT_03_S224B),
        "ffightuc" => Some(&FINAL_FIGHT_05_S224B),
        "ffightj" => Some(&FINAL_FIGHT_04_S222B),
        "ffightj1" => Some(&FINAL_FIGHT_01_S222B),
        "ffightj2" => Some(&FINAL_FIGHT_02_S222B),
        "ffightj3" => Some(&FINAL_FIGHT_03_S222B),
        "ffightj4" => Some(&FINAL_FIGHT_05_S222B),
        "sf2" | "sf2ug" => Some(&WARRIOR_11),
        "sf2ea" | "sf2eb" | "sf2em" | "sf2en" | "sf2ua" | "sf2ub" | "sf2uk" | "sf2um"
        | "sf2j17" | "sf2ja" | "sf2jl" => Some(&WARRIOR_17),
        "sf2ed" | "sf2ud" => Some(&WARRIOR_05),
        "sf2ee" | "sf2ue" => Some(&WARRIOR_MOVED),
        "sf2ef" | "sf2uf" | "sf2jf" => Some(&WARRIOR_15),
        "sf2uc" | "sf2jc" => Some(&WARRIOR_12),
        "sf2uh" | "sf2j" | "sf2jh" => Some(&WARRIOR_13),
        "sf2ui" => Some(&WARRIOR_14),
        "sf2ce" | "sf2ceea" | "sf2ceec" | "sf2ceua" | "sf2ceub" | "sf2ceuc" | "sf2cet"
        | "sf2ceja" | "sf2cejb" | "sf2cejc" | "sf2hf" | "sf2hfu" | "sf2hfj" => Some(&CHAMPION),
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
