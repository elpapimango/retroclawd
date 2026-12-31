//! `retroclawd.example.toml` is written from the code: every setting with its built-in default, every linked machine's options,
//! keys and pad buttons, all sorted. A test fails when the file is out of date; `RC_UPDATE_EXAMPLE=1 cargo test -p retroclawd
//! the_example_configuration` rewrites it. A new machine, option, hotkey or control appears there without editing this file;
//! only a value that is not a default (a ROM path, say) goes into [`TEMPLATE`].
//!
//! It describes the player: the `debug` build adds debugging options, so the test is not built there.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use adapter_api::{DebugValue, MachineOptionInfo, MachineOptionKind, MachineProfile};

use super::hotkeys::{ACTIONS, Chord, Hotkeys, parse_chord};
use super::keys::{KeyBindings, KeyNames};
use super::pad_layouts::{bindings, key_bindings, machine_tests::keyboard};
use super::pads::{DEFAULT_DEADZONE, PadBindings, PadButton};
use super::paste::DEFAULT_PASTE_DELAY_MS;

const EXAMPLE: &str = "../../retroclawd.example.toml";

/// Values the template sets that are not the code's defaults: (section, key, TOML value). Paths are from the repository root.
const TEMPLATE: &[(&str, &str, &str)] = &[
    ("default", "max_fps", "60"),
    ("default", "scanline_intensity", "0.8"),
    ("default", "shader", "\"crt-potato\""),
    ("default", "vsync", "false"),
    (
        "machines.amstrad-cpc464",
        "rom",
        "\"machines/amstrad/roms/cpc/cpc464.rom\"",
    ),
    (
        "machines.amstrad-cpc6128",
        "rom",
        "\"machines/amstrad/roms/cpc/cpc6128.rom\"",
    ),
    (
        "machines.amstrad-cpc664",
        "rom",
        "\"machines/amstrad/roms/cpc/cpc664.rom\"",
    ),
    (
        "machines.commodore-c64",
        "basic",
        "\"machines/commodore/roms/c64/basic-901226-01.bin\"",
    ),
    (
        "machines.commodore-c64",
        "char",
        "\"machines/commodore/roms/c64/chargen-901225-01.bin\"",
    ),
    (
        "machines.commodore-c64",
        "kernal",
        "\"machines/commodore/roms/c64/kernal-901227-03.bin\"",
    ),
    ("machines.commodore-c64.input", "keymap", "\"us-c64\""),
    (
        "machines.sinclair-zx-spectrum",
        "rom",
        "\"machines/sinclair/roms/zx-spectrum/spec48.rom\"",
    ),
    (
        "machines.sinclair-zx-spectrum-128",
        "scanline_intensity",
        "0.3",
    ),
    (
        "machines.sinclair-zx81",
        "rom",
        "\"machines/sinclair/roms/zx81/zx81.rom\"",
    ),
];

/// What leaving a setting out means, where the profile declares no default on purpose: a value in the file would not be the
/// same as none (a second setting says it too, or the path comes from the cartridge).
const UNSET: &[(&str, &str, &str)] = &[
    ("commodore-c128", "execution_mode", "accurate"),
    ("commodore-c128", "vic_accuracy", "as execution_mode says"),
    ("commodore-c64", "execution_mode", "accurate"),
    ("commodore-c64", "vic_accuracy", "as execution_mode says"),
    (
        "nintendo-game-boy",
        "sram",
        "a file in saves/ per cartridge",
    ),
    (
        "nintendo-game-boy-color",
        "sram",
        "a file in saves/ per cartridge",
    ),
    ("nintendo-nes", "sram", "a file in saves/ per cartridge"),
    ("nintendo-snes", "sram", "a file in saves/ per cartridge"),
    ("sega-32x", "sram_file", "a file in saves/ per cartridge"),
    ("sega-game-gear", "sram", "a file in saves/ per cartridge"),
    (
        "sega-genesis",
        "sram_file",
        "a file in saves/ per cartridge",
    ),
    (
        "sega-master-system",
        "sram",
        "a file in saves/ per cartridge",
    ),
];

