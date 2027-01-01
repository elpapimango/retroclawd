//! What differs between the games: memory maps, screens, graphics formats, sound sides and cabinets (facts V1-V39).

use std::ops::Range;

/// What a 64 KB page of the 68000's address space holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Area {
    Rom,
    Ram,
    Sprites,
    /// A tile chip's memory.
    Tiles(usize),
    /// A tile chip's three registers.
    TileRegisters(usize),
    Palette,
    /// The sprite chip's registers, the causes of the interrupt and, on some boards, the way to the sound CPU.
    SpriteRegisters,
    Inputs,
    Eeprom,
    Ymz,
    /// A single word of RAM, which the power-on test writes past the end of a memory.
    Word(usize),
}

/// How a tile chip's memory is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileMemory {
    /// All 32 KB, and as much again that the chip does not see.
    Whole,
    /// Only the 16 KB of the 8 x 8 map, repeated.
    Small,
}

/// How the pixels of a layer are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileFormat {
    /// Four bits a pixel, the high half of a byte first.
    Four,
    /// Four bits a pixel in the first half of the region; two more in the last quarter.
    Six,
    /// Eight bits a pixel, in pairs of two pixels.
    Eight,
}

#[derive(Debug)]
pub(crate) struct Layer {
    pub memory: TileMemory,
    pub format: TileFormat,
    /// Bytes at the start of the region that the chip does not reach.
    pub skip: usize,
    /// The first colour, the colours of a palette and the number of palettes.
    pub base: u16,
    pub granularity: u16,
    pub palettes: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpriteFormat {
    /// Four bits a pixel, the high half of a byte first.
    Four,
    /// The same with the low half first.
    FourSwapped,
}

#[derive(Debug)]
pub(crate) struct Sprites {
    pub format: SpriteFormat,
    /// The list has sizes in its entries and no zoom.
    pub plain_list: bool,
    /// Colours of a palette.
    pub granularity: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    None,
    Left,
    Right,
}

#[derive(Debug)]
pub(crate) struct Screen {
    /// The sprite chip's picture, which the monitor shows `shown` of in every line.
    pub width: usize,
    pub height: usize,
    pub shown: Range<usize>,
    /// Lines shown.
    pub lines: usize,
    pub turn: Turn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MusicChip {
    Ym2203,
    Ym2151,
}

#[derive(Debug)]
pub(crate) struct Oki {
    pub region: &'static str,
    /// 68000 clocks between two of its samples.
    pub period: u32,
    /// The Z80 ports of the chip and of its two banks.
    pub port: u8,
    pub bank_port: u8,
    pub bank_mask: u8,
}

/// A Z80 with its chips.
#[derive(Debug)]
pub(crate) struct Z80Side {
    /// 68000 clocks in a clock of the Z80.
    pub clock: u32,
    /// The first address of its RAM, 8 KB that repeat to the end.
    pub ram: u16,
    pub bank_mask: u8,
    pub music: MusicChip,
    pub okis: &'static [Oki],
}

#[derive(Debug)]
pub(crate) enum SoundSide {
    /// A YMZ280B, run by the 68000; its clock in Hz.
    Ymz(u64),
    Z80(Z80Side),
}

/// How the controls are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controls {
    /// A port for each player, with the EEPROM's output on the second.
    PortEach,
    /// Both players on one port, the coins and switches on the second, DIP switches on a third.
    PortShared,
}

impl Controls {
    /// The input port and the bit of a control by its name; `None` for one the cabinet does not have.
    pub(crate) fn find(self, key: &str) -> Option<(usize, u32)> {
        let shared = self == Controls::PortShared;
        let system = ["Coin1", "Coin2", "Test", "Service", "Start1", "Start2"];
        if let Some(n) = system.iter().position(|name| *name == key) {
            let wired = [(0, 8), (1, 8), (0, 9), (1, 9), (0, 7), (1, 7)];
            return Some(if shared { (1, n as u32) } else { wired[n] });
        }
        let (stick, control) = key.split_at_checked(4)?;
        let player = ["Joy1", "Joy2"].iter().position(|name| *name == stick)?;
        let controls = ["Up", "Down", "Left", "Right", "A", "B", "C", "D"];
        let bit = controls.iter().position(|name| *name == control)? as u32;
        if shared {
            Some((0, player as u32 * 8 + bit))
        } else {
            (bit < 7).then_some((player, bit))
        }
    }

