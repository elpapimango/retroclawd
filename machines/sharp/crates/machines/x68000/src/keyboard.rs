//! The keyboard: a computer of its own that sends key codes at 2400 baud through the MFP, repeats a held key and takes
//! commands (facts K1-K4).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Every key: its code, its name for the host and the characters it types without and with SHIFT (`\0`: none).
pub const KEYS: &[(u8, &str, char, char)] = &[
    (0x01, "Escape", '\0', '\0'),
    (0x02, "1", '1', '!'),
    (0x03, "2", '2', '"'),
    (0x04, "3", '3', '#'),
    (0x05, "4", '4', '$'),
    (0x06, "5", '5', '%'),
    (0x07, "6", '6', '&'),
    (0x08, "7", '7', '\''),
    (0x09, "8", '8', '('),
    (0x0A, "9", '9', ')'),
    (0x0B, "0", '0', '\0'),
    (0x0C, "Minus", '-', '='),
    (0x0D, "Caret", '^', '~'),
    (0x0E, "Yen", '\\', '|'),
    (0x0F, "Backspace", '\0', '\0'),
    (0x10, "Tab", '\t', '\0'),
    (0x11, "Q", 'q', 'Q'),
    (0x12, "W", 'w', 'W'),
    (0x13, "E", 'e', 'E'),
    (0x14, "R", 'r', 'R'),
    (0x15, "T", 't', 'T'),
    (0x16, "Y", 'y', 'Y'),
    (0x17, "U", 'u', 'U'),
    (0x18, "I", 'i', 'I'),
    (0x19, "O", 'o', 'O'),
    (0x1A, "P", 'p', 'P'),
    (0x1B, "At", '@', '`'),
    (0x1C, "BracketLeft", '[', '{'),
    (0x1D, "Return", '\n', '\0'),
    (0x1E, "A", 'a', 'A'),
    (0x1F, "S", 's', 'S'),
    (0x20, "D", 'd', 'D'),
    (0x21, "F", 'f', 'F'),
    (0x22, "G", 'g', 'G'),
    (0x23, "H", 'h', 'H'),
    (0x24, "J", 'j', 'J'),
    (0x25, "K", 'k', 'K'),
    (0x26, "L", 'l', 'L'),
    (0x27, "Semicolon", ';', '+'),
    (0x28, "Colon", ':', '*'),
    (0x29, "BracketRight", ']', '}'),
    (0x2A, "Z", 'z', 'Z'),
    (0x2B, "X", 'x', 'X'),
    (0x2C, "C", 'c', 'C'),
    (0x2D, "V", 'v', 'V'),
    (0x2E, "B", 'b', 'B'),
    (0x2F, "N", 'n', 'N'),
    (0x30, "M", 'm', 'M'),
    (0x31, "Comma", ',', '<'),
    (0x32, "Period", '.', '>'),
    (0x33, "Slash", '/', '?'),
    (0x34, "Underscore", '\0', '_'),
    (0x35, "Space", ' ', '\0'),
    (0x36, "Home", '\0', '\0'),
    (0x37, "Delete", '\0', '\0'),
    (0x38, "RollUp", '\0', '\0'),
    (0x39, "RollDown", '\0', '\0'),
    (0x3A, "Undo", '\0', '\0'),
    (0x3B, "CursorLeft", '\0', '\0'),
    (0x3C, "CursorUp", '\0', '\0'),
    (0x3D, "CursorRight", '\0', '\0'),
    (0x3E, "CursorDown", '\0', '\0'),
    (0x3F, "KeypadClear", '\0', '\0'),
    (0x40, "KeypadDivide", '\0', '\0'),
    (0x41, "KeypadMultiply", '\0', '\0'),
    (0x42, "KeypadMinus", '\0', '\0'),
    (0x43, "Keypad7", '\0', '\0'),
    (0x44, "Keypad8", '\0', '\0'),
    (0x45, "Keypad9", '\0', '\0'),
    (0x46, "KeypadPlus", '\0', '\0'),
    (0x47, "Keypad4", '\0', '\0'),
    (0x48, "Keypad5", '\0', '\0'),
    (0x49, "Keypad6", '\0', '\0'),
    (0x4A, "KeypadEquals", '\0', '\0'),
    (0x4B, "Keypad1", '\0', '\0'),
    (0x4C, "Keypad2", '\0', '\0'),
    (0x4D, "Keypad3", '\0', '\0'),
    (0x4E, "KeypadEnter", '\0', '\0'),
    (0x4F, "Keypad0", '\0', '\0'),
    (0x50, "KeypadComma", '\0', '\0'),
    (0x51, "KeypadDecimal", '\0', '\0'),
    (0x52, "Symbol", '\0', '\0'),
    (0x53, "Register", '\0', '\0'),
    (0x54, "Help", '\0', '\0'),
    (0x55, "XF1", '\0', '\0'),
    (0x56, "XF2", '\0', '\0'),
    (0x57, "XF3", '\0', '\0'),
    (0x58, "XF4", '\0', '\0'),
    (0x59, "XF5", '\0', '\0'),
    (0x5A, "Kana", '\0', '\0'),
    (0x5B, "Romaji", '\0', '\0'),
    (0x5C, "CodeInput", '\0', '\0'),
    (0x5D, "Caps", '\0', '\0'),
    (0x5E, "Insert", '\0', '\0'),
    (0x5F, "Hiragana", '\0', '\0'),
    (0x60, "FullWidth", '\0', '\0'),
    (0x61, "Break", '\0', '\0'),
    (0x62, "Copy", '\0', '\0'),
    (0x63, "F1", '\0', '\0'),
    (0x64, "F2", '\0', '\0'),
    (0x65, "F3", '\0', '\0'),
    (0x66, "F4", '\0', '\0'),
    (0x67, "F5", '\0', '\0'),
    (0x68, "F6", '\0', '\0'),
    (0x69, "F7", '\0', '\0'),
    (0x6A, "F8", '\0', '\0'),
    (0x6B, "F9", '\0', '\0'),
    (0x6C, "F10", '\0', '\0'),
    (0x70, "Shift", '\0', '\0'),
    (0x71, "Control", '\0', '\0'),
    (0x72, "Opt1", '\0', '\0'),
    (0x73, "Opt2", '\0', '\0'),
];