/// What a section's settings mean, written under its header.
const NOTES: &[(&str, &str)] = &[
    (
        "input",
        r#"# The keyboard of this computer. keymap names a keyboard layout that ships with the program:
#   keymap = "us"        keymap = "uk"        keymap = "sv"        keymap = "no"        keymap = "da"
#   keymap = "de"        keymap = "fr"        keymap = "es"
#   keymap = "us-c64"    keymap = "us-amiga"  (the arrow keys are the joystick)
#   keymap = "my-keys.toml"                   your own file, next to this one
#   keymap = ["sv", "my-keys.toml"]           several; a later one wins
# Such a layout types, on the emulated computer, what your keycaps say. layout = "symbolic" does that without a keymap;
# layout = "positional" presses the machine key at the same place as yours.
"#,
    ),
    (
        "machines.arcade",
        r#"# One game can have its own settings, over the ones here. Name the section after the game as machines/arcade/games/*.toml
# does (the MAME set name). It is used when that game is found in the zip (a path or romm:<id>), and `rcd arcade --rom willow`
# takes the file the section names. Sections: [machines.arcade.<game>] and .hotkeys, .input, .keys, .pads.1. For example:
#   [machines.arcade.willow]
#   rom = "D:/roms/mame/willow.zip"
#   [machines.arcade.willow.keys]
#   KC_A = "Joy2Right"
"#,
    ),
    (
        "network",
        r#"# How downloads (RomM, firmware, URLs) reach the network; the same as --proxy.
#   proxy = "system"    HTTP_PROXY / HTTPS_PROXY / NO_PROXY when set, else the Windows or macOS proxy settings
#                       (a setup script, PAC, too)
#   proxy = "none"      connect directly
#   proxy = "http://proxy.example:8080"                  this proxy
#   proxy = "http://user:password@proxy.example:8080"    this proxy, with a sign-in (not NTLM or Negotiate)
"#,
    ),
    (
        "romm",
        r#"# firmware: where ROM / BIOS files you have not named come from; the same as --firmware. For all machines.
#   "off"     only the files you name, such as rom_kickstart = "roms/kick13.rom" in a machine's section
#   "auto"    the program finds them by checksum: its cache, your RomM server, and for some a public download.
#             A file you name still wins. A machine that needs no firmware is not affected.
# url, token: your RomM server (https://romm.app) and a read-only API token. ROMM_URL / ROMM_TOKEN in the
# environment win. A file on the server can also be named directly: rom_kickstart = "romm:fw/7".
"#,
    ),
];

const HEADER: &str = r#"# RetroClawd settings, with the built-in default of every setting.
#
# Copy to `retroclawd.toml`: it is read from the current directory, else from %APPDATA%\retroclawd (Windows),
# ~/Library/Application Support/retroclawd (macOS) or ~/.config/retroclawd (Linux); `--config <path>` names another file.
# Command-line flags win over the file. Relative paths start at the directory retroclawd is started in (keymap files: at this
# file's folder). Use forward slashes.
#
# This file is written by a test from the code, so edit your copy, not this one:
#   RC_UPDATE_EXAMPLE=1 cargo test -p retroclawd the_example_configuration
# A line that starts with `# name = ` is a setting with no default.
#
# A [machines.<id>...] section beats the general section of the same name. `retroclawd <id> --help-long` describes a machine's
# options, `--list-keys` its key and pad button names, `--list-hotkeys` the hotkeys.
"#;

fn value_text(value: &DebugValue) -> String {
    match value {
        DebugValue::Bool(v) => v.to_string(),
        DebugValue::U64(v) => v.to_string(),
        DebugValue::I64(v) => v.to_string(),
        DebugValue::Text(v) => format!("{v:?}"),
        DebugValue::Bytes(_) => panic!("an option cannot default to bytes"),
    }
}

fn hint(option: &MachineOptionInfo) -> String {
    match &option.kind {
        MachineOptionKind::Bool => "true | false".into(),
        MachineOptionKind::Int { min, max } => match (min, max) {
            (Some(min), Some(max)) => format!("{min} to {max}"),
            _ => "a number".into(),
        },
        MachineOptionKind::Text => "text".into(),
        MachineOptionKind::Enum { choices } => choices.join(" | "),
        MachineOptionKind::File => "a file".into(),
        MachineOptionKind::FileSet {
            min_index,
            max_index,
        } => format!("slot = file, slots {min_index} to {max_index}"),
    }
}

