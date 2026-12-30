//! The keyboard tables inside a TOS ROM, so that a typed character becomes the keys that make it on that ROM.
//!
//! A table is 128 bytes, the character each scancode types. EmuTOS points at its tables with a struct of longs `norm,
//! shift, caps, altnorm, altshift, altcaps, dead`; Atari's TOS has the shifted table right after the plain one. The Alt
//! tables are `(scancode, character)` pairs ending in 0, and the characters 1 to 7 are dead keys whose table of
//! `(letter, result)` pairs `dead[c - 1]` points at.

use std::collections::BTreeMap;

use crate::charset::Charset;

/// One key with the modifiers held for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub scancode: u8,
    pub shift: bool,
    pub alt: bool,
}

/// How a character is typed: a dead key first, if it needs one, then the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    pub dead: Option<Stroke>,
    pub stroke: Stroke,
    /// The key is one of the second layout (Greek, Russian), which has to be switched on.
    pub second: bool,
}

type Pairs = Vec<(u8, u8)>;

/// The tables of one ROM.
#[derive(Debug)]
pub struct KeyTables {
    charset: Charset,
    /// The Latin layout, and the national one the user switches to on a Greek or Russian EmuTOS.
    layouts: Vec<Layout>,
}

#[derive(Debug)]
struct Layout {
    norm: [u8; 128],
    shift: [u8; 128],
    alt: Pairs,
    alt_shift: Pairs,
    /// `(dead key code 1..=7, its (letter, result) pairs)`.
    dead: Vec<(u8, Pairs)>,
}

/// The dead key codes.
const DEAD: std::ops::RangeInclusive<u8> = 1..=7;

fn long(rom: &[u8], at: usize) -> Option<u32> {
    let bytes = rom.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn table(rom: &[u8], at: usize) -> Option<[u8; 128]> {
    rom.get(at..at.checked_add(128)?)?.try_into().ok()
}

/// A plain table starts with nothing and Esc, and has Backspace, Tab, Return and Space where the ST does.
fn is_plain_table(t: &[u8]) -> bool {
    t[0] == 0 && t[1] == 0x1B && t[14] == 8 && t[15] == 9 && t[28] == 0x0D && t[57] == 0x20
}

/// `(key, character)` pairs up to a 0 byte.
fn pairs(rom: &[u8], at: usize) -> Option<Pairs> {
    let mut found = Vec::new();
    let mut at = at;
    loop {
        let first = *rom.get(at)?;
        if first == 0 {
            return Some(found);
        }
        found.push((first, *rom.get(at + 1)?));
        at += 2;
    }
}

/// The tables of `rom` (a TOS image with its header), or `None` when there are none that can be read whole.
#[must_use]
pub fn find(rom: &[u8]) -> Option<KeyTables> {
    let base = long(rom, 8)?;
    let plain: Vec<usize> = rom
        .windows(128)
        .enumerate()
        .filter(|(_, t)| is_plain_table(t))
        .map(|(at, _)| at)
        .collect();
    // EmuTOS: a struct pointing at the plain, shifted and Caps Lock tables, 128 bytes apart
    let structure = plain.iter().find_map(|&at| {
        let first = base.checked_add(u32::try_from(at).ok()?)?;
        let mut wanted = [0u8; 12];
        for (i, chunk) in wanted.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            chunk.copy_from_slice(&first.wrapping_add(128 * i as u32).to_be_bytes());
        }
        let found = rom.windows(12).position(|w| w == wanted)?;
        Some((at, found))
    });
    let charset = Charset::of(rom);
    let Some((norm, found)) = structure else {
        let layout = layout(rom, *plain.first()?, None, 0)?;
        return Some(KeyTables {
            charset,
            layouts: vec![layout],
        });
    };
    let offset = |pointer: u32| usize::try_from(pointer.checked_sub(base)?).ok();
    let field = |index: usize| long(rom, found + 4 * index);
    let dead = field(6)?;
    // A ROM with a second layout has its three tables where the others have the Alternate lists.
    let second = offset(field(3)?).filter(|at| plain.contains(at));
    let layouts = match second {
        Some(at) => vec![layout(rom, norm, None, dead)?, layout(rom, at, None, dead)?],
        None => vec![layout(rom, norm, Some((field(3)?, field(4)?)), dead)?],
    };
    Some(KeyTables { charset, layouts })
}

