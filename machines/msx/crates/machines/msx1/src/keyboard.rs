//! The keyboard matrix of the international MSX: eleven rows of eight keys (fact KB1).

/// The keys by the host's name for the key in the same place, row by row from bit 0. An empty name is a key this keyboard has no
/// host key for.
pub const KEYS: [[&str; 8]; 11] = [
    [
        "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7",
    ],
    [
        "Digit8",
        "Digit9",
        "Minus",
        "Equal",
        "Backslash",
        "BracketLeft",
        "BracketRight",
        "Semicolon",
    ],
    [
        "Quote",
        "Backquote",
        "Comma",
        "Period",
        "Slash",
        "Dead",
        "KeyA",
        "KeyB",
    ],
    [
        "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ",
    ],
    [
        "KeyK", "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR",
    ],
    [
        "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
    ],
    [
        "Shift", "Ctrl", "Graph", "CapsLock", "Code", "F1", "F2", "F3",
    ],
    [
        "F4",
        "F5",
        "Escape",
        "Tab",
        "Stop",
        "Backspace",
        "Select",
        "Enter",
    ],
    [
        "Space",
        "Home",
        "Insert",
        "Delete",
        "ArrowLeft",
        "ArrowUp",
        "ArrowDown",
        "ArrowRight",
    ],
    [
        "NumpadMultiply",
        "NumpadAdd",
        "NumpadDivide",
        "Numpad0",
        "Numpad1",
        "Numpad2",
        "Numpad3",
        "Numpad4",
    ],
    [
        "Numpad5",
        "Numpad6",
        "Numpad7",
        "Numpad8",
        "Numpad9",
        "NumpadSubtract",
        "NumpadComma",
        "NumpadDecimal",
    ],
];

/// A place in the matrix: the row and the bit.
pub type Place = (u8, u8);

pub const SHIFT: Place = (6, 0);

pub fn place(name: &str) -> Option<Place> {
    KEYS.iter().enumerate().find_map(|(row, keys)| {
        keys.iter()
            .position(|k| *k == name)
            .map(|bit| (row as u8, bit as u8))
    })
}

/// The characters the first six rows type, alone and with Shift, in the order of the matrix. The letters are the same key either
/// way, and the dead key types nothing by itself (`\0`).
const PLAIN: &str = "0123456789-=\\[];'`,./\0abcdefghijklmnopqrstuvwxyz ";
const SHIFTED: &str = ")!@#$%^&*(_+|{}:\"~<>?\0ABCDEFGHIJKLMNOPQRSTUVWXYZ ";

/// Every character with its key and whether Shift is held.
pub fn typed() -> impl Iterator<Item = (char, Place, bool)> {
    let at = |i: usize| {
        if i == 48 {
            (8, 0)
        } else {
            ((i / 8) as u8, (i % 8) as u8)
        }
    };
    let plain = PLAIN
        .chars()
        .enumerate()
        .map(move |(i, c)| (c, at(i), false));
    let shifted = SHIFTED
        .chars()
        .enumerate()
        .filter(|(_, c)| *c != ' ')
        .map(move |(i, c)| (c, at(i), true));
    plain.chain(shifted).filter(|(c, ..)| *c != '\0')
}
