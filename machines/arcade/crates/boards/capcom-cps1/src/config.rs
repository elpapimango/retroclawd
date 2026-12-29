//! What differs between B-boards: the CPS-B chip's register layout and the PAL that maps tile codes to the graphics
//! ROMs (facts C20-C22, C50 and C51).

use cps_video::{Layer, Place};

use crate::controls::Controls;
use crate::kabuki;

/// The kinds of tile a PAL tells apart.
pub(crate) const SPRITES: u8 = 1;
const SCROLL1: u8 = 2;
const SCROLL2: u8 = 4;
const SCROLL3: u8 = 8;
const ALL: u8 = SPRITES | SCROLL1 | SCROLL2 | SCROLL3;

/// A range of tile codes, counted in 64 byte units, and the ROM bank that answers it for the kinds in `kinds`.
#[derive(Debug, PartialEq)]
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

#[derive(Debug, PartialEq)]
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

/// Where the CPS-B chip answers on all but a few boards.
const CPS_B_AT: u32 = 0x80_0140;

/// For a chip that has no number to answer with.
const NO_ID: (usize, u16) = (usize::MAX, 0);

/// For a port a board does not have.
pub(crate) const NO_PORT: usize = usize::MAX;

/// Register offsets in the CPS-B chip, in bytes.
#[derive(Debug, PartialEq)]
pub(crate) struct CpsB {
    /// The register that answers with the chip's number, and the number.
    pub id: (usize, u16),
    pub layer_control: usize,
    /// The registers with the pens that hide sprites; a chip without them never does.
    pub priority: Option<[usize; 4]>,
    pub palette_control: usize,
    /// The bits of the layer control register that switch scroll 1, 2 and 3 on.
    pub enable: [u16; 3],
    /// Those of the two star fields.
    pub stars: [u16; 2],
    /// The registers of a chip that multiplies: two factors, then the low and high word of the product.
    pub multiply: Option<[usize; 4]>,
}

/// The games whose cabinets differ in the meaning of their switches.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Title {
    #[default]
    Willow,
    /// 1941: Counter Attack
    CounterAttack1941,
    FinalFight,
    StreetFighter2,
    Forgotten,
    ForgottenJapan,
    Ghouls,
    GhoulsUsa,
    /// Daimakaimura, whose board differs from Ghouls'n Ghosts' in one switch.
    Daimakaimura,
    DaimakaimuraResale,
    Strider,
    StriderUsa,
    DynastyWars,
    UnSquadron,
    Mercs,
    MegaTwins,
    MagicSword,
    CarrierAirWing,
    Nemo,
    ThreeWonders,
    KingOfDragons,
    /// Its first versions, whose bonus switch means other scores.
    KingOfDragonsFirst,
    CaptainCommando,
    KnightsOfTheRound,
    Varth,
    CapcomWorld2,
    QuizAndDragons,
    QuizAndDragonsJapan,
    QuizTonosama2,
    PnickiesJapan,
    Gulunpa,
    MegaMan,
    RockmanJapan,
    /// Pokonyan! Balloon and Magical Pumpkin.
    Pokonyan,
    Ganbare,
    /// The games that keep their settings in an EEPROM: one switch is left, which stops the game.
    Eeprom,
    /// The games without any switches.
    NoSwitches,
}

impl Title {
    /// The switch banks, A to C, as the game leaves the factory.
    pub fn factory_dips(self) -> [u8; 3] {
        match self {
            Title::Willow => [0xFF, 0xFF, 0xFA],
            Title::FinalFight | Title::CaptainCommando | Title::Varth => [0xFF, 0xF4, 0x9F],
            Title::Forgotten => [0xFF, 0xFC, 0xFF],
            Title::ForgottenJapan => [0xFC, 0xFF, 0xFF],
            Title::Ghouls | Title::Daimakaimura | Title::DaimakaimuraResale => [0xFF, 0xFD, 0xFF],
            Title::GhoulsUsa => [0xFF, 0xCD, 0xFF],
            Title::Strider | Title::StriderUsa => [0xFF, 0x8D, 0xFF],
            Title::MegaTwins => [0xFF, 0xDC, 0x9F],
            Title::MagicSword => [0xFF, 0xBC, 0x9F],
            Title::ThreeWonders => [0xFF, 0x9A, 0x99],
            Title::CounterAttack1941
            | Title::StreetFighter2
            | Title::UnSquadron
            | Title::Mercs
            | Title::CarrierAirWing
            | Title::Nemo
            | Title::KingOfDragons
            | Title::KingOfDragonsFirst
            | Title::KnightsOfTheRound => [0xFF, 0xFC, 0x9F],
            Title::CapcomWorld2 => [0xFF, 0xFE, 0xDF],
            Title::QuizAndDragons => [0xFF, 0xF4, 0xFF],
            Title::QuizAndDragonsJapan => [0xFF, 0xFD, 0xDF],
            Title::QuizTonosama2 | Title::PnickiesJapan => [0xFF, 0xFC, 0xDF],
            Title::Gulunpa => [0xFF, 0xFF, 0xDF],
            Title::MegaMan | Title::RockmanJapan => [0xFF, 0xFE, 0xFF],
            Title::Pokonyan => [0xBE, 0xFB, 0xFF],
            Title::DynastyWars | Title::Ganbare | Title::Eeprom | Title::NoSwitches => [0xFF; 3],
        }
    }
}