/// The layout whose plain table is at `norm_at`, with the pointers to its Alternate lists and to the dead keys' (0: none).
fn layout(rom: &[u8], norm_at: usize, alt: Option<(u32, u32)>, dead_at: u32) -> Option<Layout> {
    let base = long(rom, 8)?;
    let offset = |pointer: u32| usize::try_from(pointer.checked_sub(base)?).ok();
    let list = |pointer: u32| -> Option<Pairs> {
        match pointer {
            0 => Some(Vec::new()),
            pointer => pairs(rom, offset(pointer)?),
        }
    };
    let (alt, alt_shift) = alt.unwrap_or_default();
    let norm = table(rom, norm_at)?;
    let shift = table(rom, norm_at + 128)?;
    let mut dead = Vec::new();
    if dead_at != 0 {
        for code in DEAD {
            let used = norm.contains(&code) || shift.contains(&code);
            if used {
                let at = offset(dead_at)? + 4 * usize::from(code - 1);
                dead.push((code, pairs(rom, offset(long(rom, at)?)?)?));
            }
        }
    }
    Some(Layout {
        norm,
        shift,
        alt: list(alt)?,
        alt_shift: list(alt_shift)?,
        dead,
    })
}

/// The keys of the main block: not the function, cursor and keypad keys.
fn is_typing_key(scancode: u8) -> bool {
    matches!(scancode, 0x02..=0x35 | 0x39 | 0x60)
}

impl KeyTables {
    /// Every character the ROM's keys make, each with the fewest modifiers: plain, Shift, Alternate, Alternate+Shift,
    /// then through a dead key, then with the second layout.
    #[must_use]
    pub fn typing(&self) -> BTreeMap<char, Typed> {
        let mut typing = BTreeMap::new();
        for (i, layout) in self.layouts.iter().enumerate() {
            for (c, typed) in layout.typing(self.charset, i > 0) {
                typing.entry(c).or_insert(typed);
            }
        }
        // Romanian: the fonts and keyboards of the time write s and t with a cedilla where Unicode has a comma
        for (comma, cedilla) in [('ș', 'ş'), ('ț', 'ţ'), ('Ș', 'Ş'), ('Ț', 'Ţ')] {
            if let Some(&typed) = typing.get(&cedilla)
                && typing.contains_key(&'ţ')
            {
                typing.entry(comma).or_insert(typed);
            }
        }
        typing
    }

    /// Whether the ROM has a second layout.
    #[must_use]
    pub fn dual(&self) -> bool {
        self.layouts.len() > 1
    }
}

