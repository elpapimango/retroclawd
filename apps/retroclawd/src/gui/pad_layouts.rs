//! The layouts that ship with the program (`assets/controllers/layouts.toml`): which machine key each pad button presses, per
//! machine, and the host keys for machine keys no PC key names by itself. They are the bottom layer of `PadBindings::resolve`
//! and `KeyBindings::resolve`; `[pads]` / `[keys]` and their `[machines.<id>...]` tables in `retroclawd.toml` replace them one
//! binding at a time.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::hotkeys::{Chord, parse_chord};
use super::keys::KeyNames;
use super::pads::{MAX_PADS, PadButton};

const SHIPPED: &str = include_str!("../../../../assets/controllers/layouts.toml");

#[derive(Deserialize)]
struct Layouts {
    layout: Vec<Layout>,
    keyboard: Vec<Keyboard>,
}

/// Host key or chord -> machine key, for the machines listed.
#[derive(Deserialize)]
struct Keyboard {
    machines: Vec<String>,
    keys: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Layout {
    /// Machine ids; `"*"` is every machine without a layout of its own.
    machines: Vec<String>,
    buttons: BTreeMap<String, OneOrMany>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn keys(&self) -> Vec<&str> {
        match self {
            OneOrMany::One(key) => vec![key.as_str()],
            OneOrMany::Many(keys) => keys.iter().map(String::as_str).collect(),
        }
    }
}

fn parse(text: &str) -> Result<Layouts, String> {
    toml::from_str(text).map_err(|e| format!("controllers/layouts.toml: {e}"))
}

/// The shipped layout of `machine`: its own entry, else the `"*"` one. Keys the machine does not have are left out of a
/// binding (and a binding left with none is not made), so a layout can name more than a machine offers.
pub(super) fn bindings(machine: &str, names: &KeyNames) -> HashMap<(u8, PadButton), Vec<String>> {
    let layouts = parse(SHIPPED).expect("the shipped pad layouts are valid (tested)");
    let find = |wanted: &str| {
        layouts
            .layout
            .iter()
            .find(|l| l.machines.iter().any(|m| m == wanted))
    };
    let mut map = HashMap::new();
    let Some(layout) = find(machine).or_else(|| find("*")) else {
        return map;
    };
    for slot in 1..=MAX_PADS {
        for (button_text, targets) in &layout.buttons {
            let Some(button) = PadButton::parse(button_text) else {
                continue;
            };
            let keys: Vec<String> = targets
                .keys()
                .into_iter()
                .filter_map(|template| {
                    let wanted = template.replace("{n}", &slot.to_string());
                    names
                        .machine
                        .iter()
                        .find(|info| info.name == wanted)
                        .map(|info| info.name.clone())
                })
                .collect();
            if !keys.is_empty() {
                map.insert((slot, button), keys);
            }
        }
    }
    map
}

/// The shipped key bindings of `machine`. A key it does not have (or does not report) gets none.
pub(super) fn key_bindings(machine: &str, names: &KeyNames) -> HashMap<Chord, Vec<String>> {
    let layouts = parse(SHIPPED).expect("the shipped layouts are valid (tested)");
    layouts
        .keyboard
        .iter()
        .filter(|k| k.machines.iter().any(|m| m == machine))
        .flat_map(|k| &k.keys)
        .filter(|(_, key)| names.machine.iter().any(|info| info.name == **key))
        .map(|(host, key)| {
            let chord = parse_chord(host).expect("the shipped layouts are valid (tested)");
            (chord, vec![key.clone()])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> KeyNames {
        KeyNames {
            machine: adapter_api::key_infos(list.iter().copied()),
            ..KeyNames::default()
        }
    }

    #[test]
    fn the_shipped_file_parses_and_names_only_real_pad_buttons() {
        let layouts = parse(SHIPPED).unwrap();
        assert!(layouts.layout.iter().any(|l| l.machines == ["*"]));
        for layout in &layouts.layout {
            for button in layout.buttons.keys() {
                assert!(
                    PadButton::parse(button).is_some(),
                    "{:?}: unknown pad button {button}",
                    layout.machines
                );
            }
        }
        // a machine is in at most one layout
        let mut seen = std::collections::HashSet::new();
        for m in layouts.layout.iter().flat_map(|l| &l.machines) {
            assert!(seen.insert(m.clone()), "{m} has two layouts");
        }
        for host in layouts.keyboard.iter().flat_map(|k| k.keys.keys()) {
            parse_chord(host).unwrap();
        }
    }

    #[test]
    fn the_nes_and_snes_layouts_follow_the_pads_buttons() {
        let one = |s: &str| vec![s.to_string()];
        let n = names(&[
            "Joy1Up",
            "Joy1A",
            "Joy1B",
            "Joy1Select",
            "Joy1Start",
            "Joy2A",
        ]);
        let map = bindings("nintendo-nes", &n);
        assert_eq!(map[&(1, PadButton::South)], one("Joy1B"));
        assert_eq!(map[&(1, PadButton::East)], one("Joy1A"));
        assert_eq!(map[&(1, PadButton::Select)], one("Joy1Select"));
        assert_eq!(map[&(2, PadButton::East)], one("Joy2A"));
        let n = names(&[
            "Joy1A",
            "Joy1B",
            "Joy1X",
            "Joy1Y",
            "Joy1L",
            "Joy1R",
            "Joy1Start",
        ]);
        let map = bindings("nintendo-snes", &n);
        assert_eq!(map[&(1, PadButton::South)], one("Joy1B"));
        assert_eq!(map[&(1, PadButton::East)], one("Joy1A"));
        assert_eq!(map[&(1, PadButton::West)], one("Joy1Y"));
        assert_eq!(map[&(1, PadButton::North)], one("Joy1X"));
        assert_eq!(map[&(1, PadButton::L1)], one("Joy1L"));
        assert_eq!(map[&(1, PadButton::R1)], one("Joy1R"));
    }

    #[test]
    fn the_genesis_layout_puts_a_b_c_on_the_bottom_row_and_start_and_mode_on_the_centre_buttons() {
        let n = names(&[
            "Joy1Up",
            "Joy1A",
            "Joy1B",
            "Joy1C",
            "Joy1X",
            "Joy1Y",
            "Joy1Z",
            "Joy1Start",
            "Joy1Mode",
            "Joy2A",
            "Joy2Start",
        ]);
        let map = bindings("sega-genesis", &n);
        let one = |s: &str| vec![s.to_string()];
        assert_eq!(map[&(1, PadButton::West)], one("Joy1A"));
        assert_eq!(map[&(1, PadButton::South)], one("Joy1B"));
        assert_eq!(map[&(1, PadButton::East)], one("Joy1C"));
        assert_eq!(map[&(1, PadButton::L1)], one("Joy1X"));
        assert_eq!(map[&(1, PadButton::North)], one("Joy1Y"));
        assert_eq!(map[&(1, PadButton::R1)], one("Joy1Z"));
        assert_eq!(map[&(1, PadButton::Start)], one("Joy1Start"));
        assert_eq!(map[&(1, PadButton::Select)], one("Joy1Mode"));
        assert_eq!(map[&(2, PadButton::West)], one("Joy2A"));
        assert_eq!(map[&(1, PadButton::StickUp)], one("Joy1Up"));
        assert!(
            !map.contains_key(&(2, PadButton::Up)),
            "pad 2 has no Up key here"
        );
        assert_eq!(
            bindings("sega-cd", &n),
            map,
            "the Sega CD shares the Genesis layout"
        );
    }

    #[test]
    fn a_machine_without_its_own_layout_gets_one_fire_button_on_every_face_and_shoulder_button() {
        let n = names(&["Joy1Up", "Joy1Fire1"]);
        let map = bindings("commodore-c64", &n);
        for b in [
            PadButton::South,
            PadButton::East,
            PadButton::West,
            PadButton::North,
            PadButton::L1,
            PadButton::R2,
        ] {
            assert_eq!(map[&(1, b)], vec!["Joy1Fire1".to_string()], "{b:?}");
        }
        assert!(bindings("commodore-c64", &KeyNames::default()).is_empty());
    }

    #[test]
    fn the_atari_ste_pad_buttons_and_the_cpc_fire_buttons_are_spread_over_the_face_buttons() {
        let ste = names(&[
            "Joy1Fire1",
            "Joy1PadA",
            "Joy1PadB",
            "Joy1PadC",
            "Joy1PadOption",
            "Joy1PadPause",
        ]);
        let map = bindings("atari-ste", &ste);
        assert_eq!(map[&(1, PadButton::South)], ["Joy1Fire1", "Joy1PadA"]);
        assert_eq!(map[&(1, PadButton::Start)], ["Joy1PadPause"]);
        // the plain ST has the generic layout
        assert_eq!(
            bindings("atari-st", &names(&["Joy1Fire1"]))[&(1, PadButton::West)],
            ["Joy1Fire1"]
        );
        let cpc = names(&["Joy1Fire1", "Joy1Fire2", "Joy1Fire3"]);
        let map = bindings("amstrad-cpc6128", &cpc);
        assert_eq!(
            (
                map[&(1, PadButton::South)][0].as_str(),
                map[&(1, PadButton::East)][0].as_str(),
                map[&(1, PadButton::West)][0].as_str()
            ),
            ("Joy1Fire1", "Joy1Fire2", "Joy1Fire3")
        );
    }
}

/// Every linked machine against the shipped layouts: is each of its controls on a key or a pad button, and does
/// `retroclawd.example.toml` say which?
#[cfg(all(test, feature = "all-machines"))]
mod machine_tests {
    use std::collections::BTreeSet;
    use std::fmt::Write as _;

    use adapter_api::MachineKeyInfo;

    use super::super::hotkeys::{BINDABLE_KEYS, key_display_name};
    use super::*;

    const EXAMPLE: &str = "../../retroclawd.example.toml";
    const START: &str = "# --- controls of every machine";
    const END: &str = "# --- end of the controls";

    /// Controls no default reaches, and why that is right: (machine id prefix, key name prefix, reason).
    const NOT_BOUND: &[(&str, &str, &str)] = &[
        ("sinclair-zx-spectrum", "CapsShift", "second name of Shift"),
        ("sinclair-zx-spectrum", "shift", "second name of Shift"),
        ("sinclair-zx-spectrum", "Sym", "second names of right Shift"),
        ("sinclair-zx-spectrum", "LessEqual", "right Shift and Q"),
        ("sinclair-zx-spectrum", "NotEqual", "right Shift and W"),
        ("sinclair-zx-spectrum", "GreaterEqual", "right Shift and E"),
        ("sega-", "Joy1Fire", "second names of A, B and C"),
        ("sega-", "Joy2Fire", "second names of A, B and C"),
        ("sega-", "Joy3Fire", "second names of A, B and C"),
        ("sega-", "Joy4Fire", "second names of A, B and C"),
        ("commodore-c", "RunStop", "second name of Escape"),
        ("commodore-c", "Commodore", "second name of Alt"),
        (
            "commodore-c",
            "RightShift",
            "the PC's right Shift is a Shift",
        ),
        (
            "atari-5200",
            "Joy2Key",
            "keypad 4-9 of the second to fourth controllers: a pad has no more buttons",
        ),
        (
            "atari-5200",
            "Joy3Key",
            "keypad 4-9 of the second to fourth controllers: a pad has no more buttons",
        ),
        (
            "atari-5200",
            "Joy4Key",
            "keypad 4-9 of the second to fourth controllers: a pad has no more buttons",
        ),
        ("commodore-c128", "CursorRight", "the arrow keys"),
        ("commodore-c128", "CursorDown", "the arrow keys"),
        ("commodore-c128", "Esc", "second name of Backquote"),
        ("commodore-c128", "Help", "second name of Page Up"),
        ("commodore-c128", "LineFeed", "second name of Page Down"),
        ("commodore-c128", "NoScroll", "second name of Scroll Lock"),
        ("commodore-c64", "Paddle", "the host mouse, option `mouse`"),
        ("amstrad-cpc464", "AnalogJoy", "only a Plus has the port"),
        ("amstrad-cpc664", "AnalogJoy", "only a Plus has the port"),
        ("amstrad-cpc6128", "AnalogJoy", "only a Plus has the port"),
        ("amstrad", "F0", "second name of Numpad0"),
        ("amstrad", "FDot", "second name of NumpadDecimal"),
    ];

    fn machines() -> Vec<(String, KeyNames)> {
        crate::adapter_bridge::startup_report()
            .unwrap()
            .profiles
            .into_iter()
            .map(|p| {
                let names = KeyNames {
                    machine: p.key_names,
                    ..KeyNames::default()
                };
                (p.machine_id, names)
            })
            .collect()
    }

    /// The machine key a host key presses with no binding: the first one that answers to its name, as in the adapters.
    fn by_name<'a>(names: &'a KeyNames, host: &str) -> Option<&'a MachineKeyInfo> {
        names.machine.iter().find(|info| info.matches(host))
    }

    /// Host key (as config text) -> machine key, for everything the keyboard does without configuration.
    fn keyboard(machine: &str, names: &KeyNames) -> BTreeMap<String, String> {
        let mut map: BTreeMap<String, String> = BINDABLE_KEYS
            .iter()
            .filter_map(|&key| {
                let info = by_name(names, &format!("{key:?}"))?;
                Some((key_display_name(key), info.name.clone()))
            })
            .collect();
        for (chord, keys) in key_bindings(machine, names) {
            map.insert(chord.to_text(), keys[0].clone());
        }
        map
    }

    #[test]
    fn every_control_of_every_machine_is_reachable() {
        let mut missing = Vec::new();
        for (id, names) in machines() {
            let mut reached: BTreeSet<String> = keyboard(&id, &names).into_values().collect();
            reached.extend(bindings(&id, &names).into_values().flatten());
            for info in &names.machine {
                // a key that types a character is reached by typing it (`--layout symbolic`, a keymap)
                let excused = !info.chars.is_empty()
                    || NOT_BOUND
                        .iter()
                        .any(|(m, k, _)| id.starts_with(m) && info.name.starts_with(k));
                if !reached.contains(&info.name) && !excused {
                    missing.push(format!("{id}: {}", info.name));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "no key or pad button presses these: add them to assets/controllers/layouts.toml:\n{}",
            missing.join("\n")
        );
    }

    /// A machine's own layout names only keys the machine has: a typing error would silently bind nothing.
    #[test]
    fn a_shipped_keyboard_names_only_keys_one_of_its_machines_has() {
        let all = machines();
        for k in parse(SHIPPED).unwrap().keyboard {
            for id in &k.machines {
                assert!(all.iter().any(|(m, _)| m == id), "no machine {id}");
            }
            for key in k.keys.values() {
                let known = all.iter().any(|(m, n)| {
                    k.machines.contains(m) && n.machine.iter().any(|i| i.name == *key)
                });
                assert!(known, "{:?} has no key {key}", k.machines);
            }
        }
    }

    fn toml_list(keys: &[String]) -> String {
        match keys {
            [one] => format!("{one:?}"),
            many => format!("{many:?}"),
        }
    }

    /// The part of the example file between START and END.
    fn controls() -> String {
        let mut out = String::new();
        for (id, names) in machines() {
            let shipped: BTreeSet<String> = key_bindings(&id, &names)
                .into_keys()
                .map(Chord::to_text)
                .collect();
            let keys: Vec<(String, String)> = keyboard(&id, &names)
                .into_iter()
                .filter(|(host, key)| key.starts_with("Joy") || shipped.contains(host))
                .collect();
            if !keys.is_empty() {
                writeln!(out, "\n# [machines.{id}.keys]").unwrap();
                for (host, key) in keys {
                    let host = if host.contains('+') {
                        format!("{host:?}")
                    } else {
                        host
                    };
                    writeln!(out, "# {host} = {key:?}").unwrap();
                }
            }
            let pads = bindings(&id, &names);
            let mut slots: Vec<u8> = pads.keys().map(|(slot, _)| *slot).collect();
            slots.sort_unstable();
            slots.dedup();
            if slots.is_empty() {
                continue;
            }
            writeln!(out, "\n# [machines.{id}.pads]").unwrap();
            for slot in slots {
                let list: Vec<String> = PadButton::ALL
                    .iter()
                    .filter_map(|b| {
                        let keys = pads.get(&(slot, *b))?;
                        Some(format!("{} = {}", b.name(), toml_list(keys)))
                    })
                    .collect();
                writeln!(out, "# {slot} = {{ {} }}", list.join(", ")).unwrap();
            }
        }
        out
    }

    #[test]
    fn the_example_configuration_lists_the_controls_of_every_machine() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(EXAMPLE);
        let text = std::fs::read_to_string(&path).unwrap().replace('\r', "");
        let start = text.find(START).expect("the start line");
        let start = start + text[start..].find("\n\n").expect("an empty line") + 1;
        let end = text.find(END).expect("the end line");
        let want = controls() + "\n";
        if text[start..end] != want {
            if std::env::var_os("RC_UPDATE_EXAMPLE").is_some() {
                std::fs::write(&path, format!("{}{want}{}", &text[..start], &text[end..])).unwrap();
                return;
            }
            panic!(
                "retroclawd.example.toml does not list the controls as they are: run this test with RC_UPDATE_EXAMPLE=1"
            );
        }
        // with the comment marks off it is a configuration that changes nothing
        let active: String = want
            .lines()
            .map(|l| format!("{}\n", l.trim_start_matches("# ")))
            .collect();
        let config = app_config::parse(&active).unwrap();
        let hotkeys =
            super::super::hotkeys::Hotkeys::resolve(&app_config::AppConfig::default(), "x")
                .unwrap();
        for (id, names) in machines() {
            super::super::keys::KeyBindings::resolve(&config, &id, &names, &hotkeys, &[]).unwrap();
            let resolve = |c| super::super::pads::PadBindings::resolve(c, &id, &names).unwrap();
            assert_eq!(
                resolve(&config).describe(),
                resolve(&app_config::AppConfig::default()).describe(),
                "{id}"
            );
        }
    }
}