/// The two sound sides a CPS1 board can have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SoundBoard {
    /// A YM2151 and an OKI M6295.
    Fm,
    /// A QSound chip and a Z80 with an encrypted program; the 68000 of some boards reads the sound ROM.
    QSound { key: kabuki::Key, rom_seen: bool },
}

/// What a B-board has that others have not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Extra {
    Nothing,
    /// Pang! 3's encrypted program and its EEPROM.
    Pang3,
    /// Ganbare! Marine Kun's clock chip and raster interrupts.
    Marine,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Config {
    pub title: Title,
    /// The monitor stands on its side: the picture is turned a quarter turn to the left.
    pub vertical: bool,
    pub cps_b: &'static CpsB,
    pub mapper: &'static Mapper,
    /// The 68000's clock.
    pub clock_hz: u64,
    /// Where the CPS-B chip answers.
    pub cps_b_at: u32,
    pub controls: Controls,
    /// The registers of the CPS-B chip that read the third and fourth input port, and that open the coin slots of
    /// players 3 and 4.
    pub ports: [usize; 3],
    /// Where in the graphics ROMs the star fields are, on boards that show them.
    pub stars: Option<usize>,
    pub sound: SoundBoard,
    pub extra: Extra,
}

/// A 10 MHz board with an FM sound side for two players with three buttons.
const fn board(title: Title, cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    Config {
        title,
        vertical: false,
        cps_b,
        mapper,
        clock_hz: 10_000_000,
        cps_b_at: CPS_B_AT,
        controls: Controls::Sticks {
            players: 2,
            buttons: 3,
        },
        ports: [NO_PORT; 3],
        stars: None,
        sound: SoundBoard::Fm,
        extra: Extra::Nothing,
    }
}

impl Config {
    const fn vertical(mut self) -> Config {
        self.vertical = true;
        self
    }

    const fn at_12_mhz(mut self) -> Config {
        self.clock_hz = 12_000_000;
        self
    }

    const fn controls(mut self, controls: Controls) -> Config {
        self.controls = controls;
        self
    }

    const fn sticks(self, players: u8, buttons: u8) -> Config {
        self.controls(Controls::Sticks { players, buttons })
    }

    const fn ports(mut self, ports: [usize; 3]) -> Config {
        self.ports = ports;
        self
    }

    const fn stars(mut self, at: usize) -> Config {
        self.stars = Some(at);
        self
    }

    const fn extra(mut self, extra: Extra) -> Config {
        self.extra = extra;
        self
    }

    /// The boards with a QSound chip all have a 68000 at 12 MHz.
    const fn qsound(mut self, key: kabuki::Key) -> Config {
        self.sound = SoundBoard::QSound {
            key,
            rom_seen: false,
        };
        self.at_12_mhz()
    }

    const fn sound_rom_seen(mut self) -> Config {
        if let SoundBoard::QSound { key, .. } = self.sound {
            self.sound = SoundBoard::QSound {
                key,
                rom_seen: true,
            };
        }
        self
    }
}

const CPS_B_01: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x26,
    priority: Some([0x28, 0x2A, 0x2C, 0x2E]),
    palette_control: 0x30,
    enable: [0x02, 0x04, 0x08],
    stars: [0x30, 0x30],
    multiply: None,
};

