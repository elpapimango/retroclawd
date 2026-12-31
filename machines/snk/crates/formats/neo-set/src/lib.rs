//! Neo Geo cartridge sets: one zip holds the cartridge's chips as files whose extension names the region (`.p1` the 68000
//! program, `.s1` the fix layer, `.c1`/`.c2` sprite data in byte-interleaved pairs, `.m1` the Z80 program, `.v11` and
//! `.v21` the two sample regions). The convention is the one the owner's sets show (fact N1 in `docs/hardware-facts.md`).
//!
//! The input is untrusted: a zip that is damaged, holds too much data or too many entries is an error, never a panic, and
//! the file names are only classified, never used as paths.
#![forbid(unsafe_code)]

pub mod carts;
pub mod cmc;
mod cmc_tables;

use std::fmt;
use std::io::{Cursor, Read};

/// The most data one set may expand to (the largest cartridges are far below this).
pub const MAX_SET_BYTES: u64 = 256 * 1024 * 1024;
/// The most entries one zip may hold.
pub const MAX_ENTRIES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    /// Not a readable zip.
    Zip(String),
    TooManyEntries(usize),
    TooLarge,
    /// A set without a 68000 program is not a cartridge (the BIOS set has none either).
    NoProgram,
    /// `.c` files that do not pair up (an odd count, or two of a pair with different sizes).
    UnpairedSprites,
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetError::Zip(e) => write!(f, "not a readable zip: {e}"),
            SetError::TooManyEntries(n) => write!(f, "{n} entries is more than a set holds"),
            SetError::TooLarge => write!(f, "the set expands to more than {MAX_SET_BYTES} bytes"),
            SetError::NoProgram => write!(f, "no .p file: not a cartridge set"),
            SetError::UnpairedSprites => write!(f, "the .c files do not form pairs of equal size"),
        }
    }
}

impl std::error::Error for SetError {}

const MIB: usize = 1024 * 1024;

/// A cartridge's regions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NeoSet {
    /// The 68000 program: `.p1` first, then `.p2`, and so on.
    pub p: Vec<u8>,
    /// The fix layer's tiles.
    pub s: Vec<u8>,
    /// The sprite data: each pair `.c1`/`.c2` byte-interleaved (`.c1` the even bytes), the pairs one after the other.
    pub c: Vec<u8>,
    /// The Z80 program.
    pub m: Vec<u8>,
    /// The sample region for ADPCM-A: every `.v1x` file in order, or every single-digit `.v` file when there is no `.v2x`.
    pub v_a: Vec<u8>,
    /// The sample region for ADPCM-B: every `.v2x` file in order; empty when the cartridge has none.
    pub v_b: Vec<u8>,
    /// The protection board, when it is one the machine models beyond the plain bank register (fact N53).
    pub board: carts::Board,
    /// How more than 128 KiB of fix tiles are picked from (fact N54).
    pub fix_banks: carts::FixBanks,
    /// The system program the set brings along (The Irritating Maze's, which knows the trackball); empty when it has none.
    pub bios: Vec<u8>,
    pub trackball: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    P,
    S,
    C,
    M,
    V,
}

/// Which region a file name belongs to, and its number (`v11` is number 11).
fn classify(name: &str) -> Option<(Kind, u32)> {
    let ext = name.rsplit('.').next()?.to_ascii_lowercase();
    // `.sp2` is the second program file (the banked part), named like a fix file (fact N47), and `.ep1` a program in EPROMs, which
    // come behind the `.p1` (Metal Slug X) and before any other (Samurai Shodown III)
    if let Some(n) = ext.strip_prefix("ep") {
        return Some((Kind::P, 1000 + n.parse::<u8>().ok()? as u32));
    }
    let ext = match ext.strip_prefix("sp") {
        Some(rest) if !rest.is_empty() => format!("p{rest}"),
        _ => ext,
    };
    let kind = match ext.as_bytes().first()? {
        b'p' => Kind::P,
        b's' => Kind::S,
        b'c' => Kind::C,
        b'm' => Kind::M,
        b'v' => Kind::V,
        _ => return None,
    };
    let digits = &ext[1..];
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    Some((
        kind,
        if kind == Kind::P {
            number * 1000
        } else {
            number
        },
    ))
}