/// One section: its header, then `key = value` lines sorted by key. `unset` are the settings with no default.
fn section(
    out: &mut String,
    name: &str,
    settings: &[(String, String)],
    unset: &[(String, String)],
) {
    let mut lines: BTreeMap<String, String> = unset
        .iter()
        .map(|(key, hint)| (key.clone(), format!("# {key} =  # {hint}")))
        .collect();
    for (key, value) in settings {
        let value = value.clone();
        lines.insert(key.clone(), value);
    }
    for (_, key, value) in TEMPLATE.iter().filter(|(s, _, _)| *s == name) {
        lines.insert((*key).to_string(), (*value).to_string());
    }
    writeln!(out, "\n[{name}]").unwrap();
    for (_, note) in NOTES.iter().filter(|(section, _)| *section == name) {
        out.push_str(note);
    }
    if let Some(rest) = name.strip_prefix("machines.") {
        match rest.rsplit_once('.').map(|(_, kind)| kind) {
            Some("input") => out.push_str(
                "# Over [input], for this machine: keymap = \"sv\" (or uk, us, de, fr, es, no, da, or your own file),\n\
                 # layout = \"symbolic\" | \"positional\", paste_case, paste_delay_ms. See [input].\n",
            ),
            Some(kind @ ("hotkeys" | "keys")) if lines.is_empty() => {
                writeln!(out, "# Nothing here: [{kind}] applies. A line here overrides it for this machine.")
                    .unwrap();
            }
            _ => {}
        }
    }
    for (key, value) in lines {
        if value.starts_with('#') {
            writeln!(out, "{value}").unwrap();
        } else if key.contains('+') {
            writeln!(out, "{key:?} = {value}").unwrap();
        } else {
            writeln!(out, "{key} = {value}").unwrap();
        }
    }
}

fn set(key: &str, value: impl Into<String>) -> (String, String) {
    (key.to_string(), value.into())
}

fn general() -> String {
    let mut out = String::from(HEADER);
    section(
        &mut out,
        "default",
        &[
            set("bezel", "\"off\""),
            set("fullscreen", "false"),
            set("present_mode", "\"auto\""),
            set(
                "scanline_intensity",
                format!("{:?}", crate::DEFAULT_SCANLINE_INTENSITY),
            ),
            set("shader", "\"passthrough\""),
            set(
                "shader_intensity",
                format!("{:?}", crate::DEFAULT_SHADER_INTENSITY),
            ),
            set("vsync", "true"),
        ],
        &[
            set("max_fps", "a number; 60 when vsync is off"),
            set(
                "window_size",
                "WIDTHxHEIGHT; the largest 4:3 size that fits",
            ),
        ],
    );
    section(
        &mut out,
        "keys",
        &[],
        &[set(
            "KC_SCLN",
            "a host key or chord = a machine key, for every machine",
        )],
    );
    section(
        &mut out,
        "input",
        &[
            set("paste_case", "\"fold\""),
            set("paste_delay_ms", DEFAULT_PASTE_DELAY_MS.to_string()),
        ],
        &[
            set(
                "keymap",
                "keymap files; uk, us, de, fr, es, sv, no and da ship with the program",
            ),
            // set here, it would also beat the layout a keymap file asks for
            set(
                "layout",
                "positional | symbolic; positional, or what a keymap file says",
            ),
        ],
    );
    section(
        &mut out,
        "pads",
        &[set("deadzone", format!("{DEFAULT_DEADZONE:?}"))],
        &[],
    );
    let mut hotkeys: Vec<(String, String)> = ACTIONS
        .iter()
        .map(|info| {
            let chord = info.default.map_or_else(
                || "none".to_string(),
                |text| parse_chord(text).expect("a default chord parses").to_text(),
            );
            set(info.name, format!("{chord:?}"))
        })
        .collect();
    hotkeys.push(set("modifier", "\"none\""));
    section(&mut out, "hotkeys", &hotkeys, &[]);
    section(&mut out, "network", &[set("proxy", "\"system\"")], &[]);
    section(
        &mut out,
        "romm",
        &[set("firmware", "\"off\"")],
        &[
            set(
                "token",
                "text; or ROMM_TOKEN, and keep it out of shared files",
            ),
            set("url", "text; or ROMM_URL"),
        ],
    );
    out
}