const CPS_B_02: CpsB = CpsB {
    id: (0x20, 0x0002),
    layer_control: 0x2C,
    priority: Some([0x2A, 0x28, 0x26, 0x24]),
    palette_control: 0x22,
    enable: [0x02, 0x04, 0x08],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_03: CpsB = CpsB {
    id: (0x24, 0x0003),
    layer_control: 0x30,
    priority: Some([0x2E, 0x2C, 0x2A, 0x28]),
    palette_control: 0x26,
    enable: [0x20, 0x10, 0x08],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_04: CpsB = CpsB {
    id: (0x20, 0x0004),
    layer_control: 0x2E,
    priority: Some([0x26, 0x30, 0x28, 0x32]),
    palette_control: 0x2A,
    enable: [0x02, 0x04, 0x08],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_05: CpsB = CpsB {
    id: (0x20, 0x0005),
    layer_control: 0x28,
    priority: Some([0x2A, 0x2C, 0x2E, 0x30]),
    palette_control: 0x32,
    enable: [0x02, 0x08, 0x20],
    stars: [0x14, 0x14],
    multiply: None,
};

const CPS_B_11: CpsB = CpsB {
    id: (0x32, 0x0401),
    layer_control: 0x26,
    priority: Some([0x28, 0x2A, 0x2C, 0x2E]),
    palette_control: 0x30,
    enable: [0x08, 0x10, 0x20],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_12: CpsB = CpsB {
    id: (0x20, 0x0402),
    layer_control: 0x2C,
    priority: Some([0x2A, 0x28, 0x26, 0x24]),
    palette_control: 0x22,
    enable: [0x02, 0x04, 0x08],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_13: CpsB = CpsB {
    id: (0x2E, 0x0403),
    layer_control: 0x22,
    priority: Some([0x24, 0x26, 0x28, 0x2A]),
    palette_control: 0x2C,
    enable: [0x20, 0x02, 0x04],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_14: CpsB = CpsB {
    id: (0x1E, 0x0404),
    layer_control: 0x12,
    priority: Some([0x14, 0x16, 0x18, 0x1A]),
    palette_control: 0x1C,
    enable: [0x08, 0x20, 0x10],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_15: CpsB = CpsB {
    id: (0x0E, 0x0405),
    layer_control: 0x02,
    priority: Some([0x04, 0x06, 0x08, 0x0A]),
    palette_control: 0x0C,
    enable: [0x04, 0x02, 0x20],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_16: CpsB = CpsB {
    id: (0x00, 0x0406),
    layer_control: 0x0C,
    priority: Some([0x0A, 0x08, 0x06, 0x04]),
    palette_control: 0x02,
    enable: [0x10, 0x0A, 0x0A],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_17: CpsB = CpsB {
    id: (0x08, 0x0407),
    layer_control: 0x14,
    priority: Some([0x12, 0x10, 0x0E, 0x0C]),
    palette_control: 0x0A,
    enable: [0x08, 0x14, 0x02],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_18: CpsB = CpsB {
    id: (0x10, 0x0408),
    layer_control: 0x1C,
    priority: Some([0x1A, 0x18, 0x16, 0x14]),
    palette_control: 0x12,
    enable: [0x10, 0x08, 0x02],
    stars: [0, 0],
    multiply: None,
};

/// The later chip in its usual wiring: no number, but it multiplies.
const CPS_B_21: CpsB = CpsB {
    id: (0x32, 0xFFFF),
    layer_control: 0x26,
    priority: Some([0x28, 0x2A, 0x2C, 0x2E]),
    palette_control: 0x30,
    enable: [0x02, 0x04, 0x08],
    stars: [0x30, 0x30],
    multiply: Some([0x00, 0x02, 0x04, 0x06]),
};

/// The battery-backed chip can have its registers anywhere: these are the games that moved them.
const CPS_B_21_3WONDERS: CpsB = CpsB {
    id: (0x32, 0x0800),
    layer_control: 0x28,
    priority: Some([0x26, 0x24, 0x22, 0x20]),
    palette_control: 0x30,
    enable: [0x20, 0x04, 0x08],
    stars: [0x12, 0x12],
    multiply: Some([0x0E, 0x0C, 0x0A, 0x08]),
};

const CPS_B_21_KOD: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x20,
    priority: Some([0x2E, 0x2C, 0x2A, 0x28]),
    palette_control: 0x30,
    enable: [0x30, 0x08, 0x30],
    stars: [0, 0],
    multiply: Some([0x1E, 0x1C, 0x1A, 0x18]),
};

const CPS_B_21_CAPTCOMM: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x20,
    priority: Some([0x2E, 0x2C, 0x2A, 0x28]),
    palette_control: 0x30,
    enable: [0x20, 0x12, 0x12],
    stars: [0, 0],
    multiply: Some([0x06, 0x04, 0x02, 0x00]),
};

const CPS_B_21_KNIGHTS: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x28,
    priority: Some([0x26, 0x24, 0x22, 0x20]),
    palette_control: 0x30,
    enable: [0x20, 0x10, 0x02],
    stars: [0, 0],
    multiply: Some([0x06, 0x04, 0x02, 0x00]),
};

const CPS_B_21_VARTH: CpsB = CpsB {
    id: (0x32, 0xFFFF),
    layer_control: 0x20,
    priority: Some([0x2E, 0x2C, 0x2A, 0x28]),
    palette_control: 0x30,
    enable: [0x20, 0x04, 0x02],
    stars: [0, 0],
    multiply: Some([0x0E, 0x0C, 0x0A, 0x08]),
};

const CPS_B_21_CWORLD2: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x20,
    priority: Some([0x2E, 0x2C, 0x2A, 0x28]),
    palette_control: 0x30,
    enable: [0x20, 0x14, 0x14],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_QAD: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x2C,
    priority: None,
    palette_control: 0x12,
    enable: [0x14, 0x02, 0x14],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_WOF: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x22,
    priority: Some([0x24, 0x26, 0x28, 0x2A]),
    palette_control: 0x2C,
    enable: [0x10, 0x08, 0x04],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_DINO: CpsB = CpsB {
    id: NO_ID,
    layer_control: 0x0A,
    priority: Some([0x0C, 0x0E, 0x00, 0x02]),
    palette_control: 0x04,
    enable: [0x16, 0x16, 0x16],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_PUNISHER: CpsB = CpsB {
    id: (0x0E, 0x0C00),
    layer_control: 0x12,
    priority: Some([0x14, 0x16, 0x08, 0x0A]),
    palette_control: 0x0C,
    enable: [0x04, 0x02, 0x20],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_SLAMMAST: CpsB = CpsB {
    id: (0x2E, 0x0C01),
    layer_control: 0x16,
    priority: Some([0x00, 0x02, 0x28, 0x2A]),
    palette_control: 0x2C,
    enable: [0x04, 0x08, 0x10],
    stars: [0, 0],
    multiply: None,
};

const CPS_B_21_MBOMBRD: CpsB = CpsB {
    id: (0x1E, 0x0C02),
    layer_control: 0x2A,
    priority: Some([0x2C, 0x2E, 0x30, 0x32]),
    palette_control: 0x1C,
    enable: [0x04, 0x08, 0x10],
    stars: [0, 0],
    multiply: None,
};

const YI24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x01FFF, 0),
        range(SCROLL3, 0x02000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x047FF, 0),
        range(SCROLL2, 0x04800, 0x07FFF, 0),
    ],
};

const YI22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x01FFF, 0),
        range(SCROLL3, 0x02000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x047FF, 1),
        range(SCROLL2, 0x04800, 0x07FFF, 1),
    ],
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
        range(SPRITES, 0x00000, 0x043FF, 0),
        range(SCROLL1, 0x04400, 0x04BFF, 0),
        range(SCROLL3, 0x04C00, 0x05FFF, 0),
        range(SCROLL2, 0x06000, 0x07FFF, 0),
    ],
};

const S222B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x043FF, 1),
        range(SCROLL1, 0x04400, 0x04BFF, 1),
        range(SCROLL3, 0x04C00, 0x05FFF, 1),
        range(SCROLL2, 0x06000, 0x07FFF, 1),
    ],
};

