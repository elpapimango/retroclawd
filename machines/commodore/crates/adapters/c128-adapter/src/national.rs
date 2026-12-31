//! The typed characters of a national C128. Its KERNAL has a second set of key tables beside the ASCII ones at `$FA80`: plain
//! at `$FD29`, with Shift at `$FD82`, with the Commodore key at `$FDDB`, used while the ASCII/DIN key (CAPS LOCK elsewhere) is
//! down. Which character a code is comes from the upper half of the character ROM, read off its shapes. The keys are named
//! after the character (`Char00E5`), as on the Atari ST; the matrix positions are `keyboard.rs`'s.

use std::collections::BTreeMap;

use adapter_api::typed_keys::{Stroke, Typed, TypedKeys};
use c128::C128Key;

const TABLE_KEYS: usize = 88;
const PLAIN: usize = 0x3D29;
const SHIFTED: usize = 0x3D82;
const WITH_COMMODORE: usize = 0x3DDB;

/// The characters of screen codes `$1B-$1F`, `$40`, `$5B-$5F` and `$60-$7F` that a DIN set has instead of the US set's (a space:
/// a graphic, or nothing to type), and `$00`.
struct Charset {
    crc: u32,
    at: char,
    low: &'static str,
    high: &'static str,
    graphics: &'static str,
}

const CHARSETS: [Charset; 5] = [
    // German (315079-01)
    Charset {
        crc: 0xFE5A2DB1,
        at: '§',
        low: "[\\]^_",
        high: "`ÄÖÜπ ",
        graphics: "            é£è´@µàùâêîôû√Σäöüß ",
    },
    // Norwegian and Danish (325078-02)
    Charset {
        crc: 0xBA95C625,
        at: '@',
        low: "æøå^_",
        high: " ÆØÅπ ",
        graphics: "",
    },
    // Swedish and Finnish (325181-01)
    Charset {
        crc: 0x7A70D9B8,
        at: '@',
        low: "äöå^_",
        high: " ÄÖÅ  ",
        graphics: "",
    },
    // French and Italian (325167-02)
    Charset {
        crc: 0xBAD36B88,
        at: '@',
        low: "[\\]^_",
        high: "`ëï°πç",
        graphics: "            £´^¨§àèìòùâêîôûäöüßé",
    },
    // Swiss (325173-01)
    Charset {
        crc: 0xC8DEF186,
        at: '@',
        low: "[\\]^_",
        high: "`ëï²πç",
        graphics: "            £´^¨§àèìòùâêîôûäöüßé",
    },
];

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

impl Charset {
    /// The character of a code the KERNAL puts into the keyboard buffer (in the lower/upper case set).
    fn character(&self, code: u8) -> Option<char> {
        let pick = |set: &str, at: u8| set.chars().nth(usize::from(at)).filter(|&c| c != ' ');
        match code {
            0x20..=0x3F => Some(char::from(code)),
            0x40 => Some(self.at),
            0x41..=0x5A => Some(char::from(code + 0x20)),
            0x5B..=0x5F => pick(self.low, code - 0x5B),
            0xA0..=0xBF => pick(self.graphics, code - 0xA0),
            0xC0 => pick(self.high, 0),
            0xC1..=0xDA => Some(char::from(code - 0x80)),
            0xDB..=0xDF => pick(self.high, code - 0xDA),
            _ => None,
        }
    }
}

/// The keyboard the ROMs give the machine; `None` where they are not a national pair.
pub fn keyboard(
    kernal: &[u8],
    chargen: &[u8],
    keys: &[(&str, C128Key)],
) -> Option<TypedKeys<C128Key>> {
    let crc = crc32(chargen);
    let set = CHARSETS.iter().find(|s| s.crc == crc)?;
    Some(TypedKeys::new(
        typing(kernal, set, keys)?,
        vec![("ShiftLeft", C128Key::LeftShift)],
    ))
}

fn typing(
    kernal: &[u8],
    set: &Charset,
    keys: &[(&str, C128Key)],
) -> Option<BTreeMap<char, Typed<C128Key>>> {
    let mut typing = BTreeMap::new();
    for (table, modifier) in [
        (PLAIN, None),
        (SHIFTED, Some(C128Key::LeftShift)),
        (WITH_COMMODORE, Some(C128Key::Commodore)),
    ] {
        // the numeric pad comes after the main keys: its digits count only where those have none
        for at in 0..TABLE_KEYS {
            let position = ((at / 8) as u8, (at % 8) as u8);
            let Some(&(_, key)) = keys.iter().find(|(_, k)| k.position() == position) else {
                continue;
            };
            if let Some(c) = set.character(*kernal.get(table + at)?)
                && (modifier.is_none() || at < 64)
            {
                typing.entry(c).or_insert(Typed {
                    dead: None,
                    stroke: Stroke {
                        modifiers: modifier.into_iter().collect(),
                        key,
                    },
                });
            }
        }
    }
    Some(typing)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A KERNAL whose DIN tables have only the keys given: position, plain, with Shift.
    fn kernal(keys: &[(usize, u8, u8)]) -> Vec<u8> {
        let mut rom = vec![0xFF; c128::KERNAL_IMAGE_SIZE];
        for &(at, plain, shifted) in keys {
            (rom[PLAIN + at], rom[SHIFTED + at]) = (plain, shifted);
        }
        rom
    }

    fn typed(set: usize, code: u8) -> Option<char> {
        CHARSETS[set].character(code)
    }

    #[test]
    fn the_codes_of_the_umlaut_keys_are_those_characters() {
        // the codes the German, Swedish, Norwegian and French tables have on their own keys
        assert_eq!(
            [0xBB, 0xBC, 0xBD, 0xBE].map(|c| typed(0, c).unwrap()),
            ['ä', 'ö', 'ü', 'ß']
        );
        assert_eq!(
            [0x5B, 0x5C, 0x5D, 0xDD].map(|c| typed(2, c).unwrap()),
            ['ä', 'ö', 'å', 'Å']
        );
        assert_eq!(
            [0x5B, 0x5C, 0x5D].map(|c| typed(1, c).unwrap()),
            ['æ', 'ø', 'å']
        );
        assert_eq!(
            [0xBF, 0xB2, 0xDF, 0xB1].map(|c| typed(3, c).unwrap()),
            ['é', 'è', 'ç', 'à']
        );
        assert_eq!((typed(3, 0xDD), typed(4, 0xDD)), (Some('°'), Some('²')));
        assert_eq!(typed(1, 0xB0), None, "a graphic");
    }

    #[test]
    fn a_character_is_on_the_first_table_that_has_it() {
        // the colon key types o-umlaut, the 7 key a slash with Shift, a pad key a 7 too
        let rom = kernal(&[(45, 0x5C, 0xDC), (24, 0x37, 0x2F), (70, 0x37, 0x37)]);
        let keys = [
            ("Colon", C128Key::Colon),
            ("Digit7", C128Key::Digit7),
            ("Numpad7", C128Key::Keypad7),
        ];
        let found: Vec<_> = typing(&rom, &CHARSETS[2], &keys)
            .unwrap()
            .into_iter()
            .map(|(c, t)| (c, t.stroke.key, t.stroke.modifiers.len()))
            .collect();
        let expected = [
            ('/', C128Key::Digit7, 1),
            ('7', C128Key::Digit7, 0),
            ('Ö', C128Key::Colon, 1),
            ('ö', C128Key::Colon, 0),
        ];
        assert_eq!(found, expected);
        assert!(keyboard(&rom, &[0; 0x2000], &keys).is_none(), "a US set");
    }
}
