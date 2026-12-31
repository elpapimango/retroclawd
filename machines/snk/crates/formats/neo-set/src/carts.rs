//! Program and sample ROM descrambling of the cartridge boards that carry a chip: which game is on which board, and the
//! descrambling of the SMA, PVC, NEO-PCM2 and block-swapping boards (facts N53, N61).
//!
//! The one documented exception, after NEO-CMC (see `CREDITS.md`): the bit orders, tables and block moves here follow MAME's
//! `prot_sma.cpp`, `prot_pvc.cpp`, `prot_pcm2.cpp`, `prot_kof2k2.cpp`
//! and `prot_kof98.cpp` (BSD-3-Clause; copyright S. Smith, David Haywood, Fabio Priuli, Razoola,
//! Mr.K), which the owner approved to read for these chips. The data is handled as the set files store it: a 16-bit word is
//! `u16::from_le_bytes` of its file pair, as the program files are byte-swapped (fact N10).

use crate::cmc::{Chip, Cmc};

/// The chip a set's board has that the machine has to model after the ROMs are descrambled.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Board {
    /// Nothing beyond the plain bank register.
    #[default]
    Plain,
    /// The PRO-CT0 (or SNK-9201) shift register at `$200000-$2FFFFF` (Fatal Fury 2, Super Sidekicks; fact N45).
    ProCt0,
    /// The King of Fighters '98's ROM overlay: a write to `$20AAAA` changes what `$100-$103` read (fact N61).
    Kof98,
    /// Metal Slug X's serial check at `$2FFFE0-$2FFFEF` (fact N61).
    MslugX,
    /// An SMA chip: a scrambled bank register, a constant at `$2FE446` and a random number (fact N53).
    Sma(&'static Sma),
    /// A PVC chip: 8 KiB of cartridge RAM at `$2FE000` with colour packing and the bank register inside it (fact N53).
    Pvc,
    /// 8 KiB of RAM at `$200000` (Jockey Grand Prix; fact N61).
    Ram,
    /// The same RAM, and the coin and operator inputs at `$280000` and `$2C0000` (V-Liner; fact N61).
    VLiner,
}

/// How a cartridge with more than 128 KiB of fix tiles picks one of the four 128 KiB banks (fact N54).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FixBanks {
    /// 128 KiB, nothing to pick.
    #[default]
    None,
    /// A bank for each row of tiles, listed in video RAM from `$7500` and `$7580`.
    Rows,
    /// A bank for each tile, two bits each, six tiles to a word of video RAM from `$7500`.
    Tiles,
}

/// How the 68000 program is scrambled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Program {
    Plain,
    Kof98,
    Sma(&'static Sma),
    Pvc(&'static Pvc),
    /// 512 KiB blocks out of order: where the scrambled part starts, and which stored block goes to each place.
    Blocks(usize, &'static [u8]),
}

/// How the NEO-PCM2 chip scrambles the samples.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pcm2 {
    None,
    /// First generation: the halves of each group of this many bytes are swapped.
    Halves(usize),
    /// Later generation: the number of the board's constants.
    Swap(usize),
}

/// Where the sprite chips sit in the sprite space (fact N46).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sprites {
    /// The pairs one after the other.
    Row,
    /// The board has room for 2 MiB a pair in the first 4 MiB; what a 2 MiB chip holds beyond that comes 4 MiB further up.
    Halves,
    /// Each pair starts at the next multiple of 8 MiB.
    Slots,
}

/// One game's board.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cart {
    pub board: Board,
    pub program: Program,
    pub cmc: Option<Cmc>,
    /// The size of the fix layer a NEO-CMC board takes out of its sprite data.
    pub fix_len: usize,
    pub fix_banks: FixBanks,
    pub pcm2: Pcm2,
    pub sprites: Sprites,
    /// The game is played with a trackball (The Irritating Maze).
    pub trackball: bool,
}

const PLAIN: Cart = Cart {
    board: Board::Plain,
    program: Program::Plain,
    cmc: None,
    fix_len: 0x2_0000,
    fix_banks: FixBanks::None,
    pcm2: Pcm2::None,
    sprites: Sprites::Row,
    trackball: false,
};

const HALVES: Cart = Cart {
    sprites: Sprites::Halves,
    ..PLAIN
};

const fn cmc42(key: u8) -> Cart {
    Cart {
        cmc: Some(Cmc {
            chip: Chip::Cmc42,
            key,
        }),
        ..PLAIN
    }
}

const fn cmc50(key: u8) -> Cart {
    Cart {
        cmc: Some(Cmc {
            chip: Chip::Cmc50,
            key,
        }),
        ..PLAIN
    }
}

const fn sma(sma: &'static Sma, cart: Cart) -> Cart {
    Cart {
        board: Board::Sma(sma),
        program: Program::Sma(sma),
        ..cart
    }
}

const fn pvc(pvc: &'static Pvc, cart: Cart) -> Cart {
    Cart {
        board: Board::Pvc,
        program: Program::Pvc(pvc),
        ..cart
    }
}