const WL24B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x04FFF, 0),
        range(SCROLL3, 0x05000, 0x06FFF, 0),
        range(SCROLL1, 0x07000, 0x07FFF, 0),
        range(SCROLL2, 0x00000, 0x03FFF, 1),
    ],
};

const WL22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x04FFF, 1),
        range(SCROLL3, 0x05000, 0x06FFF, 1),
        range(SCROLL1, 0x07000, 0x07FFF, 1),
        range(SCROLL2, 0x00000, 0x03FFF, 2),
    ],
};

/// Forgotten Worlds' PALs, LW621 and LWCHR.
const LW621: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x07FFF, 0),
        range(SCROLL1, 0x00000, 0x1FFFF, 0),
        range(SCROLL2 | SCROLL3, 0x00000, 0x1FFFF, 1),
    ],
};

const DM620: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x2000, 0x2000],
    ranges: &[
        range(SCROLL3, 0x08000, 0x0BFFF, 1),
        range(SPRITES, 0x02000, 0x03FFF, 2),
        range(ALL, 0x00000, 0x1FFFF, 0),
    ],
};

const DM22A: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x2000, 0x2000],
    ranges: &[
        range(SPRITES, 0x00000, 0x01FFF, 0),
        range(SCROLL1, 0x02000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x07FFF, 1),
        range(SCROLL3, 0x00000, 0x1FFFF, 2),
        range(SPRITES, 0x02000, 0x03FFF, 3),
    ],
};

const DAM63B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x01FFF, 0),
        range(SCROLL1, 0x02000, 0x02FFF, 0),
        range(SCROLL2, 0x04000, 0x07FFF, 0),
        range(SCROLL3, 0x00000, 0x1FFFF, 1),
        range(SPRITES, 0x02000, 0x03FFF, 1),
    ],
};

const ST24M1: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x04FFF, 0),
        range(SCROLL2, 0x04000, 0x07FFF, 0),
        range(SCROLL3, 0x00000, 0x07FFF, 1),
        range(SCROLL1, 0x07000, 0x07FFF, 1),
    ],
};

const ST22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x04FFF, 1),
        range(SCROLL2, 0x04000, 0x07FFF, 1),
        range(SCROLL3, 0x00000, 0x03FFF, 2),
        range(SCROLL3, 0x04000, 0x07FFF, 3),
        range(SCROLL1, 0x07000, 0x07FFF, 3),
    ],
};

const TK22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x05FFF, 1),
        range(SCROLL1, 0x06000, 0x07FFF, 1),
        range(SCROLL3, 0x00000, 0x03FFF, 2),
        range(SCROLL2, 0x04000, 0x07FFF, 3),
    ],
};

const TK24B1: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x05FFF, 0),
        range(SCROLL1, 0x06000, 0x07FFF, 0),
        range(SCROLL2, 0x04000, 0x07FFF, 1),
        range(SCROLL3, 0x00000, 0x03FFF, 1),
    ],
};

const AR24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x02FFF, 0),
        range(SCROLL1, 0x03000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x05FFF, 0),
        range(SCROLL3, 0x06000, 0x07FFF, 0),
    ],
};

const AR22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x02FFF, 0),
        range(SCROLL1, 0x03000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x05FFF, 1),
        range(SCROLL3, 0x06000, 0x07FFF, 1),
    ],
};

/// Every kind of tile can be anywhere: ARA63B, CD63B, PS63B and TK263B.
const WHOLE_64K: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(ALL, 0x00000, 0x07FFF, 0),
        range(ALL, 0x08000, 0x0FFFF, 1),
    ],
};

