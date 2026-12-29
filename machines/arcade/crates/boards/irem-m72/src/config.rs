//! What differs from game to game: which board it runs on, where that board has its memory, and how samples are played
//! (facts I1-I9).

/// A board of the family. Seen by the program they differ in where things are, in the tile format, and in the parts
/// the bigger ones add.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Three boards; the Z80's program is in RAM the V30 fills, and most games have an 8751.
    M72,
    /// The M72 with a ROM for the Z80 and no 8751.
    M81,
    /// A second set of sprites, a wide background map and scrolling by line.
    M82,
    /// The M81's parts on fewer boards, with another tile format. The M85 is one of these.
    M84,
}

/// A game, whatever board and country its version is for: each has its own switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Title {
    RType,
    RTypePrototype,
    NinjaSpirit,
    ImageFight,
    DragonBreed,
    RType2,
    HammerinHarry,
    AirDuel,
    KenGo,
}

impl Title {
    /// The switch banks, 1 and 2, as the game leaves the factory (fact I11).
    pub fn factory_dips(self) -> [u8; 2] {
        match self {
            Title::RType => [0xFB, 0xFD],
            Title::RTypePrototype => [0xFF, 0xFD],
            Title::NinjaSpirit | Title::ImageFight | Title::DragonBreed => [0xFF, 0xF5],
            Title::RType2 => [0xFF, 0xF7],
            Title::HammerinHarry => [0xBF, 0xFD],
            Title::AirDuel | Title::KenGo => [0xBF, 0xFF],
        }
    }
}

/// How samples get to the converter (facts I40-I46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Samples {
    /// The game has none.
    None,
    /// The Z80 writes them, from an address it sets itself, at a steady interrupt.
    Addressed,
    /// The 8751 plays the sample the Z80 names, or, with `direct`, the V30.
    Mcu { direct: bool },
    /// An 8751 whose program is not known: the V30 names the sample. `jump` is where the 8751 sends the V30 at the
    /// start; with `nmi` the Z80 plays the sample at a steady interrupt, else the hardware does.
    Simulated { jump: (u16, u16), nmi: bool },
}

/// How far a layer is moved from its scroll registers, upright and with the screen flipped (fact I24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift {
    pub x: [i32; 2],
    pub y: [i32; 2],
}

const fn shift(x: [i32; 2], y: [i32; 2]) -> Shift {
    Shift { x, y }
}

/// Where the program ROMs are seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// From 0 for this many bytes.
    Low(usize),
    /// The second half of 256 KB goes to `$60000`.
    Split,
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub title: Title,
    pub family: Family,
    pub program: Program,
    /// The V35 with its encrypted program in place of the V30 and the interrupt controller.
    pub v35: bool,
    /// Work RAM, then the RAM of the foreground and the background, and the colours of the sprites and the tiles.
    pub work: u32,
    pub maps: [u32; 2],
    pub palettes: [u32; 2],
    /// The background has tile ROMs of its own.
    pub own_tiles: bool,
    /// Of the foreground and the background.
    pub shifts: [Shift; 2],
    pub samples: Samples,
    /// The monitor stands on its side.
    pub vertical: bool,
    /// The second half of each sprite ROM pair is a smaller chip, seen twice.
    pub small_sprites: bool,
}

const UPRIGHT: [i32; 2] = [-128, -128];

const M72: Config = Config {
    title: Title::RType,
    family: Family::M72,
    program: Program::Low(0x8_0000),
    v35: false,
    work: 0xA_0000,
    maps: [0xD_0000, 0xD_8000],
    palettes: [0xC_8000, 0xC_C000],
    own_tiles: true,
    shifts: [shift([0, 0], UPRIGHT); 2],
    samples: Samples::Mcu { direct: false },
    vertical: false,
    small_sprites: false,
};

const M81: Config = Config {
    family: Family::M81,
    own_tiles: false,
    shifts: [shift([4, 3], UPRIGHT), shift([6, 0], [-128, 16])],
    samples: Samples::Addressed,
    ..M72
};

const M84: Config = Config {
    family: Family::M84,
    work: 0xE_0000,
    maps: [0xD_0000, 0xD_4000],
    palettes: [0xA_0000, 0xA_8000],
    shifts: [shift([4, 3], UPRIGHT), shift([6, 0], UPRIGHT)],
    ..M81
};

const M82: Config = Config {
    family: Family::M82,
    work: 0xD_0000,
    maps: [0xA_C000, 0xB_0000],
    palettes: [0xC_C000, 0xA_4000],
    shifts: [shift([4, 0], UPRIGHT), shift([6, 256], UPRIGHT)],
    ..M81
};

/// The game `name`; `None` for one this board does not know.
pub fn config(name: &str) -> Option<Config> {
    Some(match name {
        "rtype" | "rtypej" | "rtypejp" | "rtypeu" => Config {
            title: if name == "rtypejp" {
                Title::RTypePrototype
            } else {
                Title::RType
            },
            program: Program::Low(0x4_0000),
            work: 0x4_0000,
            samples: Samples::None,
            small_sprites: true,
            ..M72
        },
        "nspirit" | "nspiritj" => Config {
            title: Title::NinjaSpirit,
            ..M72
        },
        "imgfight" | "imgfightj" => Config {
            title: Title::ImageFight,
            vertical: true,
            ..M72
        },
        "airduelm72" | "airdueljm72" => Config {
            title: Title::AirDuel,
            samples: Samples::Mcu { direct: true },
            vertical: true,
            ..M72
        },
        "dbreedjm72" => Config {
            title: Title::DragonBreed,
            work: 0x9_0000,
            ..M72
        },
        "dbreedm72" => Config {
            title: Title::DragonBreed,
            work: 0x9_0000,
            samples: Samples::Simulated {
                jump: (0x0000, 0x006C),
                nmi: true,
            },
            ..M72
        },
        "dkgensanm72" => Config {
            title: Title::HammerinHarry,
            samples: Samples::Simulated {
                jump: (0x1000, 0x003D),
                nmi: false,
            },
            ..M72
        },
        "dbreed" => Config {
            title: Title::DragonBreed,
            program: Program::Split,
            work: 0x8_8000,
            ..M81
        },
        "hharry" => Config {
            title: Title::HammerinHarry,
            ..M81
        },
        "hharryu" | "dkgensan" | "dkgensana" | "dkgensanm82" => Config {
            title: Title::HammerinHarry,
            ..M84
        },
        "rtype2" | "rtype2j" | "rtype2jc" => Config {
            title: Title::RType2,
            palettes: [0xC_8000, 0xD_8000],
            shifts: [shift([4, 0], [-128, 16]); 2],
            ..M84
        },
        "ltswords" | "kengo" | "kengoj" => Config {
            title: Title::KenGo,
            program: Program::Low(0x4_0000),
            v35: true,
            maps: [0x8_0000, 0x8_4000],
            ..M84
        },
        "airduel" | "airduelu" => Config {
            title: Title::AirDuel,
            vertical: true,
            ..M82
        },
        _ => return None,
    })
}