fn machine(out: &mut String, profile: &MachineProfile) {
    let id = &profile.machine_id;
    let names = KeyNames {
        machine: profile.key_names.clone(),
        typing_ms: profile.typing_ms,
        ..KeyNames::default()
    };
    let name = format!("machines.{id}");
    let mut settings = Vec::new();
    let mut unset = Vec::new();
    for option in &profile.options {
        match &option.default {
            Some(value) => {
                let mut text = value_text(value);
                if let MachineOptionKind::Enum { .. } = option.kind {
                    write!(text, "  # {}", hint(option)).unwrap();
                }
                settings.push(set(&option.key, text));
            }
            None => {
                let mut text = hint(option);
                for (_, _, meaning) in UNSET.iter().filter(|(m, k, _)| m == id && *k == option.key)
                {
                    write!(text, "; left out: {meaning}").unwrap();
                }
                unset.push(set(&option.key, text));
            }
        }
    }
    section(out, &name, &settings, &unset);
    section(out, &format!("{name}.hotkeys"), &[], &[]);
    let paste: Vec<(String, String)> = profile
        .typing_ms
        .map(|ms| set("paste_delay_ms", ms.to_string()))
        .into_iter()
        .collect();
    section(out, &format!("{name}.input"), &paste, &[]);

    let shipped: Vec<String> = key_bindings(id, &names)
        .into_keys()
        .map(Chord::to_text)
        .collect();
    let keys: Vec<(String, String)> = keyboard(id, &names)
        .into_iter()
        .filter(|(host, key)| key.starts_with("Joy") || shipped.contains(host))
        .map(|(host, key)| (host, format!("{key:?}")))
        .collect();
    section(out, &format!("{name}.keys"), &keys, &[]);

    let pads = bindings(id, &names);
    let mut slots: Vec<u8> = pads.keys().map(|(slot, _)| *slot).collect();
    slots.sort_unstable();
    slots.dedup();
    for slot in slots {
        let buttons: Vec<(String, String)> = PadButton::ALL
            .iter()
            .filter_map(|button| {
                let keys = pads.get(&(slot, *button))?;
                let value = match keys.as_slice() {
                    [one] => format!("{one:?}"),
                    many => format!("{many:?}"),
                };
                Some(set(button.name(), value))
            })
            .collect();
        section(out, &format!("{name}.pads.{slot}"), &buttons, &[]);
    }
}

fn profiles() -> Vec<MachineProfile> {
    let mut profiles = crate::adapter_bridge::startup_report().unwrap().profiles;
    profiles.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
    profiles
}

fn generate() -> String {
    let mut out = general();
    for profile in profiles() {
        machine(&mut out, &profile);
    }
    out
}

#[test]
fn the_example_configuration_is_up_to_date() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(EXAMPLE);
    let want = generate();
    let text = std::fs::read_to_string(&path).unwrap().replace('\r', "");
    if text != want {
        assert!(
            std::env::var_os("RC_UPDATE_EXAMPLE").is_some(),
            "retroclawd.example.toml is out of date: run this test with RC_UPDATE_EXAMPLE=1"
        );
        std::fs::write(&path, want).unwrap();
    }
}

#[test]
fn the_example_configuration_changes_no_control_hotkey_or_typing_speed() {
    let config = app_config::parse(&generate()).unwrap();
    let empty = app_config::AppConfig::default();
    crate::validate_app_config(&config).unwrap();
    for profile in profiles() {
        let id = &profile.machine_id;
        let names = KeyNames {
            machine: profile.key_names.clone(),
            typing_ms: profile.typing_ms,
            ..KeyNames::default()
        };
        let resolve = |c: &app_config::AppConfig| {
            let hotkeys = Hotkeys::resolve(c, id).unwrap();
            KeyBindings::resolve(c, id, &names, &hotkeys, &[]).unwrap();
            (
                hotkeys.describe(),
                PadBindings::resolve(c, id, &names).unwrap().describe(),
                crate::resolve_paste_settings(c, id, profile.typing_ms)
                    .unwrap()
                    .1,
            )
        };
        assert_eq!(resolve(&config), resolve(&empty), "{id}");
        // a key line says what the host key does with no configuration (bound, or by its name)
        let unconfigured = keyboard(id, &names);
        for (host, key) in config.machines.get(id).into_iter().flat_map(|m| &m.keys) {
            assert_eq!(
                Some(key.as_slice()),
                unconfigured.get(host).map(std::slice::from_ref),
                "{id} {host}"
            );
        }
    }
}

/// `UNSET` names only options that exist and declare no default.
#[test]
fn every_unset_meaning_names_an_option_without_a_default() {
    let all = profiles();
    for (id, key, _) in UNSET {
        let option = all
            .iter()
            .find(|p| p.machine_id == *id)
            .and_then(|p| p.options.iter().find(|o| o.key == *key));
        assert!(option.is_some_and(|o| o.default.is_none()), "{id} {key}");
    }
}

/// `TEMPLATE` names only sections the file has, so a renamed machine or option does not leave a dead value.
#[test]
fn every_template_value_names_a_real_setting() {
    let all = profiles();
    for (section, key, _) in TEMPLATE {
        let Some(rest) = section.strip_prefix("machines.") else {
            continue;
        };
        if rest.contains('.') {
            continue;
        }
        let profile = all
            .iter()
            .find(|p| p.machine_id == rest)
            .unwrap_or_else(|| panic!("no machine {rest}"));
        assert!(
            *key == "scanline_intensity" || profile.options.iter().any(|o| o.key == *key),
            "{rest} has no option {key}"
        );
    }
}