const O224B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x4000],
    ranges: &[
        range(SCROLL1, 0x00000, 0x00BFF, 0),
        range(SCROLL2, 0x00C00, 0x03BFF, 0),
        range(SCROLL3, 0x03C00, 0x04BFF, 0),
        range(SPRITES, 0x04C00, 0x07FFF, 0),
        range(SPRITES, 0x08000, 0x0A7FF, 1),
        range(SCROLL2, 0x0A800, 0x0B7FF, 1),
        range(SCROLL3, 0x0B800, 0x0BFFF, 1),
    ],
};

const MS24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x04FFF, 0),
        range(SCROLL2, 0x05000, 0x06FFF, 0),
        range(SCROLL3, 0x07000, 0x07FFF, 0),
    ],
};

const MS22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x04FFF, 1),
        range(SCROLL2, 0x05000, 0x06FFF, 1),
        range(SCROLL3, 0x07000, 0x07FFF, 1),
    ],
};

const CK24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x02FFF, 0),
        range(SCROLL1, 0x03000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x06FFF, 0),
        range(SCROLL3, 0x07000, 0x07FFF, 0),
    ],
};

const CK22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x02FFF, 0),
        range(SCROLL1, 0x03000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x06FFF, 1),
        range(SCROLL3, 0x07000, 0x07FFF, 1),
    ],
};

const NM24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x047FF, 0),
        range(SPRITES | SCROLL2, 0x04800, 0x067FF, 0),
        range(SCROLL3, 0x06800, 0x07FFF, 0),
    ],
};

const CA24B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x02FFF, 0),
        range(SCROLL3, 0x03000, 0x04FFF, 0),
        range(SCROLL1, 0x05000, 0x057FF, 0),
        range(SPRITES | SCROLL2, 0x05800, 0x07FFF, 0),
    ],
};

const CA22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x02FFF, 0),
        range(SCROLL3, 0x03000, 0x03FFF, 0),
        range(SCROLL3, 0x04000, 0x04FFF, 1),
        range(SCROLL1, 0x05000, 0x057FF, 1),
        range(SPRITES | SCROLL2, 0x05800, 0x07FFF, 1),
    ],
};

const RT24B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x053FF, 0),
        range(SCROLL1, 0x05400, 0x06FFF, 0),
        range(SCROLL3, 0x07000, 0x07FFF, 0),
        range(SCROLL3, 0x00000, 0x03FFF, 1),
        range(SCROLL2, 0x02800, 0x07FFF, 1),
        range(SPRITES, 0x05400, 0x07FFF, 1),
    ],
};

const RT22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x053FF, 1),
        range(SCROLL1, 0x05400, 0x06FFF, 1),
        range(SCROLL3, 0x07000, 0x07FFF, 1),
        range(SCROLL3, 0x00000, 0x03FFF, 2),
        range(SCROLL2, 0x02800, 0x03FFF, 2),
        range(SCROLL2, 0x04000, 0x07FFF, 3),
        range(SPRITES, 0x05400, 0x07FFF, 3),
    ],
};

const KD29B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x07FFF, 0),
        range(SPRITES, 0x08000, 0x08FFF, 1),
        range(SCROLL2, 0x09000, 0x0BFFF, 1),
        range(SCROLL1, 0x0C000, 0x0D7FF, 1),
        range(SCROLL3, 0x0D800, 0x0FFFF, 1),
    ],
};

const KD22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SPRITES, 0x04000, 0x07FFF, 1),
        range(SPRITES, 0x08000, 0x08FFF, 2),
        range(SCROLL2, 0x09000, 0x0BFFF, 2),
        range(SCROLL1, 0x0C000, 0x0D7FF, 3),
        range(SCROLL3, 0x0D800, 0x0FFFF, 3),
    ],
};

const CC63B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x07FFF, 0),
        range(ALL, 0x08000, 0x0FFFF, 1),
    ],
};

const KR63B: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x07FFF, 0),
        range(SCROLL1, 0x08000, 0x09FFF, 1),
        range(SPRITES | SCROLL2, 0x08000, 0x0CFFF, 1),
        range(SCROLL3, 0x0D000, 0x0FFFF, 1),
    ],
};

const KR22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000, 0x4000, 0x4000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x03FFF, 0),
        range(SPRITES | SCROLL2, 0x04000, 0x07FFF, 1),
        range(SPRITES | SCROLL2, 0x08000, 0x087FF, 2),
        range(SCROLL1, 0x08800, 0x097FF, 2),
        range(SPRITES | SCROLL2, 0x09800, 0x0BFFF, 2),
        range(SPRITES | SCROLL2, 0x0C000, 0x0CFFF, 3),
        range(SCROLL3, 0x0D000, 0x0FFFF, 3),
    ],
};

/// Every kind of tile can be anywhere: VA24B, VA63B and QAD63B.
const WHOLE_32K: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[range(ALL, 0x00000, 0x07FFF, 0)],
};

const VA22B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(ALL, 0x00000, 0x03FFF, 0),
        range(ALL, 0x04000, 0x07FFF, 1),
    ],
};

const Q522B: Mapper = Mapper {
    bank_sizes: &[0x4000, 0x4000],
    ranges: &[
        range(SPRITES | SCROLL2, 0x00000, 0x03FFF, 0),
        range(SPRITES | SCROLL2, 0x04000, 0x06FFF, 1),
        range(SCROLL3, 0x07000, 0x077FF, 1),
        range(SCROLL1, 0x07800, 0x07FFF, 1),
    ],
};