/// The game's number (NGH): the digits the names of its program files start with, else those of its other files (Pochi and Nyaa's
/// program has none), else the number in the program's header, a BCD word at `$108` (V-Liner).
fn game_number(names: &[(Kind, u32)], p: &[u8]) -> Option<u32> {
    let of = |program: bool| {
        names
            .iter()
            .find(|(k, _)| (*k == Kind::P) == program)
            .map(|(_, n)| *n)
    };
    of(true).or_else(|| of(false)).or_else(|| {
        let b = p.get(0x108..0x10A)?;
        Some(u32::from(u16::from_le_bytes([b[0], b[1]])))
    })
}

/// Reads a set from the bytes of its zip.
pub fn load(zip_bytes: &[u8]) -> Result<NeoSet, SetError> {
    load_with_limit(zip_bytes, MAX_SET_BYTES)
}

/// `load` with the cap on the expanded size as a parameter (a test lowers it).
fn load_with_limit(zip_bytes: &[u8], limit: u64) -> Result<NeoSet, SetError> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| SetError::Zip(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(SetError::TooManyEntries(zip.len()));
    }
    let mut files: Vec<(Kind, u32, Vec<u8>)> = Vec::new();
    let mut numbers: Vec<(Kind, u32)> = Vec::new();
    let mut sma: Vec<u8> = Vec::new();
    let mut own_bios: Vec<u8> = Vec::new();
    // the bytes really read count against the cap: a header that declares less than the entry expands to is not believed
    let mut read_total = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| SetError::Zip(e.to_string()))?;
        // the SMA chip's own file (`neo-sma`, `kf.neo-sma`): it holds the end of the fixed program (fact N53)
        if entry.name().ends_with("neo-sma") {
            let mut data = Vec::new();
            entry
                .take(1 << 20)
                .read_to_end(&mut data)
                .map_err(|e| SetError::Zip(e.to_string()))?;
            sma = data;
            continue;
        }
        // a game with a system program of its own (`236-bios.sp1`)
        if entry.name().ends_with("-bios.sp1") {
            let mut data = Vec::new();
            entry
                .take(1 << 20)
                .read_to_end(&mut data)
                .map_err(|e| SetError::Zip(e.to_string()))?;
            own_bios = data;
            continue;
        }
        let Some((kind, number)) = classify(entry.name()) else {
            continue;
        };
        let name = entry.name().rsplit('/').next().unwrap_or("");
        if let Some((digits, _)) = name.split_once('-')
            && let Ok(n) = digits.parse()
        {
            numbers.push((kind, n));
        }
        let declared = entry.size();
        if declared > limit - read_total {
            return Err(SetError::TooLarge);
        }
        let mut data = Vec::new();
        entry
            .take(limit - read_total + 1)
            .read_to_end(&mut data)
            .map_err(|e| SetError::Zip(e.to_string()))?;
        read_total += data.len() as u64;
        if read_total > limit || data.len() as u64 != declared {
            return Err(SetError::TooLarge);
        }
        files.push((kind, number, data));
    }
    files.sort_by_key(|(_, n, _)| *n);
    let of = |k: Kind| files.iter().filter(move |(kind, _, _)| *kind == k);
    let mut set = NeoSet {
        bios: own_bios,
        ..NeoSet::default()
    };
    for (_, _, d) in of(Kind::P) {
        set.p.extend_from_slice(d);
    }
    // a program in one chip of 2 MiB has its fixed half behind the other one (fact N5)
    if set.p.len() == 2 * MIB && of(Kind::P).count() == 1 {
        set.p.rotate_left(MIB);
    }
    if set.p.is_empty() {
        return Err(SetError::NoProgram);
    }
    let cart = game_number(&numbers, &set.p).and_then(carts::for_ngh);
    if let Some(cart) = cart {
        let known = match cart.program {
            carts::Program::Plain => true,
            carts::Program::Kof98 => carts::kof98_decrypt_68k(&mut set.p),
            carts::Program::Blocks(start, blocks) => carts::order_blocks(&mut set.p, start, blocks),
            carts::Program::Sma(chip) => {
                // 1 MiB of fixed program, the last 256 KiB of it the chip's own file, then the 8 MiB of banks
                let mut image = vec![0u8; 0x10_0000];
                image.extend_from_slice(&set.p);
                let n = sma.len().min(0x4_0000);
                image[0x0c_0000..0x0c_0000 + n].copy_from_slice(&sma[..n]);
                let done = chip.decrypt(&mut image);
                if done {
                    set.p = image;
                }
                done
            }
            carts::Program::Pvc(chip) => {
                if set.p.len() >= 0x80_0000 {
                    weave(&mut set.p[..0x80_0000]);
                }
                chip.decrypt(&mut set.p)
            }
        };
        // a program of another size is another release of the game, without the chip
        if known {
            set.board = cart.board;
        }
    }
    for (_, _, d) in of(Kind::S) {
        set.s.extend_from_slice(d);
    }
    for (_, _, d) in of(Kind::M) {
        set.m.extend_from_slice(d);
    }
    let sprites: Vec<&Vec<u8>> = of(Kind::C).map(|(_, _, d)| d).collect();
    if !sprites.len().is_multiple_of(2) {
        return Err(SetError::UnpairedSprites);
    }
    let layout = cart.map_or(carts::Sprites::Row, |c| c.sprites);
    set.trackball = cart.is_some_and(|c| c.trackball);
    // no board has more than four pairs in these layouts, whose gaps would let a small set ask for much memory
    if layout != carts::Sprites::Row && sprites.len() > 8 {
        return Err(SetError::TooManyEntries(sprites.len()));
    }
    for (n, pair) in sprites.chunks(2).enumerate() {
        if pair[0].len() != pair[1].len() {
            return Err(SetError::UnpairedSprites);
        }
        let mut interleaved: Vec<u8> = Vec::with_capacity(pair[0].len() * 2);
        for (a, b) in pair[0].iter().zip(pair[1]) {
            interleaved.push(*a);
            interleaved.push(*b);
        }
        let mut put = |at: usize, data: &[u8]| {
            if set.c.len() < at + data.len() {
                set.c.resize(at + data.len(), 0);
            }
            set.c[at..at + data.len()].copy_from_slice(data);
        };
        match layout {
            carts::Sprites::Row => set.c.append(&mut interleaved),
            carts::Sprites::Slots => put(n * 8 * MIB, &interleaved),
            carts::Sprites::Halves => {
                let (low, high) = interleaved.split_at(interleaved.len().min(2 * MIB));
                put(n * 2 * MIB, low);
                put((n + 2) * 2 * MIB, high);
            }
        }
    }
    // a board with a NEO-CMC chip: unscramble the sprites, then the fix layer is the end of them (facts N49, N54)
    if let Some((cart, cmc)) = cart.and_then(|c| Some((c, c.cmc?))) {
        if cmc.chip == cmc::Chip::Cmc50 {
            set.m = cmc::decrypt_m1(&set.m);
        }
        if cmc::decrypt_sprites(&mut set.c, cmc) {
            set.s = cmc::fix_from_sprites(&set.c, cart.fix_len);
            set.fix_banks = cart.fix_banks;
        }
    }
    let has_b = of(Kind::V).any(|(_, n, _)| (20..30).contains(n) || (200..300).contains(n));
    for (_, n, d) in of(Kind::V) {
        if has_b && (20..30).contains(n) {
            set.v_b.extend_from_slice(d);
        } else {
            set.v_a.extend_from_slice(d);
        }
    }
    // the sample ROMs of the boards with a NEO-PCM2 chip (fact N53)
    match cart.map(|c| c.pcm2) {
        Some(carts::Pcm2::Halves(n)) => carts::pcm2_decrypt(&mut set.v_a, n),
        Some(carts::Pcm2::Swap(kind)) => {
            carts::pcm2_swap(&mut set.v_a, kind);
        }
        _ => {}
    }
    Ok(set)
}