    pub fn has_dips(self) -> bool {
        self == Controls::PortShared
    }
}

#[derive(Debug)]
pub struct Cabinet {
    pub(crate) pages: &'static [(Range<u8>, Area)],
    /// Words of ROM.
    pub(crate) rom: usize,
    /// Where in its page the palette is, in words.
    pub(crate) palette: Range<usize>,
    /// The rest of the palette's page is RAM.
    pub(crate) palette_page_is_ram: bool,
    /// The first input port's word in its page.
    pub(crate) inputs: usize,
    pub controls: Controls,
    /// The EEPROM's port also shuts the coin slots.
    pub(crate) coin_locks: bool,
    pub(crate) eeprom: bool,
    /// 68000 clocks from the vertical blank interrupt to the end of the frame.
    pub(crate) vblank: u64,
    /// The 68000 is reset a second time, this many clocks after power-on.
    pub(crate) second_reset: Option<u64>,
    pub(crate) screen: Screen,
    pub(crate) layers: [Layer; 3],
    pub(crate) sprites: Sprites,
    pub(crate) sound: SoundSide,
}

const fn layer(format: TileFormat, base: u16, granularity: u16) -> Layer {
    Layer {
        memory: TileMemory::Whole,
        format,
        skip: 0,
        base,
        granularity,
        palettes: 64,
    }
}

static DODONPACHI: Cabinet = Cabinet {
    pages: &[
        (0x00..0x10, Area::Rom),
        (0x10..0x11, Area::Ram),
        (0x30..0x31, Area::Ymz),
        (0x40..0x41, Area::Sprites),
        (0x50..0x51, Area::Tiles(0)),
        (0x60..0x61, Area::Tiles(1)),
        (0x70..0x71, Area::Tiles(2)),
        (0x80..0x81, Area::SpriteRegisters),
        (0x90..0x91, Area::TileRegisters(0)),
        (0xA0..0xA1, Area::TileRegisters(1)),
        (0xB0..0xB1, Area::TileRegisters(2)),
        (0xC0..0xC1, Area::Palette),
        (0xD0..0xD1, Area::Inputs),
        (0xE0..0xE1, Area::Eeprom),
    ],
    rom: 0x8_0000,
    palette: 0..0x8000,
    palette_page_is_ram: false,
    inputs: 0,
    controls: Controls::PortEach,
    coin_locks: true,
    eeprom: true,
    vblank: 90 * 16,
    second_reset: None,
    screen: Screen {
        width: 320,
        height: 240,
        shown: 0..320,
        lines: 240,
        turn: Turn::Left,
    },
    layers: [
        layer(TileFormat::Four, 0x4000, 256),
        layer(TileFormat::Four, 0x4000, 256),
        Layer {
            memory: TileMemory::Small,
            ..layer(TileFormat::Eight, 0x4000, 256)
        },
    ],
    sprites: Sprites {
        format: SpriteFormat::Four,
        plain_list: true,
        granularity: 256,
    },
    sound: SoundSide::Ymz(16_934_400),
};

static THUNDER_HEROES: Cabinet = Cabinet {
    pages: DODONPACHI.pages,
    rom: 0x8_0000,
    palette: 0..0x8000,
    palette_page_is_ram: false,
    inputs: 8,
    controls: Controls::PortShared,
    coin_locks: false,
    eeprom: false,
    vblank: 2000 * 16,
    second_reset: None,
    screen: Screen {
        width: 320,
        height: 240,
        shown: 0..320,
        lines: 224,
        turn: Turn::None,
    },
    layers: [const { layer(TileFormat::Eight, 0x4000, 256) }; 3],
    sprites: Sprites {
        format: SpriteFormat::FourSwapped,
        plain_list: false,
        granularity: 256,
    },
    sound: SoundSide::Ymz(16_000_000),
};

static HOTDOG_STORM: Cabinet = Cabinet {
    pages: &[
        (0x00..0x10, Area::Rom),
        (0x30..0x31, Area::Ram),
        (0x40..0x41, Area::Palette),
        (0x88..0x89, Area::Tiles(0)),
        (0x90..0x91, Area::Tiles(1)),
        (0x98..0x99, Area::Tiles(2)),
        (0xA8..0xA9, Area::SpriteRegisters),
        (0xB0..0xB1, Area::TileRegisters(0)),
        (0xB8..0xB9, Area::TileRegisters(1)),
        (0xC0..0xC1, Area::TileRegisters(2)),
        (0xC8..0xC9, Area::Inputs),
        (0xD0..0xD1, Area::Eeprom),
        (0xF0..0xF1, Area::Sprites),
    ],
    rom: 0x8_0000,
    palette: 0x4000..0x4800,
    palette_page_is_ram: false,
    inputs: 0,
    controls: Controls::PortEach,
    coin_locks: false,
    eeprom: true,
    vblank: 2000 * 16,
    second_reset: None,
    screen: Screen {
        width: 384,
        height: 240,
        shown: 0..384,
        lines: 240,
        turn: Turn::Right,
    },
    layers: [const { layer(TileFormat::Four, 0, 16) }; 3],
    sprites: Sprites {
        format: SpriteFormat::FourSwapped,
        plain_list: false,
        granularity: 16,
    },
    sound: SoundSide::Z80(Z80Side {
        clock: 4,
        ram: 0xE000,
        bank_mask: 0x0F,
        music: MusicChip::Ym2203,
        okis: &[Oki {
            region: "oki1",
            period: 132 * 8,
            port: 0x60,
            bank_port: 0x70,
            bank_mask: 3,
        }],
    }),
};

static AIR_GALLET: Cabinet = Cabinet {
    pages: &[
        (0x00..0x08, Area::Rom),
        (0x10..0x11, Area::Ram),
        (0x11..0x12, Area::Word(0)),
        (0x40..0x41, Area::Palette),
        (0x41..0x42, Area::Word(1)),
        (0x50..0x51, Area::Sprites),
        (0x51..0x52, Area::Word(2)),
        (0x60..0x61, Area::Inputs),
        (0x70..0x71, Area::Eeprom),
        (0x80..0x81, Area::Tiles(0)),
        (0x88..0x89, Area::Tiles(1)),
        (0x90..0x91, Area::Tiles(2)),
        (0xA0..0xA1, Area::TileRegisters(0)),
        (0xA8..0xA9, Area::TileRegisters(1)),
        (0xB0..0xB1, Area::TileRegisters(2)),
        (0xB8..0xB9, Area::SpriteRegisters),
    ],
    rom: 0x4_0000,
    palette: 0x4000..0x6000,
    palette_page_is_ram: true,
    inputs: 0,
    controls: Controls::PortEach,
    coin_locks: true,
    eeprom: true,
    vblank: 100 * 16,
    second_reset: Some(1000 * 16),
    screen: Screen {
        width: 321,
        height: 240,
        shown: 1..321,
        lines: 240,
        turn: Turn::Left,
    },
    layers: [
        Layer {
            skip: 0x10_0000,
            ..layer(TileFormat::Four, 0x400, 16)
        },
        layer(TileFormat::Four, 0x800, 16),
        Layer {
            palettes: 16,
            ..layer(TileFormat::Six, 0xC00, 64)
        },
    ],
    sprites: Sprites {
        format: SpriteFormat::FourSwapped,
        plain_list: false,
        granularity: 16,
    },
    sound: SoundSide::Z80(Z80Side {
        clock: 2,
        ram: 0xC000,
        bank_mask: 0x1F,
        music: MusicChip::Ym2151,
        okis: &[
            Oki {
                region: "oki1",
                period: 1000,
                port: 0x60,
                bank_port: 0x70,
                bank_mask: 0x0F,
            },
            Oki {
                region: "oki2",
                period: 1000,
                port: 0x80,
                bank_port: 0xC0,
                bank_mask: 0x0F,
            },
        ],
    }),
};

/// The cabinet of a game, by its MAME set name.
pub(crate) fn cabinet(game: &str) -> Option<&'static Cabinet> {
    Some(match game {
        "ddonpach" | "ddonpachj" | "ddonpacha" => &DODONPACHI,
        "theroes" | "theroesa" => &THUNDER_HEROES,
        "hotdogst" => &HOTDOG_STORM,
        "agallet" | "agalletu" | "agalletj" | "agalletk" | "agallett" | "agalleth" | "agalleta"
        | "agalletau" | "agalletaj" | "agalletak" | "agalletat" | "agalletah" => &AIR_GALLET,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controls_are_where_each_cabinet_has_them() {
        let each = Controls::PortEach;
        assert_eq!(each.find("Joy2C"), Some((1, 6)));
        assert_eq!(each.find("Coin2"), Some((1, 8)));
        assert_eq!(each.find("Service"), Some((1, 9)));
        assert_eq!(each.find("Joy1D"), None);
        let shared = Controls::PortShared;
        assert_eq!(shared.find("Joy2D"), Some((0, 15)));
        assert_eq!(shared.find("Start2"), Some((1, 5)));
        for odd in ["", "Joy", "Joy1", "Joy3A", "Joy1E", "Joyé", "Coin3"] {
            assert_eq!(each.find(odd).or(shared.find(odd)), None, "{odd}");
        }
    }
}
