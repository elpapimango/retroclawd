//! The Atari ST character set (the one the Western TOS versions and EmuTOS use), as
//! <https://www.unicode.org/Public/MAPPINGS/VENDORS/MISC/ATARIST.TXT> maps it.

/// `$80` to `$FF`.
#[rustfmt::skip]
const HIGH: [char; 128] = [
    '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
    '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
    '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
    '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00A2}', '\u{00A3}', '\u{00A5}', '\u{00DF}', '\u{0192}',
    '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
    '\u{00BF}', '\u{2310}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
    '\u{00E3}', '\u{00F5}', '\u{00D8}', '\u{00F8}', '\u{0153}', '\u{0152}', '\u{00C0}', '\u{00C3}',
    '\u{00D5}', '\u{00A8}', '\u{00B4}', '\u{2020}', '\u{00B6}', '\u{00A9}', '\u{00AE}', '\u{2122}',
    '\u{0133}', '\u{0132}', '\u{05D0}', '\u{05D1}', '\u{05D2}', '\u{05D3}', '\u{05D4}', '\u{05D5}',
    '\u{05D6}', '\u{05D7}', '\u{05D8}', '\u{05D9}', '\u{05DB}', '\u{05DC}', '\u{05DE}', '\u{05E0}',
    '\u{05E1}', '\u{05E2}', '\u{05E4}', '\u{05E6}', '\u{05E7}', '\u{05E8}', '\u{05E9}', '\u{05EA}',
    '\u{05DF}', '\u{05DA}', '\u{05DD}', '\u{05E3}', '\u{05E5}', '\u{00A7}', '\u{2227}', '\u{221E}',
    '\u{03B1}', '\u{03B2}', '\u{0393}', '\u{03C0}', '\u{03A3}', '\u{03C3}', '\u{00B5}', '\u{03C4}',
    '\u{03A6}', '\u{0398}', '\u{03A9}', '\u{03B4}', '\u{222E}', '\u{03C6}', '\u{2208}', '\u{2229}',
    '\u{2261}', '\u{00B1}', '\u{2265}', '\u{2264}', '\u{2320}', '\u{2321}', '\u{00F7}', '\u{2248}',
    '\u{00B0}', '\u{2219}', '\u{00B7}', '\u{221A}', '\u{207F}', '\u{00B2}', '\u{00B3}', '\u{00AF}',
];

/// The character `byte` is on the ST. The control codes below `$20` and `$7F` are their ASCII ones.
#[must_use]
pub fn to_char(byte: u8) -> char {
    match byte.checked_sub(0x80) {
        None => char::from(byte),
        Some(high) => HIGH[usize::from(high)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charset_maps_the_national_letters() {
        for (byte, c) in [
            (0x41, 'A'),
            (0x82, 'é'),
            (0x84, 'ä'),
            (0x86, 'å'),
            (0x94, 'ö'),
            (0x9C, '£'),
            (0x9E, 'ß'),
            (0xB9, '¨'),
            (0xDD, '§'),
            (0xFF, '¯'),
        ] {
            assert_eq!(to_char(byte), c, "{byte:#04x}");
        }
    }
}
