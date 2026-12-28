//! The keys named after the character they type (`Char00E5`), which the host presses in the symbolic layout: each becomes
//! the scancodes that make the character on the loaded ROM, with Shift, Alternate or a dead key as needed. Shift and
//! Alternate are shared with the host's own keys, so they go up only when nothing holds them.

use std::collections::{BTreeMap, HashMap, HashSet};

use adapter_api::MachineKeyInfo;

use crate::keytables::{Stroke, Typed};

/// The modifiers shared with the host's keys, by the ST's key name.
const SHIFT: &str = "ShiftLeft";
const ALT: &str = "AltLeft";

/// Sends one of the ST's keys down or up, by its name in `ikbd::SCANCODES`.
pub type Emit<'a> = &'a mut dyn FnMut(&str, bool) -> Result<(), String>;

/// The virtual keys of one machine and what holds the shared modifiers.
#[derive(Debug, Default)]
pub struct Keyboard {
    keys: BTreeMap<String, (char, Typed)>,
    /// The virtual keys now held, with what they hold.
    down: HashMap<String, Typed>,
    /// Holders of each modifier: the host's own key counts as one.
    holders: HashMap<&'static str, u32>,
    physical: HashSet<&'static str>,
}

fn name_of(c: char) -> String {
    format!("Char{:04X}", u32::from(c))
}

fn modifiers(stroke: Stroke) -> impl Iterator<Item = &'static str> {
    [stroke.shift.then_some(SHIFT), stroke.alt.then_some(ALT)]
        .into_iter()
        .flatten()
}

fn key_of(scancode: u8) -> Result<&'static str, String> {
    atari_st::ikbd::SCANCODES
        .iter()
        .find(|(_, code)| *code == scancode)
        .map(|(name, _)| *name)
        .ok_or_else(|| format!("no ST key has scancode {scancode:#04x}"))
}