/// With 512 KiB of fix tiles in four banks.
const fn fix512(fix_banks: FixBanks, cart: Cart) -> Cart {
    Cart {
        fix_len: 0x8_0000,
        fix_banks,
        ..cart
    }
}

/// The board of a game, by its number (NGH): the digits its file names start with, or the number in its program's header.
pub fn for_ngh(ngh: u32) -> Option<Cart> {
    Some(match ngh {
        // Jockey Grand Prix
        8 => Cart {
            board: Board::Ram,
            ..cmc50(0xac)
        },
        // King of the Monsters 2, Sengoku 2, Art of Fighting, Viewpoint, World Heroes
        39 | 40 | 44 | 51 | 53 => HALVES,
        // Fatal Fury 2, Super Sidekicks
        47 | 52 => Cart {
            board: Board::ProCt0,
            ..HALVES
        },
        // The King of Fighters '95, World Heroes Perfect, Kizuna Encounter
        84 | 90 | 216 => Cart {
            sprites: Sprites::Slots,
            ..PLAIN
        },
        // The Irritating Maze
        236 => Cart {
            trackball: true,
            ..PLAIN
        },
        // Zupapa!
        70 => cmc42(0xbd),
        // The King of Fighters '98
        242 => Cart {
            board: Board::Kof98,
            program: Program::Kof98,
            ..PLAIN
        },
        // Metal Slug X
        250 => Cart {
            board: Board::MslugX,
            ..PLAIN
        },
        // The King of Fighters '99
        251 => sma(&KOF99, cmc42(0x00)),
        // Ganryu
        252 => cmc42(0x07),
        // Garou: Mark of the Wolves
        253 => sma(&GAROU, fix512(FixBanks::Rows, cmc42(0x06))),
        // Strikers 1945 Plus
        254 => cmc42(0x05),
        // Prehistoric Isle 2
        255 => cmc42(0x9f),
        // Metal Slug 3
        256 => sma(&MSLUG3, fix512(FixBanks::Rows, cmc42(0xad))),
        // The King of Fighters 2000
        257 => sma(&KOF2000, fix512(FixBanks::Tiles, cmc50(0x00))),
        // Bang Bead
        259 => cmc42(0xf8),
        // Nightmare in the Dark
        260 => cmc42(0xff),
        // Sengoku 3
        261 => cmc42(0xfe),
        // The King of Fighters 2001
        262 => cmc50(0x1e),
        // Metal Slug 4
        263 => Cart {
            pcm2: Pcm2::Halves(8),
            ..fix512(FixBanks::Rows, cmc50(0x31))
        },
        // Rage of the Dragons
        264 => Cart {
            pcm2: Pcm2::Halves(16),
            ..cmc50(0x3f)
        },
        // The King of Fighters 2002
        265 => Cart {
            program: Program::Blocks(0x10_0000, &KOF2002_BLOCKS),
            pcm2: Pcm2::Swap(0),
            ..cmc50(0xec)
        },
        // Matrimelee
        266 => Cart {
            program: Program::Blocks(0x10_0000, &KOF2002_BLOCKS),
            pcm2: Pcm2::Swap(1),
            ..fix512(FixBanks::Tiles, cmc50(0x6a))
        },
        // Pochi and Nyaa
        267 => Cart {
            pcm2: Pcm2::Halves(4),
            ..cmc50(0x2e)
        },
        // Metal Slug 5
        268 => Cart {
            pcm2: Pcm2::Swap(2),
            ..pvc(&MSLUG5, cmc50(0x19))
        },
        // SNK vs. Capcom: SVC Chaos
        269 => Cart {
            pcm2: Pcm2::Swap(3),
            ..pvc(&SVC, fix512(FixBanks::Tiles, cmc50(0x57)))
        },
        // Samurai Shodown V
        270 => Cart {
            program: Program::Blocks(0, &SAMSHO5_BLOCKS),
            pcm2: Pcm2::Swap(4),
            ..cmc50(0x0f)
        },
        // The King of Fighters 2003
        271 => Cart {
            pcm2: Pcm2::Swap(5),
            ..pvc(&KOF2003, fix512(FixBanks::Tiles, cmc50(0x9d)))
        },
        // Samurai Shodown V Special
        272 => Cart {
            program: Program::Blocks(0, &SAMSH5SP_BLOCKS),
            pcm2: Pcm2::Swap(6),
            ..cmc50(0x0d)
        },
        // V-Liner
        0x3E7 => Cart {
            board: Board::VLiner,
            ..PLAIN
        },
        _ => return None,
    })
}

const KOF2002_BLOCKS: [u8; 8] = [2, 5, 6, 3, 0, 7, 4, 1];
const SAMSHO5_BLOCKS: [u8; 16] = [0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7];
const SAMSH5SP_BLOCKS: [u8; 16] = [0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3];

