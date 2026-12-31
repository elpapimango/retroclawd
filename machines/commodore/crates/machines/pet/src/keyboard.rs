//! The two keyboards. The matrices are what the editor ROMs' own key tables say: a ROM scans row 0 bit 0 with the last entry of its
//! table (facts PK1 and PK2 of `docs/pet-facts.md`). The names are the host's for the key in the same place, and names of our own for
//! the symbols the graphics keyboard has a key for.

pub type Place = (u8, u8);
pub type Matrix = [[&'static str; 8]; 10];

/// The graphics keyboard: every symbol has a key, the digits are a pad.
pub const GRAPHICS: Matrix = [
    [
        "Exclaim",
        "Hash",
        "Percent",
        "Ampersand",
        "ParenLeft",
        "BackArrow",
        "Home",
        "ArrowRight",
    ],
    [
        "DoubleQuote",
        "Dollar",
        "Apostrophe",
        "Backslash",
        "ParenRight",
        "",
        "ArrowDown",
        "Backspace",
    ],
    [
        "KeyQ", "KeyE", "KeyT", "KeyU", "KeyO", "UpArrow", "Digit7", "Digit9",
    ],
    [
        "KeyW", "KeyR", "KeyY", "KeyI", "KeyP", "", "Digit8", "Slash",
    ],
    [
        "KeyA", "KeyD", "KeyG", "KeyJ", "KeyL", "", "Digit4", "Digit6",
    ],
    [
        "KeyS", "KeyF", "KeyH", "KeyK", "Colon", "", "Digit5", "Asterisk",
    ],
    [
        "KeyZ",
        "KeyC",
        "KeyB",
        "KeyM",
        "Semicolon",
        "Enter",
        "Digit1",
        "Digit3",
    ],
    [
        "KeyX", "KeyV", "KeyN", "Comma", "Question", "", "Digit2", "Plus",
    ],
    [
        "Shift",
        "At",
        "BracketRight",
        "",
        "Greater",
        "ShiftRight",
        "Digit0",
        "Minus",
    ],
    [
        "ReverseOn",
        "BracketLeft",
        "Space",
        "Less",
        "Stop",
        "",
        "Period",
        "Equal",
    ],
];

const GRAPHICS_CHARS: [&str; 10] = [
    "!#%&(_\0\0",
    "\"$'\\)\0\0\0",
    "qetuo^79",
    "wryip\x008/",
    "adgjl\x0046",
    "sfhk:\x005*",
    "zcbm;\x0013",
    "xvn,?\x002+",
    "\0@]\0>\x000-",
    "\0[ <\0\0.=",
];

/// The business keyboard of the 8032: a typewriter's, with a pad of digits.
pub const BUSINESS: Matrix = [
    [
        "Digit2",
        "Digit5",
        "Digit8",
        "Minus",
        "Numpad8",
        "ArrowRight",
        "",
        "",
    ],
    [
        "Digit1", "Digit4", "Digit7", "Digit0", "Numpad7", "UpArrow", "", "Numpad9",
    ],
    [
        "Escape",
        "KeyS",
        "KeyF",
        "KeyH",
        "BracketRight",
        "KeyK",
        "Semicolon",
        "Numpad5",
    ],
    [
        "KeyA", "KeyD", "KeyG", "KeyJ", "Enter", "KeyL", "At", "Numpad6",
    ],
    [
        "Tab",
        "KeyW",
        "KeyR",
        "KeyY",
        "Backslash",
        "KeyI",
        "KeyP",
        "Backspace",
    ],
    [
        "KeyQ",
        "KeyE",
        "KeyT",
        "KeyU",
        "ArrowDown",
        "KeyO",
        "BracketLeft",
        "Numpad4",
    ],
    [
        "Shift",
        "KeyC",
        "KeyB",
        "Period",
        "NumpadDecimal",
        "",
        "ShiftRight",
        "Numpad0",
    ],
    ["KeyZ", "KeyV", "KeyN", "Comma", "Numpad2", "", "Repeat", ""],
    [
        "ReverseOn",
        "KeyX",
        "Space",
        "KeyM",
        "Home",
        "",
        "Slash",
        "Numpad1",
    ],
    [
        "BackArrow",
        "Digit3",
        "Digit6",
        "Digit9",
        "Stop",
        "Colon",
        "",
        "Numpad3",
    ],
];

const BUSINESS_CHARS: [&str; 10] = [
    "258-\0\0\0\0",
    "1470\0^\0\0",
    "\0sfh]k;\0",
    "adgj\0l@\0",
    "\0wry\\ip\0",
    "qetu\0o[\0",
    "\0cb.\0\0\0\0",
    "zvn,\0\0\0\0",
    "\0x m\0\0/\0",
    "_369\0:\0\0",
];

/// The keys that need Shift with another: the cursor keys to the left and up, which the PET's keyboard has no key for.
pub const WITH_SHIFT: [(&str, &str); 2] = [("ArrowLeft", "ArrowRight"), ("ArrowUp", "ArrowDown")];

pub fn matrix(business: bool) -> &'static Matrix {
    if business { &BUSINESS } else { &GRAPHICS }
}

pub fn place(business: bool, name: &str) -> Option<Place> {
    matrix(business).iter().enumerate().find_map(|(row, keys)| {
        keys.iter()
            .position(|k| !k.is_empty() && *k == name)
            .map(|bit| (row as u8, bit as u8))
    })
}

/// The left Shift key.
pub fn shift(business: bool) -> Place {
    if business { (6, 0) } else { (8, 0) }
}

/// What Shift makes of a character: on the business keyboard the pairs of an ASCII typewriter, on the graphics keyboard only letters
/// (the other keys type graphics).
fn shifted(business: bool, c: char) -> Option<char> {
    match c {
        'a'..='z' => Some(c.to_ascii_uppercase()),
        '1'..='9' | ',' | '-' | '.' | '/' | ':' | ';' if business => {
            char::from_u32(c as u32 ^ 0x10)
        }
        _ => None,
    }
}

/// Every character with its key and whether Shift is held.
pub fn typed(business: bool) -> Vec<(char, Place, bool)> {
    let rows = if business {
        &BUSINESS_CHARS
    } else {
        &GRAPHICS_CHARS
    };
    let mut plain = Vec::new();
    for (row, chars) in rows.iter().enumerate() {
        plain.extend(
            chars
                .chars()
                .enumerate()
                .filter(|c| c.1 != '\0')
                .map(|(bit, c)| (c, (row as u8, bit as u8), false)),
        );
    }
    let with_shift: Vec<_> = plain
        .iter()
        .filter_map(|(c, p, _)| shifted(business, *c).map(|s| (s, *p, true)))
        .collect();
    plain.extend(with_shift);
    plain
}