impl Keyboard {
    #[must_use]
    pub fn new(typing: BTreeMap<char, Typed>) -> Keyboard {
        let mut keys = BTreeMap::new();
        for (&c, &typed) in &typing {
            // A letter has one key, named by its capital, which adds no Shift: the host's held Shift decides the case.
            if c.is_ascii_uppercase() {
                continue;
            }
            let c_named = if c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c
            };
            keys.insert(name_of(c_named), (c_named, typed));
        }
        Keyboard {
            keys,
            ..Keyboard::default()
        }
    }

    /// The virtual keys with the character each types, for the host's symbolic layout.
    #[must_use]
    pub fn key_names(&self) -> Vec<MachineKeyInfo> {
        self.keys
            .iter()
            .map(|(name, &(c, _))| MachineKeyInfo {
                chars: c.to_string(),
                ..MachineKeyInfo::new(name)
            })
            .collect()
    }

    fn hold(&mut self, modifier: &'static str, emit: Emit) -> Result<(), String> {
        let holders = self.holders.entry(modifier).or_default();
        *holders += 1;
        if *holders == 1 {
            emit(modifier, true)?;
        }
        Ok(())
    }

    fn release(&mut self, modifier: &'static str, emit: Emit) -> Result<(), String> {
        let holders = self.holders.entry(modifier).or_default();
        *holders = holders.saturating_sub(1);
        if *holders == 0 {
            emit(modifier, false)?;
        }
        Ok(())
    }

    /// A key from the host: a virtual one becomes its strokes, the two shared modifiers are counted, the rest pass.
    pub fn key(&mut self, name: &str, pressed: bool, emit: Emit) -> Result<(), String> {
        if let Some(&(_, typed)) = self.keys.get(name) {
            if pressed {
                if self.down.contains_key(name) {
                    return Ok(());
                }
                if let Some(dead) = typed.dead {
                    let key = key_of(dead.scancode)?;
                    for m in modifiers(dead) {
                        self.hold(m, emit)?;
                    }
                    emit(key, true)?;
                    emit(key, false)?;
                    for m in modifiers(dead) {
                        self.release(m, emit)?;
                    }
                }
                for m in modifiers(typed.stroke) {
                    self.hold(m, emit)?;
                }
                emit(key_of(typed.stroke.scancode)?, true)?;
                self.down.insert(name.to_string(), typed);
            } else if let Some(held) = self.down.remove(name) {
                emit(key_of(held.stroke.scancode)?, false)?;
                for m in modifiers(held.stroke) {
                    self.release(m, emit)?;
                }
            }
            return Ok(());
        }
        let Some(modifier) = [SHIFT, ALT]
            .into_iter()
            .find(|m| m.eq_ignore_ascii_case(name))
        else {
            return emit(name, pressed);
        };
        if pressed {
            if self.physical.insert(modifier) {
                self.hold(modifier, emit)?;
            }
            Ok(())
        } else if self.physical.remove(modifier) {
            self.release(modifier, emit)
        } else if self.holders.get(modifier).is_some_and(|&n| n > 0) {
            Ok(()) // a typed character still holds it
        } else {
            emit(modifier, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keytables::{Stroke, Typed};

    fn keyboard() -> Keyboard {
        let stroke = |scancode, shift, alt| Stroke {
            scancode,
            shift,
            alt,
        };
        let direct = |s| Typed {
            dead: None,
            stroke: s,
        };
        Keyboard::new(
            [
                ('a', direct(stroke(0x1E, false, false))),
                ('A', direct(stroke(0x1E, true, false))),
                ('/', direct(stroke(0x08, true, false))),
                ('"', direct(stroke(0x03, true, false))),
                (
                    'â',
                    Typed {
                        dead: Some(stroke(0x1A, false, false)),
                        stroke: stroke(0x1E, false, false),
                    },
                ),
            ]
            .into_iter()
            .collect(),
        )
    }

    /// What reaches the IKBD, as `+Name` / `-Name`.
    fn run(keyboard: &mut Keyboard, events: &[(&str, bool)]) -> Vec<String> {
        let mut sent = Vec::new();
        for &(name, pressed) in events {
            keyboard
                .key(name, pressed, &mut |key, down| {
                    sent.push(format!("{}{key}", if down { '+' } else { '-' }));
                    Ok(())
                })
                .unwrap();
        }
        sent
    }

    #[test]
    fn key_names_are_the_characters() {
        let names: Vec<(String, String)> = keyboard()
            .key_names()
            .into_iter()
            .map(|k| (k.name, k.chars))
            .collect();
        let pair = |n: &str, c: &str| (n.to_string(), c.to_string());
        // one entry per letter pair, a capital: the host then keeps a held Shift
        assert!(names.contains(&pair("Char0041", "A")), "{names:?}");
        assert!(!names.iter().any(|(n, _)| n == "Char0061"));
        assert!(names.contains(&pair("Char002F", "/")));
        assert!(names.contains(&pair("Char00E2", "â")));
    }

    #[test]
    fn a_shifted_virtual_key_holds_shift_around_the_key() {
        let sent = run(&mut keyboard(), &[("Char002F", true), ("Char002F", false)]);
        assert_eq!(sent, ["+ShiftLeft", "+Digit7", "-Digit7", "-ShiftLeft"]);
    }

    #[test]
    fn a_letter_key_adds_no_shift_of_its_own() {
        let sent = run(&mut keyboard(), &[("Char0041", true), ("Char0041", false)]);
        assert_eq!(sent, ["+KeyA", "-KeyA"]);
    }

    #[test]
    fn a_shared_modifier_goes_up_after_the_last_key() {
        for released in [["Char002F", "Char0022"], ["Char0022", "Char002F"]] {
            let mut k = keyboard();
            run(&mut k, &[("Char002F", true), ("Char0022", true)]);
            let first = run(&mut k, &[(released[0], false)]);
            assert!(!first.contains(&"-ShiftLeft".to_string()), "{first:?}");
            let second = run(&mut k, &[(released[1], false)]);
            assert_eq!(second.last().unwrap(), "-ShiftLeft");
        }
    }

    #[test]
    fn a_physical_shift_stays_down_after_a_virtual_key() {
        let mut k = keyboard();
        let sent = run(
            &mut k,
            &[
                ("ShiftLeft", true),
                ("Char002F", true),
                ("Char002F", false),
                ("ShiftLeft", false),
            ],
        );
        assert_eq!(sent, ["+ShiftLeft", "+Digit7", "-Digit7", "-ShiftLeft"]);
    }

    #[test]
    fn a_release_the_host_never_pressed_leaves_a_held_modifier_down() {
        let mut k = keyboard();
        let sent = run(&mut k, &[("Char002F", true), ("ShiftLeft", false)]);
        assert_eq!(sent, ["+ShiftLeft", "+Digit7"]);
    }

    #[test]
    fn a_dead_stroke_is_tapped_first() {
        let sent = run(&mut keyboard(), &[("Char00E2", true), ("Char00E2", false)]);
        assert_eq!(sent, ["+BracketLeft", "-BracketLeft", "+KeyA", "-KeyA"]);
    }

    #[test]
    fn a_repeated_press_is_sent_once_and_other_names_pass_through() {
        let sent = run(
            &mut keyboard(),
            &[("Char002F", true), ("Char002F", true), ("KeyQ", true)],
        );
        assert_eq!(sent, ["+ShiftLeft", "+Digit7", "+KeyQ"]);
    }
}