/// Output bit `n - 1` takes input bit `order[0]`, ..., output bit 0 takes input bit `order[n - 1]`, with `n = order.len()`.
fn bitswap(v: u32, order: &[u32]) -> u32 {
    order
        .iter()
        .fold(0, |acc, &src| (acc << 1) | ((v >> src) & 1))
}

fn word(rom: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([rom[2 * i], rom[2 * i + 1]])
}

fn set_word(rom: &mut [u8], i: usize, v: u16) {
    rom[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
}

/// One SMA board: how its program is scrambled and how the chip's registers are laid out (fact N53).
#[derive(PartialEq, Eq, Debug)]
pub struct Sma {
    /// The data lines of the 8 MiB of banks.
    data: [u32; 16],
    /// Where the scrambled fixed part starts in the image, and the address lines of its words.
    fixed_at: usize,
    fixed: [u32; 19],
    /// The address lines of the words of each block of the banked part, and how much of it is scrambled so.
    banked: &'static [u32],
    banked_len: usize,
    /// The address of the bank register, its lines, and where each bank starts.
    pub bank_register: u32,
    bank_select: [u32; 6],
    banks: &'static [u32],
    /// The two addresses that read a random number.
    pub random: [u32; 2],
}

const KOF99: Sma = Sma {
    data: [13, 7, 3, 0, 9, 4, 5, 6, 1, 12, 8, 14, 10, 11, 2, 15],
    fixed_at: 0x70_0000,
    fixed: [
        18, 11, 6, 14, 17, 16, 5, 8, 10, 12, 0, 4, 3, 2, 7, 9, 15, 13, 1,
    ],
    banked: &[6, 2, 4, 9, 8, 3, 1, 7, 0, 5],
    banked_len: 0x60_0000,
    bank_register: 0x2F_FFF0,
    bank_select: [5, 12, 10, 8, 6, 14],
    banks: &[
        0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, 0x3c_c000, 0x4c_c000, 0x3f_2000, 0x4f_2000,
        0x40_7800, 0x50_7800, 0x40_d000, 0x50_d000, 0x41_7800, 0x51_7800, 0x42_0800, 0x52_0800,
        0x42_4800, 0x52_4800, 0x42_9000, 0x52_9000, 0x42_e800, 0x52_e800, 0x43_1800, 0x53_1800,
        0x54_d000, 0x55_1000, 0x56_7000, 0x59_2800, 0x58_8800, 0x58_1800, 0x59_9800, 0x59_4800,
        0x59_8000,
    ],
    random: [0x2F_FFF8, 0x2F_FFFA],
};

const GAROU: Sma = Sma {
    data: [13, 12, 14, 10, 8, 2, 3, 1, 5, 9, 11, 4, 15, 0, 6, 7],
    fixed_at: 0x71_0000,
    fixed: [
        18, 4, 5, 16, 14, 7, 9, 6, 13, 17, 15, 3, 1, 2, 12, 11, 8, 10, 0,
    ],
    banked: &[9, 4, 8, 3, 13, 6, 2, 7, 0, 12, 1, 11, 10, 5],
    banked_len: 0x80_0000,
    bank_register: 0x2F_FFC0,
    bank_select: [12, 14, 6, 7, 9, 5],
    banks: &[
        0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, 0x28_0000, 0x38_0000, 0x2d_0000, 0x3d_0000,
        0x2f_0000, 0x3f_0000, 0x40_0000, 0x50_0000, 0x42_0000, 0x52_0000, 0x44_0000, 0x54_0000,
        0x49_8000, 0x59_8000, 0x4a_0000, 0x5a_0000, 0x4a_8000, 0x5a_8000, 0x4b_0000, 0x5b_0000,
        0x4b_8000, 0x5b_8000, 0x4c_0000, 0x5c_0000, 0x4c_8000, 0x5c_8000, 0x4d_0000, 0x5d_0000,
        0x45_8000, 0x55_8000, 0x46_0000, 0x56_0000, 0x46_8000, 0x56_8000, 0x47_0000, 0x57_0000,
        0x47_8000, 0x57_8000, 0x48_0000, 0x58_0000, 0x48_8000, 0x58_8000, 0x49_0000, 0x59_0000,
        0x5d_0000, 0x5d_8000, 0x5e_0000, 0x5e_8000, 0x5f_0000, 0x5f_8000, 0x60_0000,
    ],
    random: [0x2F_FFCC, 0x2F_FFF0],
};

const MSLUG3: Sma = Sma {
    data: [4, 11, 14, 3, 1, 13, 0, 7, 2, 8, 12, 15, 10, 9, 5, 6],
    fixed_at: 0x5d_0000,
    fixed: [
        18, 15, 2, 1, 13, 3, 0, 9, 6, 16, 4, 11, 5, 7, 12, 17, 14, 10, 8,
    ],
    banked: &[2, 11, 0, 14, 6, 4, 13, 8, 9, 3, 10, 7, 5, 12, 1],
    banked_len: 0x80_0000,
    bank_register: 0x2F_FFE4,
    bank_select: [9, 3, 6, 15, 12, 14],
    banks: &[
        0x00_0000, 0x02_0000, 0x04_0000, 0x06_0000, 0x07_0000, 0x09_0000, 0x0b_0000, 0x0d_0000,
        0x0e_0000, 0x0f_0000, 0x12_0000, 0x13_0000, 0x14_0000, 0x15_0000, 0x18_0000, 0x19_0000,
        0x1a_0000, 0x1b_0000, 0x1e_0000, 0x1f_0000, 0x20_0000, 0x21_0000, 0x24_0000, 0x25_0000,
        0x26_0000, 0x27_0000, 0x2a_0000, 0x2b_0000, 0x2c_0000, 0x2d_0000, 0x30_0000, 0x31_0000,
        0x32_0000, 0x33_0000, 0x36_0000, 0x37_0000, 0x38_0000, 0x39_0000, 0x3c_0000, 0x3d_0000,
        0x40_0000, 0x41_0000, 0x44_0000, 0x45_0000, 0x46_0000, 0x47_0000, 0x4a_0000, 0x4b_0000,
        0x4c_0000,
    ],
    random: [0x2F_FFF8, 0x2F_FFFA],
};

const KOF2000: Sma = Sma {
    data: [12, 8, 11, 3, 15, 14, 7, 0, 10, 13, 6, 5, 9, 2, 1, 4],
    fixed_at: 0x73_a000,
    fixed: [
        18, 8, 4, 15, 13, 3, 14, 16, 2, 6, 17, 7, 12, 10, 0, 5, 11, 1, 9,
    ],
    banked: &[4, 1, 3, 8, 6, 2, 7, 0, 9, 5],
    banked_len: 0x63_a000,
    bank_register: 0x2F_FFEC,
    bank_select: [5, 10, 3, 7, 14, 15],
    banks: &[
        0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, 0x3f_7800, 0x4f_7800, 0x3f_f800, 0x4f_f800,
        0x40_7800, 0x50_7800, 0x40_f800, 0x50_f800, 0x41_6800, 0x51_6800, 0x41_d800, 0x51_d800,
        0x42_4000, 0x52_4000, 0x52_3800, 0x62_3800, 0x52_6000, 0x62_6000, 0x52_8000, 0x62_8000,
        0x52_a000, 0x62_a000, 0x52_b800, 0x62_b800, 0x52_d000, 0x62_d000, 0x52_e800, 0x62_e800,
        0x61_8000, 0x61_9000, 0x61_a000, 0x61_a800,
    ],
    random: [0x2F_FFD8, 0x2F_FFDA],
};

impl Sma {
    /// Unscrambles the image: 1 MiB of fixed program (its last 256 KiB the chip's own file) and 8 MiB of banks. Returns `false`
    /// and leaves the data when the image is not 9 MiB.
    pub fn decrypt(&self, rom: &mut [u8]) -> bool {
        if rom.len() != 0x90_0000 {
            return false;
        }
        for i in 0..0x80_0000 / 2 {
            let w = bitswap(word(&rom[0x10_0000..], i).into(), &self.data) as u16;
            set_word(&mut rom[0x10_0000..], i, w);
        }
        // the fixed part lies behind the scrambled part of the banks, or its words are taken before the banks are put in order
        for i in 0..0x0c_0000 / 2 {
            let w = word(
                rom,
                self.fixed_at / 2 + bitswap(i as u32, &self.fixed) as usize,
            );
            set_word(rom, i, w);
        }
        let words = 1usize << self.banked.len();
        let order: Vec<usize> = (0..words)
            .map(|j| bitswap(j as u32, self.banked) as usize)
            .collect();
        let banked = &mut rom[0x10_0000..0x10_0000 + self.banked_len];
        for block in banked.chunks_exact_mut(2 * words) {
            let copy = block.to_vec();
            for (j, &from) in order.iter().enumerate() {
                block[2 * j..2 * j + 2].copy_from_slice(&copy[2 * from..2 * from + 2]);
            }
        }
        true
    }

    /// Where the window at `$200000` starts in the image after the game writes `sel` to the bank register.
    pub fn bank_base(&self, sel: u16) -> usize {
        let n = bitswap(sel.into(), &self.bank_select) as usize;
        0x10_0000 + self.banks.get(n).copied().unwrap_or(0) as usize
    }
}

/// The next value of an SMA chip's random number, a 16-bit shift register.
pub fn sma_random(v: u16) -> u16 {
    let bit = [2, 3, 5, 6, 7, 11, 12, 15]
        .iter()
        .fold(0, |x, &n| x ^ (v >> n));
    v << 1 | (bit & 1)
}

/// How a PVC board's program is scrambled (fact N53).
#[derive(PartialEq, Eq, Debug)]
pub struct Pvc {
    /// The masks of the first MiB and of the rest, repeated every 32 bytes.
    xor_fixed: [u8; 0x20],
    xor_banks: [u8; 0x20],
    /// The data lines of the two middle bytes of every four.
    data: [u32; 16],
    /// The order of the 64 KiB blocks of the first MiB.
    blocks: [u32; 4],
    /// The order of the 4 KiB pages and the lines inverted among the 256-byte ones of the rest.
    pages: [u32; 8],
    invert: usize,
}

const MSLUG5: Pvc = Pvc {
    xor_fixed: [
        0xc2, 0x4b, 0x74, 0xfd, 0x0b, 0x34, 0xeb, 0xd7, 0x10, 0x6d, 0xf9, 0xce, 0x5d, 0xd5, 0x61,
        0x29, 0xf5, 0xbe, 0x0d, 0x82, 0x72, 0x45, 0x0f, 0x24, 0xb3, 0x34, 0x1b, 0x99, 0xea, 0x09,
        0xf3, 0x03,
    ],
    xor_banks: [
        0x36, 0x09, 0xb0, 0x64, 0x95, 0x0f, 0x90, 0x42, 0x6e, 0x0f, 0x30, 0xf6, 0xe5, 0x08, 0x30,
        0x64, 0x08, 0x04, 0x00, 0x2f, 0x72, 0x09, 0xa0, 0x13, 0xc9, 0x0b, 0xa0, 0x3e, 0xc2, 0x00,
        0x40, 0x2b,
    ],
    data: [15, 14, 13, 12, 10, 11, 8, 9, 6, 7, 4, 5, 3, 2, 1, 0],
    blocks: [1, 0, 3, 2],
    pages: [5, 4, 7, 6, 1, 0, 3, 2],
    invert: 0x700,
};

const SVC: Pvc = Pvc {
    xor_fixed: [
        0x3b, 0x6a, 0xf7, 0xb7, 0xe8, 0xa9, 0x20, 0x99, 0x9f, 0x39, 0x34, 0x0c, 0xc3, 0x9a, 0xa5,
        0xc8, 0xb8, 0x18, 0xce, 0x56, 0x94, 0x44, 0xe3, 0x7a, 0xf7, 0xdd, 0x42, 0xf0, 0x18, 0x60,
        0x92, 0x9f,
    ],
    xor_banks: [
        0x69, 0x0b, 0x60, 0xd6, 0x4f, 0x01, 0x40, 0x1a, 0x9f, 0x0b, 0xf0, 0x75, 0x58, 0x0e, 0x60,
        0xb4, 0x14, 0x04, 0x20, 0xe4, 0xb9, 0x0d, 0x10, 0x89, 0xeb, 0x07, 0x30, 0x90, 0x50, 0x0e,
        0x20, 0x26,
    ],
    data: [15, 14, 13, 12, 10, 11, 8, 9, 6, 7, 4, 5, 3, 2, 1, 0],
    blocks: [2, 3, 0, 1],
    pages: [4, 5, 6, 7, 1, 0, 3, 2],
    invert: 0xa00,
};

const KOF2003: Pvc = Pvc {
    xor_fixed: [
        0x3b, 0x6a, 0xf7, 0xb7, 0xe8, 0xa9, 0x20, 0x99, 0x9f, 0x39, 0x34, 0x0c, 0xc3, 0x9a, 0xa5,
        0xc8, 0xb8, 0x18, 0xce, 0x56, 0x94, 0x44, 0xe3, 0x7a, 0xf7, 0xdd, 0x42, 0xf0, 0x18, 0x60,
        0x92, 0x9f,
    ],
    xor_banks: [
        0x2f, 0x02, 0x60, 0xbb, 0x77, 0x01, 0x30, 0x08, 0xd8, 0x01, 0xa0, 0xdf, 0x37, 0x0a, 0xf0,
        0x65, 0x28, 0x03, 0xd0, 0x23, 0xd3, 0x03, 0x70, 0x42, 0xbb, 0x06, 0xf0, 0x28, 0xba, 0x0f,
        0xf0, 0x7a,
    ],
    data: [15, 14, 13, 12, 5, 4, 7, 6, 9, 8, 11, 10, 3, 2, 1, 0],
    blocks: [0, 1, 2, 3],
    pages: [4, 5, 6, 7, 1, 0, 3, 2],
    invert: 0x800,
};

impl Pvc {
    /// Unscrambles the program: 8 MiB, or 9 MiB with a third file (The King of Fighters 2003). Returns `false` and leaves the data
    /// when it has another size.
    pub fn decrypt(&self, rom: &mut [u8]) -> bool {
        let len = rom.len();
        if len != 0x80_0000 && len != 0x90_0000 {
            return false;
        }
        for i in 0x80_0000..len {
            rom[i] ^= rom[0x10_0002 | (i & 0xf_ffff)];
        }
        for (i, b) in rom[..0x80_0000].iter_mut().enumerate() {
            *b ^= if i < 0x10_0000 {
                self.xor_fixed
            } else {
                self.xor_banks
            }[i % 0x20];
        }
        for i in (0x10_0000..0x80_0000).step_by(4) {
            let v = u32::from(rom[i + 1]) | u32::from(rom[i + 2]) << 8;
            let v = bitswap(v, &self.data);
            rom[i + 1] = v as u8;
            rom[i + 2] = (v >> 8) as u8;
        }
        let buf = rom.to_vec();
        for (i, block) in rom[..0x10_0000]
            .as_chunks_mut::<0x1_0000>()
            .0
            .iter_mut()
            .enumerate()
        {
            let from = bitswap(i as u32, &self.blocks) as usize * 0x1_0000;
            block.copy_from_slice(&buf[from..from + 0x1_0000]);
        }
        // the last MiB comes first behind the fixed one
        let last = len - 0x10_0000;
        for i in (0x10_0000..len).step_by(0x100) {
            let from = (i & 0xf0_0000)
                | (i & 0xf00) ^ self.invert
                | (bitswap((i >> 12 & 0xff) as u32, &self.pages) as usize) << 12;
            let to = if i >= last {
                i - last + 0x10_0000
            } else {
                i + 0x10_0000
            };
            rom[to..to + 0x100].copy_from_slice(&buf[from..from + 0x100]);
        }
        true
    }
}

/// Puts the 512 KiB blocks of a program in order, from `start` on. Returns `false` and leaves the data when it is too short.
pub fn order_blocks(rom: &mut [u8], start: usize, blocks: &[u8]) -> bool {
    const BLOCK: usize = 0x8_0000;
    let Some(part) = rom.get_mut(start..start + blocks.len() * BLOCK) else {
        return false;
    };
    let copy = part.to_vec();
    for (to, &from) in part.as_chunks_mut::<BLOCK>().0.iter_mut().zip(blocks) {
        let from = usize::from(from) * BLOCK;
        to.copy_from_slice(&copy[from..from + BLOCK]);
    }
    true
}

/// The King of Fighters '98: the words of the first file's two MiB are dealt out between each other; the second file follows as the
/// banks. The image becomes 1 MiB shorter. Returns `false` and leaves the data when it is not 6 MiB.
pub fn kof98_decrypt_68k(rom: &mut Vec<u8>) -> bool {
    // where the words of a 16-byte group are taken from: the group, 256 bytes further, is written from here and the first from
    // 256 bytes further on
    const FROM: [usize; 8] = [
        0x000000, 0x100000, 0x000004, 0x100004, 0x10000a, 0x00000a, 0x10000e, 0x00000e,
    ];
    if rom.len() != 0x60_0000 {
        return false;
    }
    let src = rom[..0x20_0000].to_vec();
    let mut take = |to: usize, from: usize| rom[to..to + 2].copy_from_slice(&src[from..from + 2]);
    for i in (0x800..0x10_0000).step_by(0x200) {
        for group in (i..i + 0x100).step_by(0x10) {
            for (k, from) in FROM.iter().enumerate() {
                take(group + 2 * k, group + from + 0x100);
                take(group + 2 * k + 0x100, group + from);
            }
            // in the upper half the words at 0, 4, 10 and 14 stay in the first MiB
            if i >= 0x8_0000 {
                let swap = if i >= 0xc_0000 { 0x100 } else { 0 };
                for at in [0x0, 0x4, 0xa, 0xe] {
                    take(group + at, group + at + swap);
                    take(group + at + 0x100, group + at + (0x100 - swap));
                }
            }
        }
        take(i, i);
        take(i + 2, i + 0x10_0000);
        take(i + 0x100, i + 0x100);
        take(i + 0x102, i + 0x10_0100);
    }
    rom.drain(0x10_0000..0x20_0000);
    true
}

/// The bank base the PVC chip hands out from its RAM words `$FF8` and `$FF9`, which it also rewrites.
pub fn pvc_bank_base(ram: &mut [u16]) -> usize {
    let bank = usize::from(ram[0xff8] >> 8) | usize::from(ram[0xff9]) << 8;
    ram[0xff8] = (ram[0xff8] & 0xfe00) | 0x00a0;
    ram[0xff9] &= 0x7fff;
    bank + 0x10_0000
}

/// What the PVC chip does when the game writes its RAM word `offset`: a palette word is unpacked into words `$FF1`/`$FF2`
/// (write `$FF0`), or packed back from `$FF4`/`$FF5` into `$FF6`.
pub fn pvc_after_write(ram: &mut [u16], offset: usize) {
    match offset {
        0xff0 => {
            let pen = ram[0xff0];
            let b = ((pen & 0x000f) << 1) | ((pen & 0x1000) >> 12);
            let g = ((pen & 0x00f0) >> 3) | ((pen & 0x2000) >> 13);
            let r = ((pen & 0x0f00) >> 7) | ((pen & 0x4000) >> 14);
            let s = (pen & 0x8000) >> 15;
            ram[0xff1] = (g << 8) | b;
            ram[0xff2] = (s << 8) | r;
        }
        0xff4 | 0xff5 => {
            let (gb, sr) = (ram[0xff4], ram[0xff5]);
            ram[0xff6] = ((gb & 0x001e) >> 1)
                | ((gb & 0x1e00) >> 5)
                | ((sr & 0x001e) << 7)
                | ((gb & 0x0001) << 12)
                | ((gb & 0x0100) << 5)
                | ((sr & 0x0001) << 14)
                | ((sr & 0x0100) << 7);
        }
        _ => {}
    }
}

/// NEO-PCM2, first generation: the words of each `value` bytes swap in halves of halves (`value` is 4, 8 or 16 on the boards).
pub fn pcm2_decrypt(rom: &mut [u8], value: usize) {
    if value < 4 || !value.is_power_of_two() {
        return;
    }
    for block in rom.chunks_exact_mut(value) {
        let copy = block.to_vec();
        let words = value / 2;
        for j in 0..words {
            let from = j ^ (value / 4);
            block[2 * j..2 * j + 2].copy_from_slice(&copy[2 * from..2 * from + 2]);
        }
    }
}

/// NEO-PCM2, later generation: the 16 MiB sample ROM is moved, address-scrambled and xored; `kind` picks the board's constants
/// (Metal Slug 5 is 2). Returns `false` and leaves the data when the ROM is not 16 MiB or `kind` is unknown.
pub fn pcm2_swap(rom: &mut [u8], kind: usize) -> bool {
    const ADDRS: [(u32, u32); 7] = [
        (0x000000, 0xa5000),
        (0xffce20, 0x01000),
        (0xfe2cf6, 0x4e001),
        (0xffac28, 0xc2000),
        (0xfeb2c0, 0x0a000),
        (0xff14ea, 0xa7001),
        (0xffb440, 0x02000),
    ];
    const XORS: [[u8; 8]; 7] = [
        [0xf9, 0xe0, 0x5d, 0xf3, 0xea, 0x92, 0xbe, 0xef],
        [0xc4, 0x83, 0xa8, 0x5f, 0x21, 0x27, 0x64, 0xaf],
        [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
        [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
        [0xcb, 0x29, 0x7d, 0x43, 0xd2, 0x3a, 0xc2, 0xb4],
        [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
        [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
    ];
    if rom.len() != 0x100_0000 || kind >= ADDRS.len() {
        return false;
    }
    let buf = rom.to_vec();
    let (add, xor_addr) = ADDRS[kind];
    for i in 0..0x100_0000u32 {
        let j = bitswap(
            i,
            &[
                23, 22, 21, 20, 19, 18, 17, 0, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1,
                16,
            ],
        ) ^ xor_addr;
        let d = (i.wrapping_add(add) & 0xff_ffff) as usize;
        rom[j as usize] = buf[d] ^ XORS[kind][(j & 7) as usize];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitswap_puts_the_first_listed_bit_on_top() {
        // bit 0 moved to the top of a 4-bit word
        assert_eq!(bitswap(0b0001, &[0, 3, 2, 1]), 0b1000);
        assert_eq!(bitswap(0b1000, &[0, 3, 2, 1]), 0b0100);
    }

    #[test]
    fn the_wrong_size_is_left_alone() {
        let mut a = vec![5u8; 100];
        assert!(!MSLUG3.decrypt(&mut a));
        assert!(!MSLUG5.decrypt(&mut a));
        assert!(!order_blocks(&mut a, 0, &KOF2002_BLOCKS));
        assert!(!kof98_decrypt_68k(&mut a));
        assert!(!pcm2_swap(&mut a, 2));
        assert_eq!(a, vec![5u8; 100]);
    }

    #[test]
    fn pcm2_decrypt_swaps_the_halves_of_each_block_and_undoes_itself() {
        let mut a: Vec<u8> = (0..16).collect();
        pcm2_decrypt(&mut a, 8);
        // words 0,1,2,3 of a block of 8 bytes become 2,3,0,1
        assert_eq!(&a[..8], &[4, 5, 6, 7, 0, 1, 2, 3]);
        pcm2_decrypt(&mut a, 8);
        assert_eq!(a, (0..16).collect::<Vec<u8>>());
    }

    /// Every 256-byte page of a program carries its number: a descrambling that loses or repeats data shows.
    #[test]
    fn a_pvc_program_loses_no_page() {
        for (pvc, len) in [
            (&MSLUG5, 0x80_0000),
            (&SVC, 0x80_0000),
            (&KOF2003, 0x90_0000),
        ] {
            let mut order: Vec<u32> = (0..8).map(|n| bitswap(1 << n, &pvc.pages)).collect();
            order.sort_unstable();
            assert_eq!(order, (0..8).map(|n| 1 << n).collect::<Vec<u32>>());
            let mut rom = vec![0u8; len];
            // the masks undone first, so that byte 0 of each page is what the page number says
            for (page, bytes) in rom.as_chunks_mut::<0x100>().0.iter_mut().enumerate() {
                bytes[0] = page as u8;
                bytes[3] = (page >> 8) as u8;
            }
            for (i, byte) in rom[..0x80_0000].iter_mut().enumerate() {
                *byte ^= if i < 0x10_0000 {
                    pvc.xor_fixed
                } else {
                    pvc.xor_banks
                }[i % 0x20];
            }
            for i in 0x80_0000..len {
                let key = rom[0x10_0002 | (i & 0xf_ffff)];
                rom[i] ^= key;
            }
            assert!(pvc.decrypt(&mut rom));
            let mut seen = vec![false; len / 0x100];
            for page in rom.as_chunks::<0x100>().0 {
                let n = usize::from(page[0]) | usize::from(page[3]) << 8;
                assert!(!std::mem::replace(&mut seen[n], true), "page {n:X} twice");
            }
        }
    }

    #[test]
    fn an_sma_program_keeps_the_chips_own_file_and_every_word_of_a_block() {
        for sma in [&KOF99, &GAROU, &MSLUG3, &KOF2000] {
            let mut rom = vec![0u8; 0x90_0000];
            rom[0x0c_0000..0x10_0000].fill(0xA5);
            // one bit in the first word of the banks: it moves, and stays one bit
            rom[0x10_0000] = 1;
            assert!(sma.decrypt(&mut rom));
            assert!(rom[0x0c_0000..0x10_0000].iter().all(|b| *b == 0xA5));
            let block = &rom[0x10_0000..0x10_0000 + (2 << sma.banked.len())];
            assert_eq!(block.iter().map(|b| b.count_ones()).sum::<u32>(), 1);
        }
    }

    #[test]
    fn sma_banks_come_from_the_scrambled_register() {
        // all the listed bits clear selects bank 0
        assert_eq!(MSLUG3.bank_base(0), 0x10_0000);
        // bit 14 is the least significant bank bit of Metal Slug 3: bank 1 starts 0x20000 further
        assert_eq!(MSLUG3.bank_base(1 << 14), 0x10_0000 + 0x2_0000);
        assert_eq!(KOF99.bank_base(1 << 14), 0x20_0000);
        // no bank of any board reaches past the 9 MiB image
        for sma in [&KOF99, &GAROU, &MSLUG3, &KOF2000] {
            for sel in 0..=0xFFFF {
                assert!(sma.bank_base(sel) < 0x90_0000);
            }
        }
    }

    #[test]
    fn the_random_number_of_the_sma_does_not_stick() {
        let mut v = 0x2345;
        for _ in 0..1000 {
            v = sma_random(v);
            assert_ne!(v, 0);
        }
        assert_eq!(sma_random(0x0004), 0x0009);
    }

    #[test]
    fn the_block_orders_are_permutations() {
        for blocks in [&KOF2002_BLOCKS[..], &SAMSHO5_BLOCKS, &SAMSH5SP_BLOCKS] {
            let mut sorted = blocks.to_vec();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..blocks.len() as u8).collect::<Vec<u8>>());
        }
        let mut rom: Vec<u8> = (0..9u8).flat_map(|n| vec![n; 0x8_0000]).collect();
        assert!(order_blocks(&mut rom, 0x8_0000, &KOF2002_BLOCKS));
        assert_eq!(rom[0], 0);
        assert_eq!(rom[0x8_0000], 3, "stored block 2 behind the one left alone");
    }

    #[test]
    fn kof98s_words_come_from_both_halves_and_the_banks_follow() {
        let mut rom = vec![0u8; 0x60_0000];
        rom[0x800] = 1;
        rom[0x10_0800] = 2;
        rom[0x20_0000] = 3;
        assert!(kof98_decrypt_68k(&mut rom));
        assert_eq!(rom.len(), 0x50_0000);
        assert_eq!((rom[0x800], rom[0x802], rom[0x10_0000]), (1, 2, 3));
    }

    #[test]
    fn every_game_number_names_one_board() {
        let boards = (0..=0x3E7).filter_map(for_ngh).count();
        assert_eq!(boards, 37);
        assert_eq!(for_ngh(261).unwrap().cmc.unwrap().key, 0xfe);
        assert_eq!(for_ngh(1), None);
    }

    #[test]
    fn pvc_unpacks_a_colour_and_hands_out_a_bank() {
        let mut ram = vec![0u16; 0x1000];
        ram[0xff0] = 0x8FFF;
        pvc_after_write(&mut ram, 0xff0);
        assert_eq!(ram[0xff2] >> 8, 1, "the dark bit");
        ram[0xff8] = 0x0200;
        ram[0xff9] = 0x0001;
        assert_eq!(pvc_bank_base(&mut ram), 0x10_0000 + 0x0102);
        assert_eq!(
            ram[0xff8], 0x02a0,
            "the low byte becomes $A0, the top seven bits stay"
        );
        ram[0xff9] = 0x8001;
        pvc_bank_base(&mut ram);
        assert_eq!(ram[0xff9], 0x0001, "bit 15 is cleared");
    }
}