const QD22B: Mapper = Mapper {
    bank_sizes: &[0x4000],
    ranges: &[range(ALL, 0x00000, 0x03FFF, 0)],
};

/// The same for MB63B and TN2292.
const WHOLE_96K: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000, 0x8000],
    ranges: &[
        range(ALL, 0x00000, 0x07FFF, 0),
        range(ALL, 0x08000, 0x0FFFF, 1),
        range(ALL, 0x10000, 0x17FFF, 2),
    ],
};

/// The same for RCM63B and SFZ63B.
const WHOLE_128K: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000, 0x8000, 0x8000],
    ranges: &[
        range(ALL, 0x00000, 0x07FFF, 0),
        range(ALL, 0x08000, 0x0FFFF, 1),
        range(ALL, 0x10000, 0x17FFF, 2),
        range(ALL, 0x18000, 0x1FFFF, 3),
    ],
};

const GBPR2: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x03FFF, 0),
        range(SCROLL1, 0x04000, 0x07FFF, 0),
        range(SCROLL2, 0x08000, 0x0BFFF, 1),
        range(SCROLL3, 0x0C000, 0x0FFFF, 1),
    ],
};

const GULUNPA: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SCROLL1, 0x00000, 0x07FFF, 0),
        range(SCROLL3, 0x04000, 0x05FFF, 0),
        range(SCROLL2, 0x02000, 0x03FFF, 0),
        range(SPRITES, 0x06000, 0x07FFF, 0),
    ],
};

const PKB10B: Mapper = Mapper {
    bank_sizes: &[0x8000],
    ranges: &[
        range(SCROLL1, 0x00000, 0x00FFF, 0),
        range(SPRITES | SCROLL2, 0x01000, 0x05FFF, 0),
        range(SCROLL3, 0x06000, 0x07FFF, 0),
    ],
};

const CP1B1F: Mapper = Mapper {
    bank_sizes: &[0x10000],
    ranges: &[range(ALL, 0x00000, 0x0FFFF, 0)],
};

const POKONYAN: Mapper = Mapper {
    bank_sizes: &[0x8000, 0x8000, 0x8000],
    ranges: &[
        range(SPRITES, 0x00000, 0x02FFF, 0),
        range(SCROLL1, 0x07000, 0x07FFF, 0),
        range(SCROLL3, 0x03000, 0x03FFF, 0),
        range(SCROLL2, 0x04000, 0x06FFF, 0),
    ],
};

const fn final_fight(cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    board(Title::FinalFight, cps_b, mapper)
}

const fn world_warrior(cps_b: &'static CpsB) -> Config {
    board(Title::StreetFighter2, cps_b, &STF29)
        .controls(Controls::Fighter)
        .ports([0x36, NO_PORT, NO_PORT])
}

/// The revisions of 910228, whose PAL puts the CPS-B chip elsewhere.
const fn moved_world_warrior() -> Config {
    let mut config = world_warrior(&CPS_B_18).ports([0x3C, NO_PORT, NO_PORT]);
    config.cps_b_at = 0x80_01C0;
    config
}

const fn forgotten(title: Title) -> Config {
    board(title, &CPS_B_01, &LW621)
        .controls(Controls::Dials)
        .stars(0x20_0000)
}

const fn daimakaimura(title: Title, cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    board(title, cps_b, mapper).sticks(2, 2)
}

const fn strider(title: Title, cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    board(title, cps_b, mapper).stars(0)
}

const MERCS: Config = board(Title::Mercs, &CPS_B_12, &O224B)
    .vertical()
    .sticks(3, 2)
    .ports([0x36, NO_PORT, 0x34]);

const fn king_of_dragons(title: Title, mapper: &'static Mapper) -> Config {
    board(title, &CPS_B_21_KOD, mapper)
        .sticks(3, 2)
        .ports([0x36, NO_PORT, 0x34])
}

const fn knights(mapper: &'static Mapper) -> Config {
    board(Title::KnightsOfTheRound, &CPS_B_21_KNIGHTS, mapper)
        .sticks(3, 2)
        .ports([0x36, NO_PORT, 0x34])
}

const fn varth(cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    board(Title::Varth, cps_b, mapper).vertical().at_12_mhz()
}

const fn quiz(title: Title, cps_b: &'static CpsB, mapper: &'static Mapper) -> Config {
    board(title, cps_b, mapper)
        .controls(Controls::Quiz)
        .at_12_mhz()
}

const fn warriors_of_fate(cps_b: &'static CpsB) -> Config {
    board(Title::Eeprom, cps_b, &WHOLE_64K)
        .qsound(kabuki::WOF)
        .sticks(3, 2)
}

const fn wrestlers(cps_b: &'static CpsB) -> Config {
    board(Title::Eeprom, cps_b, &WHOLE_96K)
        .qsound(kabuki::SLAMMAST)
        .controls(Controls::Wrestlers)
}

/// The CPS Changer, a CPS1 board as a home console.
const fn console(mapper: &'static Mapper) -> Config {
    board(Title::NoSwitches, &CPS_B_21, mapper)
        .controls(Controls::Console)
        .at_12_mhz()
}