impl Layout {
    fn typing(&self, charset: Charset, second: bool) -> BTreeMap<char, Typed> {
        let stroke = |scancode, shift, alt| Stroke {
            scancode,
            shift,
            alt,
        };
        let strokes = (0u8..128)
            .map(|s| (stroke(s, false, false), self.norm[usize::from(s)]))
            .chain((0u8..128).map(|s| (stroke(s, true, false), self.shift[usize::from(s)])))
            .chain(self.alt.iter().map(|&(s, c)| (stroke(s, false, true), c)))
            .chain(
                self.alt_shift
                    .iter()
                    .map(|&(s, c)| (stroke(s, true, true), c)),
            )
            .filter(|(k, _)| is_typing_key(k.scancode))
            // Alternate with the number row is a function code: the Swiss and Hungarian ROMs list characters there and type none
            .filter(|(k, _)| !(k.alt && matches!(k.scancode, 0x02..=0x0D)));
        let mut typing = BTreeMap::new();
        let mut dead_keys = Vec::new();
        for (key, byte) in strokes {
            if DEAD.contains(&byte) {
                dead_keys.push((key, byte));
            } else if byte >= 0x20
                && byte != 0x7F
                && let Some(c) = charset.to_char(byte)
            {
                typing.entry(c).or_insert(Typed {
                    dead: None,
                    stroke: key,
                    second,
                });
            }
        }
        let direct = typing.clone();
        for (key, code) in dead_keys {
            let Some((_, results)) = self.dead.iter().find(|(c, _)| *c == code) else {
                continue;
            };
            for &(letter, result) in results {
                if result >= 0x20
                    && let Some(typed) = charset.to_char(letter).and_then(|c| direct.get(&c))
                    && let Some(c) = charset.to_char(result)
                {
                    typing.entry(c).or_insert(Typed {
                        dead: Some(key),
                        stroke: typed.stroke,
                        second,
                    });
                }
            }
        }
        typing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x00FC_0000;
    const NORM: usize = 0x1000;
    const SHIFT: usize = 0x1080;
    const STRUCT: usize = 0x1200;

    fn table(entries: &[(u8, u8)]) -> [u8; 128] {
        let mut t = [0u8; 128];
        for (scan, c) in [(1, 0x1B), (14, 8), (15, 9), (28, 0x0D), (57, 0x20)] {
            t[scan] = c;
        }
        for &(scan, c) in entries {
            t[usize::from(scan)] = c;
        }
        t
    }

    fn put(rom: &mut [u8], at: usize, bytes: &[u8]) {
        rom[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn pointer(rom: &mut [u8], at: usize, to: usize) {
        put(rom, at, &(BASE + to as u32).to_be_bytes());
    }

    /// `a` on 0x1E, `7` / `/` on 0x08, a dead `^` on 0x1A, Alt+0x1A `[`, Alt+Shift+0x1A `{`.
    fn rom(with_struct: bool) -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        pointer(&mut rom, 8, 0);
        put(
            &mut rom,
            NORM,
            &table(&[(0x1E, b'a'), (0x08, b'7'), (0x1A, 1)]),
        );
        put(
            &mut rom,
            SHIFT,
            &table(&[(0x1E, b'A'), (0x08, b'/'), (0x1A, b'a')]),
        );
        if with_struct {
            for (i, at) in [NORM, SHIFT, 0x1100, 0x1300, 0x1310, 0x1320, 0x1340]
                .iter()
                .enumerate()
            {
                pointer(&mut rom, STRUCT + 4 * i, *at);
            }
            put(&mut rom, 0x1300, &[0x1A, b'[', 0]);
            put(&mut rom, 0x1310, &[0x1A, b'{', 0]);
            put(&mut rom, 0x1320, &[0]);
            pointer(&mut rom, 0x1340, 0x1350);
            put(&mut rom, 0x1350, &[b'a', 0x83, b' ', b'^', 0]);
        }
        rom
    }

    fn stroke(scancode: u8, shift: bool, alt: bool) -> Stroke {
        Stroke {
            scancode,
            shift,
            alt,
        }
    }

    fn direct(scancode: u8, shift: bool, alt: bool) -> Typed {
        Typed {
            dead: None,
            stroke: stroke(scancode, shift, alt),
            second: false,
        }
    }

    #[test]
    fn finds_the_struct_tables() {
        let typing = find(&rom(true)).unwrap().typing();
        assert_eq!(typing[&'a'], direct(0x1E, false, false));
        assert_eq!(typing[&'/'], direct(0x08, true, false));
        assert_eq!(typing[&'['], direct(0x1A, false, true));
        assert_eq!(typing[&'{'], direct(0x1A, true, true));
        assert_eq!(typing[&' '], direct(0x39, false, false));
        assert!(
            !typing.contains_key(&'\r'),
            "control characters are not typed"
        );
    }

    #[test]
    fn falls_back_to_plain_and_shift_without_a_struct() {
        let typing = find(&rom(false)).unwrap().typing();
        assert_eq!(typing[&'/'], direct(0x08, true, false));
        assert!(!typing.contains_key(&'['));
    }

    #[test]
    fn typing_prefers_the_fewest_modifiers() {
        // `a` is plain on 0x1E and shifted on 0x1A
        let typing = find(&rom(true)).unwrap().typing();
        assert_eq!(typing[&'a'], direct(0x1E, false, false));
    }

    #[test]
    fn a_dead_key_gives_two_strokes() {
        let typing = find(&rom(true)).unwrap().typing();
        let dead = Some(stroke(0x1A, false, false));
        assert_eq!(
            typing[&'â'],
            Typed {
                dead,
                stroke: stroke(0x1E, false, false),
                second: false,
            }
        );
        assert_eq!(
            typing[&'^'],
            Typed {
                dead,
                stroke: stroke(0x39, false, false),
                second: false,
            }
        );
    }

    #[test]
    fn tables_in_place_of_the_alternate_lists_are_a_second_layout() {
        let mut rom = rom(true);
        put(&mut rom, 0x1800, &table(&[(0x1E, 0x98), (0x08, b'7')]));
        put(&mut rom, 0x1880, &table(&[(0x1E, 0x80)]));
        pointer(&mut rom, STRUCT + 12, 0x1800);
        rom[0x1D] = 0x3F;
        put(&mut rom, 0x2C, b"ETOS");
        let tables = find(&rom).unwrap();
        assert!(tables.dual());
        let typing = tables.typing();
        assert_eq!(typing[&'a'], direct(0x1E, false, false));
        assert_eq!(typing[&'7'], direct(0x08, false, false), "in both layouts");
        assert_eq!(
            (typing[&'α'].second, typing[&'α'].stroke.shift),
            (true, false)
        );
        assert_eq!(
            (typing[&'Α'].second, typing[&'Α'].stroke.shift),
            (true, true)
        );
        assert!(!find(&self::rom(true)).unwrap().dual());
    }

    #[test]
    fn a_rom_without_tables_is_none() {
        assert!(find(&vec![0u8; 0x2000]).is_none());
        assert!(find(&[]).is_none());
    }

    #[test]
    fn a_truncated_rom_is_none() {
        let full = rom(true);
        assert!(find(&full[..NORM + 100]).is_none());
        assert!(find(&full[..0x1302]).is_none(), "the alt table is cut off");
    }

    /// `RC_TOS_DIR` holds the EmuTOS 1.4 images (`etos192de.img` ...).
    #[test]
    #[ignore = "needs the EmuTOS images"]
    fn every_emutos_image_types_ascii() {
        let dir = std::env::var("RC_TOS_DIR").expect("RC_TOS_DIR");
        let mut missing = Vec::new();
        for size in [192, 256] {
            for country in [
                "us", "uk", "de", "fr", "es", "it", "se", "fi", "sg", "no", "nl", "ca", "cz", "gr",
                "hu", "pl", "ro", "ru", "tr",
            ] {
                let name = format!("etos{size}{country}.img");
                let rom = std::fs::read(std::path::Path::new(&dir).join(&name)).expect("image");
                let typing = find(&rom)
                    .unwrap_or_else(|| panic!("{name}: no tables"))
                    .typing();
                let national = match country {
                    "cz" => "ěščřžýáíéúůó",
                    "gr" => "αβγδεζηθικλμνξοπρστυφχψωςάέήίόύώϊϋΑΒΓΔΩΆΈ",
                    "hu" => "öüóőúéáűíÖÜÓŐÚÉÁŰÍ§",
                    "pl" => "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ",
                    "ro" => "ăîâșțĂÂȘȚ",
                    "ru" => "абвгдежзийклмнопрстуфхцчшщъыьэюяёАБВГДЕЖЗИЙЁ№",
                    "tr" => "ğüşıöçĞÜŞİÖÇ€",
                    _ => "",
                };
                // what no key of that ROM makes (the capitals of the Czech letters are on Caps Lock)
                let absent = match country {
                    "cz" => "$+;[\\]{|}~",
                    "hu" => "'?^`~",
                    "ro" => "\"'<>[\\]{|}",
                    "sg" => "#@|~",
                    "tr" => "`",
                    _ => "",
                };
                let found: String = (' '..='~')
                    .chain(national.chars())
                    .filter(|c| !typing.contains_key(c))
                    .collect();
                if found != absent {
                    missing.push(format!("{name}: {found}"));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