/// The code of the key the host calls `name`.
#[must_use]
pub fn code(name: &str) -> Option<u8> {
    KEYS.iter().find(|k| k.1.eq_ignore_ascii_case(name)).map(|k| k.0)
}

/// The keys from SHIFT up do not repeat.
const FIRST_MODIFIER: u8 = 0x70;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keyboard {
    down: u128,
    queue: VecDeque<u8>,
    /// The key that repeats and the milliseconds to its next code.
    repeat: Option<(u8, u32)>,
    delay_ms: u32,
    rate_ms: u32,
    /// The lamps' command byte (a clear bit is a lit lamp).
    lamps: u8,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            down: 0,
            queue: VecDeque::new(),
            repeat: None,
            delay_ms: 500,
            rate_ms: 110,
            lamps: 0xFF,
        }
    }
}

impl Keyboard {
    pub fn key(&mut self, code: u8, down: bool) {
        let bit = 1u128 << (code & 0x7F);
        if (self.down & bit != 0) == down {
            return;
        }
        self.down ^= bit;
        if self.queue.len() < 64 {
            self.queue.push_back(code | if down { 0 } else { 0x80 });
        }
        if down && code < FIRST_MODIFIER {
            self.repeat = Some((code, self.delay_ms));
        } else if self.repeat.is_some_and(|r| r.0 == code) {
            self.repeat = None;
        }
    }

    /// A byte from the computer: repeat times and lamps; the rest is for a display's remote control.
    pub fn command(&mut self, v: u8) {
        match v {
            0x60..=0x6F => self.delay_ms = 200 + 100 * u32::from(v & 15),
            0x70..=0x7F => self.rate_ms = 30 + 5 * u32::from(v & 15) * u32::from(v & 15),
            0x80..=0xFF => self.lamps = v,
            _ => {}
        }
    }

    pub fn tick_ms(&mut self) {
        if let Some((code, left)) = &mut self.repeat {
            *left -= 1;
            if *left == 0 {
                *left = self.rate_ms;
                if self.queue.is_empty() {
                    self.queue.push_back(*code);
                }
            }
        }
    }

    /// The next byte for the computer.
    pub fn next(&mut self) -> Option<u8> {
        self.queue.pop_front()
    }

    #[must_use]
    pub fn lamps(&self) -> u8 {
        self.lamps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_key_repeats_after_the_delay_until_it_is_let_go() {
        let mut k = Keyboard::default();
        k.command(0x60);
        k.command(0x70);
        k.key(0x1E, true);
        k.key(0x1E, true);
        assert_eq!((k.next(), k.next()), (Some(0x1E), None));
        (0..199).for_each(|_| k.tick_ms());
        assert_eq!(k.next(), None);
        k.tick_ms();
        assert_eq!(k.next(), Some(0x1E));
        (0..30).for_each(|_| k.tick_ms());
        assert_eq!(k.next(), Some(0x1E));
        k.key(0x1E, false);
        assert_eq!(k.next(), Some(0x9E));
        (0..1000).for_each(|_| k.tick_ms());
        assert_eq!(k.next(), None);
    }

    #[test]
    fn codes_and_names_are_unique() {
        for (i, a) in KEYS.iter().enumerate() {
            assert!(KEYS[i + 1..].iter().all(|b| a.0 != b.0 && a.1 != b.1), "{}", a.1);
        }
        assert_eq!(code("opt.1"), None);
        assert_eq!(code("opt1"), Some(0x72));
    }
}
