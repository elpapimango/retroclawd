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
    /// The ROM has a second layout (Greek, Russian), which Alternate and left Shift together switch on and off.
    dual: bool,
    /// It is on, as far as the keys sent tell.
    second: bool,
    /// Which of the two shared modifiers the machine sees down.
    sent: HashSet<&'static str>,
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
    pub fn new(typing: BTreeMap<char, Typed>, dual: bool) -> Keyboard {
        let mut keys = BTreeMap::new();
        for (&c, &typed) in &typing {
            // A letter has one key, named by its capital, which adds no Shift: the host's held Shift decides the case.
            // Not where the capital is on another key (Turkish `i` and `I`): then each has its own.
            let shifted = |t: Typed| Typed {
                stroke: Stroke {
                    shift: true,
                    ..t.stroke
                },
                ..t
            };
            let paired = |lower: char, upper: char| match (typing.get(&lower), typing.get(&upper)) {
                (Some(&l), Some(&u)) => shifted(l) == u,
                _ => true,
            };
            let pair = paired(c.to_ascii_lowercase(), c.to_ascii_uppercase());
            if c.is_ascii_uppercase() && pair {
                continue;
            }
            let c_named = if c.is_ascii_lowercase() && pair {
                c.to_ascii_uppercase()
            } else {
                c
            };
            keys.insert(name_of(c_named), (c_named, typed));
        }
        Keyboard {
            keys,
            dual,
            ..Keyboard::default()
        }
    }

    /// The virtual keys with the character each types, for the host's symbolic layout.
    #[must_use]
    pub fn key_names(&self) -> Vec<MachineKeyInfo> {
        // a small letter with a key of its own goes first: the host takes a capital's key for both
        let (small, rest): (Vec<_>, Vec<_>) = self
            .keys
            .iter()
            .partition(|(_, (c, _))| c.is_ascii_lowercase());
        small
            .into_iter()
            .chain(rest)
            .map(|(name, &(c, _))| MachineKeyInfo {
                chars: c.to_string(),
                ..MachineKeyInfo::new(name)
            })
            .collect()
    }

    /// The machine starts again, in the first layout.
    pub fn reset(&mut self) {
        self.second = false;
    }

    fn send(&mut self, modifier: &'static str, down: bool, emit: Emit) -> Result<(), String> {
        if down {
            if self.sent.insert(modifier) && self.sent.len() == 2 {
                self.second = self.dual && !self.second;
            }
        } else {
            self.sent.remove(modifier);
        }
        emit(modifier, down)
    }

    /// Switches to the layout a character is in, with whatever modifiers are held out of the way.
    fn layout(&mut self, second: bool, emit: Emit) -> Result<(), String> {
        if !self.dual || self.second == second {
            return Ok(());
        }
        let held: Vec<_> = [SHIFT, ALT]
            .into_iter()
            .filter(|m| self.sent.contains(m))
            .collect();
        for &m in &held {
            self.send(m, false, emit)?;
        }
        for (m, down) in [(ALT, true), (SHIFT, true), (SHIFT, false), (ALT, false)] {
            self.send(m, down, emit)?;
        }
        for &m in &held {
            self.send(m, true, emit)?;
        }
        Ok(())
    }

    fn hold(&mut self, modifier: &'static str, emit: Emit) -> Result<(), String> {
        let holders = self.holders.entry(modifier).or_default();
        *holders += 1;
        if *holders == 1 {
            self.send(modifier, true, emit)?;
        }
        Ok(())
    }

    fn release(&mut self, modifier: &'static str, emit: Emit) -> Result<(), String> {
        let holders = self.holders.entry(modifier).or_default();
        *holders = holders.saturating_sub(1);
        if *holders == 0 {
            self.send(modifier, false, emit)?;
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
                self.layout(typed.second, emit)?;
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
            self.send(modifier, false, emit)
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
            second: false,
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
                        second: false,
                    },
                ),
                (
                    'α',
                    Typed {
                        second: true,
                        ..direct(stroke(0x1E, false, false))
                    },
                ),
            ]
            .into_iter()
            .collect(),
            true,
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
    fn a_letter_whose_capital_is_on_another_key_has_two_keys() {
        let key = |scancode, shift| Typed {
            dead: None,
            stroke: Stroke {
                scancode,
                shift,
                alt: false,
            },
            second: false,
        };
        // Turkish: dotless i on the I key, i two keys right of L
        let typing = [('i', key(0x28, false)), ('I', key(0x17, true))];
        let mut k = Keyboard::new(typing.into_iter().collect(), false);
        let chars: Vec<String> = k.key_names().into_iter().map(|k| k.chars).collect();
        assert_eq!(chars, ["i", "I"]);
        let sent = run(&mut k, &[("Char0069", true), ("Char0069", false)]);
        assert_eq!(sent, ["+Quote", "-Quote"]);
        let sent = run(&mut k, &[("Char0049", true), ("Char0049", false)]);
        assert_eq!(sent, ["+ShiftLeft", "+KeyI", "-KeyI", "-ShiftLeft"]);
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
    fn a_character_of_the_other_layout_switches_to_it_and_back() {
        let mut k = keyboard();
        let tap = |k: &mut _, name| run(k, &[(name, true), (name, false)]);
        let switch = ["+AltLeft", "+ShiftLeft", "-ShiftLeft", "-AltLeft"];
        let key = ["+KeyA", "-KeyA"];
        assert_eq!(tap(&mut k, "Char03B1"), [&switch[..], &key].concat());
        assert_eq!(tap(&mut k, "Char03B1"), key, "it is on already");
        assert_eq!(tap(&mut k, "Char0041"), [&switch[..], &key].concat());
        // the user's own Alternate + Shift switches as well
        run(&mut k, &[("ShiftLeft", true), ("AltLeft", true)]);
        run(&mut k, &[("AltLeft", false), ("ShiftLeft", false)]);
        assert_eq!(tap(&mut k, "Char03B1"), key);
        k.reset();
        assert_eq!(tap(&mut k, "Char0041"), key);
        // a held Shift is let go for the switch and comes back
        run(&mut k, &[("ShiftLeft", true)]);
        let sent = run(&mut k, &[("Char03B1", true)]);
        assert_eq!(
            sent,
            [&["-ShiftLeft"], &switch[..], &["+ShiftLeft", "+KeyA"]].concat()
        );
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