/// The PVC boards' two program files alternate by 16-bit words: p1, p2, p1, p2, ... (fact N53).
fn weave(p: &mut [u8]) {
    let copy = p.to_vec();
    let (p1, p2) = copy.split_at(p.len() / 2);
    let pairs = p1
        .as_chunks::<2>()
        .0
        .iter()
        .zip(p2.as_chunks::<2>().0.iter());
    for (to, (a, b)) in p.as_chunks_mut::<4>().0.iter_mut().zip(pairs) {
        to[..2].copy_from_slice(a);
        to[2..].copy_from_slice(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            w.start_file(*name, options).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn the_extension_names_the_region_and_the_number_the_order() {
        assert_eq!(classify("010-p1.p1"), Some((Kind::P, 1000)));
        assert_eq!(classify("010-V12.V12"), Some((Kind::V, 12)));
        assert_eq!(classify("a.c10"), Some((Kind::C, 10)));
        assert_eq!(classify("readme.txt"), None);
        assert_eq!(classify("noext"), None);
        assert_eq!(classify("241-p2.sp2"), Some((Kind::P, 2000)));
        assert_eq!(classify("x.s1"), Some((Kind::S, 1)));
        assert_eq!(classify("250-p2.ep1"), Some((Kind::P, 1001)));
        assert_eq!(classify("x.ep"), None);
        assert_eq!(classify("x.p"), None);
        assert_eq!(classify("x.p1x"), None);
    }

    #[test]
    fn the_games_number_comes_from_the_names_or_the_header() {
        assert_eq!(
            game_number(&[(Kind::C, 59), (Kind::P, 216)], &[]),
            Some(216)
        );
        assert_eq!(game_number(&[(Kind::C, 267)], &[0; 0x200]), Some(267));
        let mut p = vec![0u8; 0x200];
        p[0x108..0x10A].copy_from_slice(&[0xE7, 0x03]);
        assert_eq!(game_number(&[], &p), Some(0x3E7));
        assert_eq!(game_number(&[], &[1, 2]), None);
    }

    #[test]
    fn the_program_files_of_a_pvc_board_are_woven_by_words() {
        let mut p = [1, 2, 3, 4, 5, 6, 7, 8];
        weave(&mut p);
        assert_eq!(p, [1, 2, 5, 6, 3, 4, 7, 8]);
    }

    #[test]
    fn a_set_is_split_into_regions_and_the_sprite_pairs_are_interleaved() {
        let bytes = zip_of(&[
            ("g-p2.p2", &[3, 4]),
            ("g-p1.p1", &[1, 2]),
            ("g-s1.s1", &[9]),
            ("g-m1.m1", &[7, 7]),
            ("g-c1.c1", &[0xA0, 0xA1]),
            ("g-c2.c2", &[0xB0, 0xB1]),
            ("g-c3.c3", &[0xC0]),
            ("g-c4.c4", &[0xD0]),
            ("g-v12.v12", &[2]),
            ("g-v11.v11", &[1]),
            ("g-v21.v21", &[5]),
            ("notes.txt", &[0]),
        ]);
        let set = load(&bytes).unwrap();
        assert_eq!(set.p, [1, 2, 3, 4]);
        assert_eq!(set.s, [9]);
        assert_eq!(set.m, [7, 7]);
        assert_eq!(set.c, [0xA0, 0xB0, 0xA1, 0xB1, 0xC0, 0xD0]);
        assert_eq!(set.v_a, [1, 2]);
        assert_eq!(set.v_b, [5]);
    }

    #[test]
    fn without_a_second_sample_region_every_v_file_is_one_region() {
        let set = load(&zip_of(&[
            ("a.p1", &[1]),
            ("a.v1", &[1, 2]),
            ("a.v2", &[3]),
        ]))
        .unwrap();
        assert_eq!(set.v_a, [1, 2, 3]);
        assert!(set.v_b.is_empty());
    }

    #[test]
    fn the_cap_counts_every_entry_together() {
        let bytes = zip_of(&[("a.p1", &[1; 600]), ("a.s1", &[2; 600])]);
        assert!(load_with_limit(&bytes, 1200).is_ok());
        assert_eq!(load_with_limit(&bytes, 1199), Err(SetError::TooLarge));
        assert_eq!(load_with_limit(&bytes, 599), Err(SetError::TooLarge));
    }

    #[test]
    fn the_sprite_chips_sit_where_the_games_board_has_them() {
        let mib = 1024 * 1024;
        let chip = |n: u8| -> Vec<u8> {
            // the first half of the chip is filled with n, the second with n + 10
            let mut v = vec![n; mib];
            v.extend(vec![n + 10; mib]);
            v
        };
        let (c1, c2, c3, c4) = (chip(1), chip(2), chip(3), chip(4));
        let bytes = zip_of(&[
            ("044-p1.p1", &[1]),
            ("044-c1.c1", &c1),
            ("044-c2.c2", &c2),
            ("044-c3.c3", &c3),
            ("044-c4.c4", &c4),
        ]);
        let set = load(&bytes).unwrap();
        assert_eq!(set.c.len(), 8 * mib);
        // 2 MiB stretches of the sprite space: pair one first half, pair two first half, pair one second half, pair two second half
        let at = |k: usize| (set.c[k * 2 * mib], set.c[k * 2 * mib + 1]);
        assert_eq!(
            [at(0), at(1), at(2), at(3)],
            [(1, 2), (3, 4), (11, 12), (13, 14)]
        );
        // the second pair of World Heroes Perfect at 8 MiB
        let bytes = zip_of(&[
            ("090-p1.p1", &[1]),
            ("090-c1.c1", &c1),
            ("090-c2.c2", &c2),
            ("064-c3.c3", &c3),
            ("064-c4.c4", &c4),
        ]);
        let set = load(&bytes).unwrap();
        assert_eq!(set.c.len(), 12 * mib);
        assert_eq!((set.c[4 * mib], set.c[8 * mib]), (0, 3));
    }

    #[test]
    fn a_two_mib_program_chip_is_turned_round_and_other_games_sprites_stay_in_a_row() {
        let mib = 1024 * 1024;
        let chip = |n: u8| -> Vec<u8> {
            let mut v = vec![n; mib];
            v.extend(vec![n + 10; mib]);
            v
        };
        let (c1, c2, c3, c4) = (chip(1), chip(2), chip(3), chip(4));
        let mut p = vec![1u8; mib];
        p.extend(vec![2u8; mib]);
        let bytes = zip_of(&[
            ("a.p1", &p),
            ("a.c1", &c1),
            ("a.c2", &c2),
            ("a.c3", &c3),
            ("a.c4", &c4),
        ]);
        let set = load(&bytes).unwrap();
        assert_eq!((set.p[0], set.p[mib]), (2, 1));
        let two = load(&zip_of(&[("a.p1", &p[..mib]), ("a.p2", &p[mib..])])).unwrap();
        assert_eq!((two.p[0], two.p[mib]), (1, 2), "two chips stay in order");
        let at = |k: usize| (set.c[k * mib], set.c[k * mib + 1]);
        assert_eq!(
            [at(0), at(2), at(4), at(6)],
            [(1, 2), (11, 12), (3, 4), (13, 14)]
        );
    }

    #[test]
    fn damaged_or_wrong_sets_are_errors() {
        assert!(matches!(load(b"not a zip"), Err(SetError::Zip(_))));
        assert_eq!(load(&zip_of(&[("a.s1", &[1])])), Err(SetError::NoProgram));
        assert_eq!(
            load(&zip_of(&[("a.p1", &[1]), ("a.c1", &[1])])),
            Err(SetError::UnpairedSprites)
        );
        assert_eq!(
            load(&zip_of(&[
                ("a.p1", &[1]),
                ("a.c1", &[1]),
                ("a.c2", &[1, 2])
            ])),
            Err(SetError::UnpairedSprites)
        );
    }
}

#[cfg(test)]
mod real_sets {
    /// Reads the sets named by `RC_NEOSETS` (paths separated by `;`) and prints their region sizes.
    #[test]
    #[ignore]
    fn real_sets_load() {
        let Ok(paths) = std::env::var("RC_NEOSETS") else {
            return;
        };
        for p in paths.split(';') {
            let set = super::load(&std::fs::read(p).unwrap()).unwrap();
            println!(
                "{p}: p {} s {} c {} m {} v_a {} v_b {}",
                set.p.len(),
                set.s.len(),
                set.c.len(),
                set.m.len(),
                set.v_a.len(),
                set.v_b.len()
            );
            assert!(!set.p.is_empty());
        }
    }
}
