//! Keys named after the character they type (`Char00E5`), for a machine whose national keyboard is read from its ROM or its
//! system disk: the host's symbolic layout presses them, and each becomes the machine's own keys, with the modifiers the
//! character needs and a dead key before it. The modifiers are shared with the host's own keys and go up only when nothing
//! holds them.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::MachineKeyInfo;

/// One key with the modifiers held around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke<K> {
    pub modifiers: Vec<K>,
    pub key: K,
}

/// How a character is typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed<K> {
    /// Pressed and let go first (an accent).
    pub dead: Option<Stroke<K>>,
    pub stroke: Stroke<K>,
}

#[derive(Clone, Debug)]
pub struct TypedKeys<K> {
    keys: BTreeMap<String, (char, Typed<K>)>,
    down: HashMap<String, Typed<K>>,
    /// The machine's modifiers by the host's name for them.
    modifiers: Vec<(&'static str, K)>,
    physical: HashSet<&'static str>,
    holders: Vec<(K, u32)>,
}

impl<K: Copy + PartialEq> TypedKeys<K> {
    /// From the characters the keyboard types, and the modifier keys by the name the host presses them with.
    #[must_use]
    pub fn new(typing: BTreeMap<char, Typed<K>>, modifiers: Vec<(&'static str, K)>) -> Self {
        let mut keys = BTreeMap::new();
        for (&c, typed) in &typing {
            // a letter has one key, named by its capital, which adds no Shift: the host's own Shift decides
            if c.is_ascii_uppercase() && typing.contains_key(&c.to_ascii_lowercase()) {
                continue;
            }
            let c = c.to_ascii_uppercase();
            keys.insert(format!("Char{:04X}", u32::from(c)), (c, typed.clone()));
        }
        Self {
            keys,
            down: HashMap::new(),
            modifiers,
            physical: HashSet::new(),
            holders: Vec::new(),
        }
    }

    /// For a keyboard whose only modifier is Shift: each character with its key and whether Shift is held.
    #[must_use]
    pub fn with_shift(typed: impl IntoIterator<Item = (char, K, bool)>, shift: K) -> Self {
        let strokes = typed.into_iter().map(|(c, key, shifted)| {
            let modifiers = if shifted { vec![shift] } else { Vec::new() };
            (
                c,
                Typed {
                    dead: None,
                    stroke: Stroke { modifiers, key },
                },
            )
        });
        Self::new(strokes.collect(), vec![("Shift", shift)])
    }

    /// The keys with the character each types: the answer to `GetKeyNames`.
    #[must_use]
    pub fn key_names(&self) -> Vec<MachineKeyInfo> {
        self.keys
            .iter()
            .map(|(name, (c, _))| MachineKeyInfo::new(name).with_chars(&c.to_string()))
            .collect()
    }

    fn hold(&mut self, key: K, emit: &mut dyn FnMut(K, bool)) {
        match self.holders.iter_mut().find(|h| h.0 == key) {
            Some(h) => h.1 += 1,
            None => {
                self.holders.push((key, 1));
                emit(key, true);
            }
        }
    }

    fn let_go(&mut self, key: K, emit: &mut dyn FnMut(K, bool)) {
        if let Some(at) = self.holders.iter().position(|h| h.0 == key) {
            self.holders[at].1 -= 1;
            if self.holders[at].1 == 0 {
                self.holders.swap_remove(at);
                emit(key, false);
            }
        }
    }

    /// A key from the host. `false`: it is none of these, the machine takes it as it is.
    pub fn key(&mut self, name: &str, pressed: bool, emit: &mut dyn FnMut(K, bool)) -> bool {
        if let Some(&(modifier, key)) = self
            .modifiers
            .iter()
            .find(|(m, _)| m.eq_ignore_ascii_case(name))
        {
            if pressed && self.physical.insert(modifier) {
                self.hold(key, emit);
            } else if !pressed && self.physical.remove(modifier) {
                self.let_go(key, emit);
            }
            return true;
        }
        if !pressed {
            let Some(held) = self.down.remove(name) else {
                return self.keys.contains_key(name);
            };
            emit(held.stroke.key, false);
            for &m in &held.stroke.modifiers {
                self.let_go(m, emit);
            }
            return true;
        }
        let Some((_, typed)) = self.keys.get(name).cloned() else {
            return false;
        };
        if self.down.contains_key(name) {
            return true;
        }
        if let Some(dead) = &typed.dead {
            for &m in &dead.modifiers {
                self.hold(m, emit);
            }
            emit(dead.key, true);
            emit(dead.key, false);
            for &m in &dead.modifiers {
                self.let_go(m, emit);
            }
        }
        for &m in &typed.stroke.modifiers {
            self.hold(m, emit);
        }
        emit(typed.stroke.key, true);
        self.down.insert(name.to_string(), typed);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyboard() -> TypedKeys<char> {
        let stroke = |modifiers: &str, key| Stroke {
            modifiers: modifiers.chars().collect(),
            key,
        };
        let plain = |modifiers, key| Typed {
            dead: None,
            stroke: stroke(modifiers, key),
        };
        let typing = [
            ('a', plain("", 'a')),
            ('A', plain("S", 'a')),
            ('/', plain("S", '7')),
            ('=', plain("S", '0')),
            (
                'é',
                Typed {
                    dead: Some(stroke("S", '´')),
                    stroke: stroke("", 'e'),
                },
            ),
        ];
        TypedKeys::new(typing.into_iter().collect(), vec![("ShiftLeft", 'S')])
    }

    /// What reaches the machine for `+Name` / `-Name` events: a key is in upper case going down.
    fn sent(events: &[&str]) -> String {
        let (mut k, mut out) = (keyboard(), String::new());
        for e in events {
            let known = k.key(&e[1..], e.starts_with('+'), &mut |key, down| {
                out.push(if down { '+' } else { '-' });
                out.push(key);
            });
            assert!(known, "{e}");
        }
        out
    }

    #[test]
    fn a_character_presses_its_key_with_what_it_needs() {
        assert_eq!(sent(&["+Char0041", "-Char0041"]), "+a-a");
        assert_eq!(sent(&["+Char002F", "-Char002F"]), "+S+7-7-S");
        assert_eq!(sent(&["+Char00E9", "-Char00E9"]), "+S+´-´-S+e-e");
        let mut k = keyboard();
        assert!(!k.key("Enter", true, &mut |_, _| panic!()));
        assert_eq!(k.key_names().len(), 4, "a letter has one key");
    }

    #[test]
    fn shift_goes_up_when_nothing_holds_it() {
        let both = ["+Char002F", "+Char003D", "-Char002F", "-Char003D"];
        assert_eq!(sent(&both), "+S+7+0-7-0-S");
        let host = ["+ShiftLeft", "+Char002F", "-Char002F", "-ShiftLeft"];
        assert_eq!(sent(&host), "+S+7-7-S");
        let host_first = ["+ShiftLeft", "+Char002F", "-ShiftLeft", "-Char002F"];
        assert_eq!(sent(&host_first), "+S+7-7-S");
    }
}