/// The B-board of a game, by its MAME set name.
pub(crate) fn config(game: &str) -> Option<Config> {
    Some(match game {
        "willow" | "willowu" | "willowuo" => board(Title::Willow, &CPS_B_03, &WL24B),
        "willowj" => board(Title::Willow, &CPS_B_03, &WL22B),
        "1941" | "1941r1" | "1941u" => {
            board(Title::CounterAttack1941, &CPS_B_05, &YI24B).vertical()
        }
        "1941j" => board(Title::CounterAttack1941, &CPS_B_05, &YI22B).vertical(),
        "ffight" | "ffighta" | "ffightu" | "ffightu1" => final_fight(&CPS_B_04, &S224B),
        "ffightua" => final_fight(&CPS_B_01, &S224B),
        "ffightub" => final_fight(&CPS_B_03, &S224B),
        "ffightuc" => final_fight(&CPS_B_05, &S224B),
        "ffightj" => final_fight(&CPS_B_04, &S222B),
        "ffightj1" => final_fight(&CPS_B_01, &S222B),
        "ffightj2" => final_fight(&CPS_B_02, &S222B),
        "ffightj3" => final_fight(&CPS_B_03, &S222B),
        "ffightj4" => final_fight(&CPS_B_05, &S222B),
        "sf2" | "sf2ug" => world_warrior(&CPS_B_11),
        "sf2ea" | "sf2eb" | "sf2em" | "sf2en" | "sf2ua" | "sf2ub" | "sf2uk" | "sf2um"
        | "sf2j17" | "sf2ja" | "sf2jl" => world_warrior(&CPS_B_17),
        "sf2ed" | "sf2ud" => world_warrior(&CPS_B_05),
        "sf2ee" | "sf2ue" => moved_world_warrior(),
        "sf2ef" | "sf2uf" | "sf2jf" => world_warrior(&CPS_B_15),
        "sf2uc" | "sf2jc" => world_warrior(&CPS_B_12),
        "sf2uh" | "sf2j" | "sf2jh" => world_warrior(&CPS_B_13),
        "sf2ui" => world_warrior(&CPS_B_14),
        "sf2ce" | "sf2ceea" | "sf2ceec" | "sf2ceua" | "sf2ceub" | "sf2ceuc" | "sf2cet"
        | "sf2ceja" | "sf2cejb" | "sf2cejc" | "sf2hf" | "sf2hfu" | "sf2hfj" => {
            world_warrior(&CPS_B_21).at_12_mhz()
        }
        "forgottn" | "forgottna" | "forgottnu" | "forgottnue" | "forgottnuc" | "forgottnua"
        | "forgottnuaa" | "lostwrld" | "lostwrldo" => forgotten(Title::Forgotten),
        "forgottnj" => forgotten(Title::ForgottenJapan),
        "ghouls" => daimakaimura(Title::Ghouls, &CPS_B_01, &DM620),
        "ghoulsu" => daimakaimura(Title::GhoulsUsa, &CPS_B_01, &DM620),
        "daimakai" => daimakaimura(Title::Daimakaimura, &CPS_B_01, &DM22A),
        "daimakair" => daimakaimura(Title::DaimakaimuraResale, &CPS_B_21, &DAM63B).at_12_mhz(),
        "strider" => strider(Title::Strider, &CPS_B_01, &ST24M1),
        "striderua" => strider(Title::StriderUsa, &CPS_B_01, &ST24M1),
        "striderj" => strider(Title::Strider, &CPS_B_01, &ST22B),
        "striderjr" => strider(Title::Strider, &CPS_B_21, &ST24M1).at_12_mhz(),
        "dynwar" => board(Title::DynastyWars, &CPS_B_02, &TK24B1),
        "dynwara" | "dynwarj" => board(Title::DynastyWars, &CPS_B_02, &TK22B),
        "dynwarjr" => board(Title::DynastyWars, &CPS_B_21, &TK22B).at_12_mhz(),
        "unsquad" => board(Title::UnSquadron, &CPS_B_11, &AR24B),
        "area88" => board(Title::UnSquadron, &CPS_B_11, &AR22B),
        "area88r" => board(Title::UnSquadron, &CPS_B_21, &WHOLE_64K).at_12_mhz(),
        "mercs" | "mercsu" | "mercsur1" | "mercsj" => MERCS,
        "mtwins" => board(Title::MegaTwins, &CPS_B_14, &CK24B),
        "chikij" => board(Title::MegaTwins, &CPS_B_14, &CK22B),
        "msword" | "mswordr1" | "mswordu" => board(Title::MagicSword, &CPS_B_13, &MS24B),
        "mswordj" => board(Title::MagicSword, &CPS_B_13, &MS22B),
        "cawing" | "cawingr1" | "cawingur1" => board(Title::CarrierAirWing, &CPS_B_16, &CA24B),
        "cawingu" => board(Title::CarrierAirWing, &CPS_B_05, &CA22B),
        "cawingj" => board(Title::CarrierAirWing, &CPS_B_16, &CA22B),
        "cawingjr" => board(Title::CarrierAirWing, &CPS_B_21, &WHOLE_64K).at_12_mhz(),
        "nemo" | "nemor1" | "nemoj" => board(Title::Nemo, &CPS_B_15, &NM24B),
        "3wonders" | "3wondersr1" | "3wondersu" => {
            board(Title::ThreeWonders, &CPS_B_21_3WONDERS, &RT24B)
        }
        "wonder3" => board(Title::ThreeWonders, &CPS_B_21_3WONDERS, &RT22B),
        "kod" | "kodu" | "kodj" => king_of_dragons(Title::KingOfDragons, &KD29B),
        "kodja" => king_of_dragons(Title::KingOfDragons, &KD22B),
        "kodr1" | "kodr2" => king_of_dragons(Title::KingOfDragonsFirst, &KD29B),
        "captcomm" | "captcommr1" | "captcommu" | "captcommj" | "captcommjr1" => {
            board(Title::CaptainCommando, &CPS_B_21_CAPTCOMM, &CC63B)
                .sticks(4, 2)
                .ports([0x36, 0x38, 0x34])
        }
        "knights" | "knightsu" | "knightsj" => knights(&KR63B),
        "knightsja" => knights(&KR22B),
        "varth" | "varthr1" | "varthu" => varth(&CPS_B_04, &WHOLE_32K),
        "varthj" => varth(&CPS_B_21_VARTH, &VA22B),
        "varthjr" => varth(&CPS_B_21_VARTH, &WHOLE_32K),
        "cworld2j" | "cworld2jb" => {
            quiz(Title::CapcomWorld2, &CPS_B_21_CWORLD2, &Q522B).ports([0x36, NO_PORT, 0x34])
        }
        "cworld2ja" => quiz(Title::CapcomWorld2, &CPS_B_21, &Q522B),
        "qad" => quiz(Title::QuizAndDragons, &CPS_B_21_QAD, &QD22B).ports([0x36, NO_PORT, NO_PORT]),
        "qadjr" => {
            quiz(Title::QuizAndDragonsJapan, &CPS_B_21, &WHOLE_32K).ports([0x36, 0x38, 0x34])
        }
        "qtono2j" => quiz(Title::QuizTonosama2, &CPS_B_21, &WHOLE_96K).ports([0x36, 0x38, 0x34]),
        "pnickj" => board(Title::PnickiesJapan, &CPS_B_21, &PKB10B).at_12_mhz(),
        "gulunpa" => board(Title::Gulunpa, &CPS_B_21, &GULUNPA).sticks(2, 2),
        "megaman" | "megamana" => board(Title::MegaMan, &CPS_B_21, &WHOLE_128K).at_12_mhz(),
        "rockmanj" => board(Title::RockmanJapan, &CPS_B_21, &WHOLE_128K).at_12_mhz(),
        "pokonyan" => board(Title::Pokonyan, &CPS_B_21, &POKONYAN).ports([0x36, NO_PORT, NO_PORT]),
        "mpumpkin" => board(Title::Pokonyan, &CPS_B_21, &WHOLE_128K).controls(Controls::Handle),
        "ganbare" => board(Title::Ganbare, &CPS_B_21, &GBPR2)
            .sticks(1, 2)
            .extra(Extra::Marine),
        "pang3" | "pang3r1" | "pang3j" => board(Title::NoSwitches, &CPS_B_21, &CP1B1F)
            .at_12_mhz()
            .sticks(2, 1)
            .extra(Extra::Pang3),
        "wof" | "wofu" | "wofj" => warriors_of_fate(&CPS_B_21_WOF),
        "wofr1" | "wofa" => warriors_of_fate(&CPS_B_21),
        "dino" | "dinou" | "dinoa" | "dinoj" => board(Title::Eeprom, &CPS_B_21_DINO, &WHOLE_64K)
            .qsound(kabuki::DINO)
            .sticks(3, 2),
        "punisher" | "punisheru" | "punisherh" | "punisherj" => {
            board(Title::Eeprom, &CPS_B_21_PUNISHER, &WHOLE_64K)
                .qsound(kabuki::PUNISHER)
                .sticks(2, 2)
        }
        "slammast" | "slammastu" | "mbomberj" => wrestlers(&CPS_B_21_SLAMMAST).sound_rom_seen(),
        "mbombrd" | "mbombrdj" => wrestlers(&CPS_B_21_MBOMBRD),
        "sfzch" | "sfach" | "sfzbch" => console(&WHOLE_128K).stars(0),
        "wofch" => console(&WHOLE_64K).qsound(kabuki::WOF),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_is_set_up_as_its_game_needs() {
        let clocks = |name| config(name).unwrap().clock_hz;
        assert_eq!(
            (clocks("ghouls"), clocks("daimakair")),
            (10_000_000, 12_000_000)
        );
        assert!(config("varthjr").unwrap().vertical && !config("nemo").unwrap().vertical);
        assert_eq!(config("mercs").unwrap().ports, [0x36, NO_PORT, 0x34]);
        assert!(matches!(
            config("wofch").unwrap().sound,
            SoundBoard::QSound { .. }
        ));
        assert_eq!(config("cps1mult"), None);
    }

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
