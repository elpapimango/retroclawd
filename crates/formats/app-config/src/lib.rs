//! Parses retroclawd's persistent settings `.toml` (auto-loaded from
//! `retroclawd.toml` or selected with `--config`). Settings include shader,
//! window size, fullscreen/vsync/max-fps, each machine's own adapter options
//! (flat in its `[machines.<id>]` section), host-key-to-machine-key bindings
//! (`[keys]`), emulator hotkeys (`[hotkeys]`) and gamepad bindings (`[pads]`). The crate stays
//! machine-agnostic: machine ids and key names remain strings, while the app
//! resolves them against the real adapter key names.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;

use serde::Deserialize;

/// Machine ids that were renamed (old, new): saved settings, game configs and scripts that still use an old id keep
/// working. The new id wins when a file names both.
pub const RENAMED_MACHINES: &[(&str, &str)] = &[
    ("genesis", "sega-genesis"),
    ("segacd", "sega-cd"),
    ("zx81", "sinclair-zx81"),
    ("zx-spectrum", "sinclair-zx-spectrum"),
    ("zx-spectrum-128", "sinclair-zx-spectrum-128"),
    ("zx-spectrum-2a3", "sinclair-zx-spectrum-2a3"),
    ("cpc464", "amstrad-cpc464"),
    ("cpc664", "amstrad-cpc664"),
    ("cpc6128", "amstrad-cpc6128"),
    ("cpc464plus", "amstrad-cpc464plus"),
    ("cpc6128plus", "amstrad-cpc6128plus"),
    ("gx4000", "amstrad-gx4000"),
    ("c64", "commodore-c64"),
    ("c128", "commodore-c128"),
    ("vic20", "commodore-vic20"),
    ("pcengine", "nec-pc-engine"),
    ("pcengine-cd", "nec-pc-engine-cd"),
    ("neogeo", "snk-neo-geo"),
    ("nes", "nintendo-nes"),
    ("snes", "nintendo-snes"),
];

/// Short names (alias, id) that were never ids: what a person types instead of `sega-master-system`. They work wherever an id does.
pub const MACHINE_ALIASES: &[(&str, &str)] = &[
    ("megadrive", "sega-genesis"),
    ("md", "sega-genesis"),
    ("megacd", "sega-cd"),
    ("mega-cd", "sega-cd"),
    ("32x", "sega-32x"),
    ("sms", "sega-master-system"),
    ("mastersystem", "sega-master-system"),
    ("gg", "sega-game-gear"),
    ("gamegear", "sega-game-gear"),
    ("sg1000", "sega-sg-1000"),
    ("sg", "sega-sg-1000"),
    ("sc3000", "sega-sc-3000"),
    ("sc", "sega-sc-3000"),
    ("mvs", "snk-neo-geo-mvs"),
    ("spectrum", "sinclair-zx-spectrum"),
    ("spectrum128", "sinclair-zx-spectrum-128"),
    ("spectrum-2a3", "sinclair-zx-spectrum-2a3"),
    ("pce", "nec-pc-engine"),
    ("pce-cd", "nec-pc-engine-cd"),
    ("a500", "amiga-500"),
    ("a500plus", "amiga-500plus"),
    ("a1200", "amiga-1200"),
    ("cd32", "amiga-cd32"),
    ("x68000", "sharp-x68000"),
    ("x68k", "sharp-x68000"),
    ("x68030", "sharp-x68030"),
    ("st", "atari-st"),
    ("ste", "atari-ste"),
    ("megast", "atari-mega-st"),
    ("atari800", "atari-800"),
    ("atari800xl", "atari-800xl"),
    ("atari65xe", "atari-65xe"),
    ("atari130xe", "atari-130xe"),
    ("coleco", "colecovision"),
    ("gb", "nintendo-game-boy"),
    ("gameboy", "nintendo-game-boy"),
    ("gbc", "nintendo-game-boy-color"),
    ("pet", "commodore-pet"),
    ("cbm8032", "commodore-cbm-8032"),
];

/// The id a name stands for (any letter case): an old id, a short name, or the id itself when it is neither.
pub fn canonical_machine_id(id: &str) -> String {
    RENAMED_MACHINES
        .iter()
        .chain(MACHINE_ALIASES)
        .find(|(name, _)| name.eq_ignore_ascii_case(id))
        .map_or_else(|| id.to_string(), |(_, new)| (*new).to_string())
}

/// The other names of a machine id: its old ids, then its short names, in table order.
pub fn names_of(id: &str) -> Vec<&'static str> {
    RENAMED_MACHINES
        .iter()
        .chain(MACHINE_ALIASES)
        .filter(|(_, new)| *new == id)
        .map(|(name, _)| *name)
        .collect()
}

fn rename_machine_sections<T>(machines: &mut HashMap<String, T>) {
    for (old, new) in RENAMED_MACHINES.iter().chain(MACHINE_ALIASES) {
        if let Some(section) = machines.remove(*old) {
            machines.entry((*new).to_string()).or_insert(section);
        }
    }
}

#[derive(Debug, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    #[serde(default)]
    pub default: MachineSettings,
    #[serde(default)]
    pub machines: HashMap<String, MachineSettings>,
    /// `[keys]`: host key (or chord) -> machine key(s), for every machine;
    /// `[machines.<id>.keys]` overrides per machine. Values are checked
    /// against the selected machine's own key names by the app.
    #[serde(default)]
    pub keys: HashMap<String, OneOrMany>,
    /// The old `[keymap]` section, kept only so its presence is a clear error
    /// (`[keys]` replaced it) instead of "unknown field".
    #[serde(default)]
    pub keymap: Option<toml::Value>,
    /// Emulator hotkeys (reset, mute, pause, ...): `action = "chord"`.
    /// Per-machine overrides live under `[machines.<id>.hotkeys]`.
    #[serde(default)]
    pub hotkeys: HotkeysConfig,
    /// Gamepad bindings: `[pads]` (`deadzone` plus one `[pads.<slot>]`
    /// sub-table per pad, slot 1 = first connected pad); per-machine
    /// overrides live under `[machines.<id>.pads]`.
    #[serde(default)]
    pub pads: PadsConfig,
    /// Keyboard layout handling and keymap files: `[input]`; per-machine
    /// overrides under `[machines.<id>.input]`.
    #[serde(default)]
    pub input: InputConfig,
    /// `[romm]`: the RomM server `romm:<id>` sources and the `romm` verbs use.
    #[serde(default)]
    pub romm: RommConfig,
    /// `[network]`: how downloads reach the network.
    #[serde(default)]
    pub network: NetworkConfig,
}

/// `[romm]`. The `ROMM_URL` / `ROMM_TOKEN` environment variables beat both
/// keys; keep the token out of any file that is committed.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct RommConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    /// `"auto"`: fill ROM options nothing else names from the server's
    /// firmware, matched by SHA-1 (`--firmware`); `"off"` (the default).
    pub firmware: Option<String>,
}

/// `[network]`.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    /// `"system"` (the default), `"none"` or a proxy address (same as `--proxy`).
    pub proxy: Option<String>,
}

/// `[input]` or `[machines.<id>.input]`.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct InputConfig {
    /// `"positional"` (the default: a host key is the machine key at the same
    /// physical position) or `"symbolic"` (what the host key *types* picks the
    /// machine key, whatever the host layout is). Checked by the app.
    pub layout: Option<String>,
    /// Keymap files (see `KeymapFile`) layered under the inline `[keys]`.
    pub keymap: Option<OneOrMany>,
    /// How the paste hotkey types letters: `"fold"` (the default: every letter
    /// is the plain key, right for an uppercase C64 listing) or `"exact"`
    /// (a capital holds the machine's Shift). Checked by the app.
    pub paste_case: Option<String>,
    /// Milliseconds each pasted key stays pressed and stays released
    /// (default 60, i.e. three 50 Hz frames).
    pub paste_delay_ms: Option<u64>,
}

/// A standalone keymap file (`--keymap <path>` or `[input] keymap`): the same
/// `[keys]` / `[machines.<id>.keys]` bindings the config holds, plus an
/// optional layout, so a mapping can be shared or kept per keyboard.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct KeymapFile {
    /// Layout this map is written for (the config's own `layout` wins).
    pub layout: Option<String>,
    /// The country of this keyboard (`se`), for a machine with a `country` option: it then starts as that country's
    /// version.
    pub country: Option<String>,
    #[serde(default)]
    pub keys: HashMap<String, OneOrMany>,
    #[serde(default)]
    pub machines: HashMap<String, KeymapMachine>,
}

/// `[machines.<id>]` inside a keymap file.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct KeymapMachine {
    #[serde(default)]
    pub keys: HashMap<String, OneOrMany>,
}

/// Parses a keymap file's text. Unknown keys are an error, like everywhere
/// else in this crate.
pub fn parse_keymap(text: &str) -> Result<KeymapFile, toml::de::Error> {
    let mut file: KeymapFile = toml::from_str(text)?;
    rename_machine_sections(&mut file.machines);
    Ok(file)
}

/// One string or a list of strings: `reset = "f12"` or `reset = ["f12",
/// "ctrl+r"]` for hotkeys (several chords for one action), `f1 = ["caps_shift",
/// "1"]` for keys (several machine keys pressed together). The syntax inside
/// (`shift+f5`, `alt_right`, `none`) is parsed by the app, which owns the host
/// and machine key names -- this crate only keeps the strings.
#[derive(Debug, Deserialize, PartialEq, Clone)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    pub fn as_slice(&self) -> &[String] {
        match self {
            OneOrMany::One(chord) => std::slice::from_ref(chord),
            OneOrMany::Many(chords) => chords,
        }
    }
}

/// `[hotkeys]` or `[machines.<id>.hotkeys]`. `modifier` is the optional
/// hold-to-enable key (e.g. `"alt_right"`): when set, every hotkey fires
/// only while it is held, so the plain keys stay free for the machine. Every
/// other key is an action name (validated by the app against the real action
/// list, not by serde, so a typo reports the valid names).
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
pub struct HotkeysConfig {
    pub modifier: Option<String>,
    #[serde(flatten)]
    pub bindings: HashMap<String, OneOrMany>,
}

/// `[pads]` or `[machines.<id>.pads]`. `deadzone` (0..1, default 0.5) is how
/// far a stick must be pushed before it counts as a direction. Every other
/// key is a pad slot number (`[pads.1]`) holding `button = "machine key"`
/// pairs; slot numbers, button names and machine keys are validated by the
/// app, which knows the real names.
#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
pub struct PadsConfig {
    pub deadzone: Option<f32>,
    #[serde(flatten)]
    pub slots: HashMap<String, HashMap<String, OneOrMany>>,
}

#[derive(Debug, Deserialize, PartialEq, Default, Clone)]
pub struct MachineSettings {
    pub shader: Option<String>,
    pub shader_intensity: Option<f32>,
    pub scanline_intensity: Option<f32>,
    /// Superseded by `window_size` and the window-size ladder; still parsed so old files load, and ignored.
    pub window_scale_percent: Option<u32>,
    /// The window's size at start-up, `WIDTHxHEIGHT` (same as `--window-size`); without it the first of 1440x1080, 1280x960,
    /// 1024x768, 800x600, 640x480 that fits the monitor.
    pub window_size: Option<String>,
    /// A frame drawn over the window's edges: `off`, `default` or the path of a PNG with a transparent screen (same as `--bezel`).
    pub bezel: Option<String>,
    /// Open the GUI window borderless-fullscreen (same as `--fullscreen`).
    pub fullscreen: Option<bool>,
    /// `false` disables display VSync (same as `--no-vsync`).
    pub vsync: Option<bool>,
    /// Cap the GUI render/update rate (same as `--max-fps`).
    pub max_fps: Option<u32>,
    /// How frames reach the screen: `auto`, `fifo`, `mailbox` or `immediate` (same as `--present-mode`; wgpu front end).
    pub present_mode: Option<String>,
    /// `[machines.<id>.hotkeys]`: per-machine hotkey overrides.
    #[serde(default)]
    pub hotkeys: HotkeysConfig,
    /// `[machines.<id>.keys]`: per-machine key bindings, layered over `[keys]`.
    #[serde(default)]
    pub keys: HashMap<String, OneOrMany>,
    /// `[machines.<id>.pads]`: per-machine gamepad bindings, layered over `[pads]`.
    #[serde(default)]
    pub pads: PadsConfig,
    /// `[machines.<id>.input]`: per-machine layout / keymap files.
    #[serde(default)]
    pub input: InputConfig,
    /// Every other key in the section: machine-adapter-declared options.
    #[serde(flatten)]
    pub options: HashMap<String, toml::Value>,
}

/// Parses toml text into an `AppConfig`. Unknown keys are a hard error
/// (`deny_unknown_fields`) rather than silently ignored -- a typo'd key
/// should not look like a no-op, same stance `game_config::parse` takes.
pub fn parse(text: &str) -> Result<AppConfig, toml::de::Error> {
    let mut config: AppConfig = toml::from_str(text)?;
    rename_machine_sections(&mut config.machines);
    Ok(config)
}

/// A table inside `[machines.<machine>]` is the settings of one game, `[machines.arcade.willow]`, named as the game is. Takes
/// all of them out of the machine's options and lays the one for `game` over the machine's settings; returns that game's own
/// options, for the caller that needs to know which values came from it.
///
/// # Errors
/// When a game's table holds something a machine section cannot.
pub fn apply_game_section(
    config: &mut AppConfig,
    machine: &str,
    game: Option<&str>,
) -> Result<HashMap<String, toml::Value>, String> {
    let Some(base) = config.machines.get_mut(machine) else {
        return Ok(HashMap::new());
    };
    let names: Vec<String> = base
        .options
        .iter()
        .filter(|(_, value)| value.is_table())
        .map(|(name, _)| name.clone())
        .collect();
    let mut chosen = None;
    for name in names {
        let table = base.options.remove(&name).expect("just listed");
        // every game's table is read, so that a mistake shows whichever game runs
        let settings: MachineSettings = table
            .try_into()
            .map_err(|e| format!("[machines.{machine}.{name}]: {e}"))?;
        if game.is_some_and(|game| game.eq_ignore_ascii_case(&name)) {
            chosen = Some(settings);
        }
    }
    let Some(over) = chosen else {
        return Ok(HashMap::new());
    };
    let options = over.options.clone();
    base.overlay(over);
    Ok(options)
}

impl MachineSettings {
    /// `over`'s settings on top of these.
    fn overlay(&mut self, over: MachineSettings) {
        macro_rules! take {
            ($($field:ident).+) => {
                if over.$($field).+.is_some() {
                    self.$($field).+ = over.$($field).+;
                }
            };
        }
        take!(shader);
        take!(shader_intensity);
        take!(scanline_intensity);
        take!(window_scale_percent);
        take!(window_size);
        take!(bezel);
        take!(fullscreen);
        take!(vsync);
        take!(max_fps);
        take!(present_mode);
        take!(hotkeys.modifier);
        take!(pads.deadzone);
        take!(input.layout);
        take!(input.keymap);
        take!(input.paste_case);
        take!(input.paste_delay_ms);
        self.hotkeys.bindings.extend(over.hotkeys.bindings);
        self.keys.extend(over.keys);
        for (slot, buttons) in over.pads.slots {
            self.pads.slots.entry(slot).or_default().extend(buttons);
        }
        self.options.extend(over.options);
    }
}

/// The per-user folder `retroclawd.toml` is looked for in: `RETROCLAWD_CONFIG_DIR` when set, else `%APPDATA%\retroclawd`
/// (Windows), `~/Library/Application Support/retroclawd` (macOS), or `$XDG_CONFIG_HOME/retroclawd`, else
/// `~/.config/retroclawd`. `env` reads an environment variable and `os` is `std::env::consts::OS`.
#[must_use]
pub fn user_config_dir(env: impl Fn(&str) -> Option<OsString>, os: &str) -> Option<PathBuf> {
    let var = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("RETROCLAWD_CONFIG_DIR") {
        return Some(dir);
    }
    let base = match os {
        "windows" => var("APPDATA"),
        "macos" => var("HOME").map(|home| home.join("Library").join("Application Support")),
        // the XDG rule: a relative XDG_CONFIG_HOME is ignored
        _ => var("XDG_CONFIG_HOME")
            .filter(|dir| dir.has_root())
            .or_else(|| var("HOME").map(|home| home.join(".config"))),
    };
    base.map(|dir| dir.join("retroclawd"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renamed_machine_ids_map_to_the_new_ones() {
        assert_eq!(canonical_machine_id("genesis"), "sega-genesis");
        assert_eq!(canonical_machine_id("SegaCD"), "sega-cd");
        assert_eq!(canonical_machine_id("sega-cd"), "sega-cd");
        assert_eq!(canonical_machine_id("c64"), "commodore-c64");
        assert_eq!(canonical_machine_id("PCEngine-CD"), "nec-pc-engine-cd");
        assert_eq!(canonical_machine_id("atari-st"), "atari-st");
    }

    #[test]
    fn short_names_stand_for_the_ids() {
        assert_eq!(canonical_machine_id("sms"), "sega-master-system");
        assert_eq!(canonical_machine_id("GG"), "sega-game-gear");
        assert_eq!(canonical_machine_id("MegaDrive"), "sega-genesis");
        assert_eq!(canonical_machine_id("a1200"), "amiga-1200");
        assert_eq!(canonical_machine_id("sega-genesis"), "sega-genesis");
    }

    #[test]
    fn a_machine_lists_its_old_ids_then_its_short_names() {
        assert_eq!(names_of("sega-genesis"), ["genesis", "megadrive", "md"]);
        assert_eq!(names_of("snk-neo-geo"), ["neogeo"]);
        assert!(names_of("amstrad-cpc6128plus").contains(&"cpc6128plus"));
        assert!(names_of("no-such-machine").is_empty());
    }

    #[test]
    fn a_name_stands_for_one_machine_and_is_not_an_id() {
        let mut names: Vec<&str> = RENAMED_MACHINES
            .iter()
            .chain(MACHINE_ALIASES)
            .map(|(name, _)| *name)
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a name is given twice");
        for (_, id) in RENAMED_MACHINES.iter().chain(MACHINE_ALIASES) {
            assert!(!names.contains(id), "{id} is both an id and a name");
        }
    }

    #[test]
    fn settings_written_under_a_short_name_are_read_as_the_machine() {
        let mut sections: HashMap<String, u32> = HashMap::new();
        sections.insert("sms".to_string(), 1);
        rename_machine_sections(&mut sections);
        assert_eq!(sections.get("sega-master-system"), Some(&1));
        assert!(!sections.contains_key("sms"));
    }

    #[test]
    fn settings_saved_under_an_old_machine_id_load_under_the_new_one() {
        let config =
            parse("[machines.genesis]\nregion = \"pal\"\n[machines.c64]\nregion = \"ntsc\"\n")
                .unwrap();
        assert!(config.machines.contains_key("sega-genesis"));
        assert!(!config.machines.contains_key("genesis"));
        assert!(config.machines.contains_key("commodore-c64"));
        // a file that names both keeps the new section
        let both =
            parse("[machines.segacd]\nregion = \"pal\"\n[machines.sega-cd]\nregion = \"ntsc\"\n")
                .unwrap();
        assert_eq!(both.machines.len(), 1);
        assert_eq!(
            both.machines["sega-cd"],
            parse("[machines.sega-cd]\nregion = \"ntsc\"\n")
                .unwrap()
                .machines["sega-cd"]
        );
    }

    #[test]
    fn a_games_section_lies_over_its_machine() {
        let text = "[machines.arcade]\nshader = \"crt\"\ndips = \"a\"\n[machines.arcade.keys]\nKC_A = \"Up\"\nKC_B = \"Down\"\n\
                    [machines.arcade.willow]\ndips = \"b\"\n[machines.arcade.willow.keys]\nKC_A = \"Joy2Right\"\n";
        let mut config = parse(text).unwrap();
        let game = apply_game_section(&mut config, "arcade", Some("Willow")).unwrap();
        assert_eq!(game["dips"].as_str(), Some("b"));
        let arcade = &config.machines["arcade"];
        assert_eq!(arcade.options["dips"].as_str(), Some("b"));
        assert!(!arcade.options.contains_key("willow"));
        assert_eq!(arcade.shader.as_deref(), Some("crt"));
        assert_eq!(arcade.keys["KC_A"].as_slice(), ["Joy2Right"]);
        assert_eq!(arcade.keys["KC_B"].as_slice(), ["Down"]);

        // another game: the section is taken out and changes nothing
        let mut config = parse(text).unwrap();
        assert!(
            apply_game_section(&mut config, "arcade", Some("1942"))
                .unwrap()
                .is_empty()
        );
        let arcade = &config.machines["arcade"];
        assert_eq!(arcade.options.len(), 1);
        assert_eq!(arcade.keys["KC_A"].as_slice(), ["Up"]);

        let mut bad =
            parse("[machines.arcade.willow]\n[machines.arcade.willow.keys]\nKC_A = 1\n").unwrap();
        let error = apply_game_section(&mut bad, "arcade", None).unwrap_err();
        assert!(error.contains("[machines.arcade.willow]"), "{error}");
    }

    fn parses_default_section() {
        let config = parse(
            r#"
            [default]
            shader = "crt"
            shader_intensity = 0.6
            scanline_intensity = 0.3
            window_scale_percent = 60
            "#,
        )
        .unwrap();

        assert_eq!(
            config.default,
            MachineSettings {
                shader: Some("crt".to_string()),
                shader_intensity: Some(0.6),
                scanline_intensity: Some(0.3),
                window_scale_percent: Some(60),
                window_size: None,
                bezel: None,
                fullscreen: None,
                vsync: None,
                max_fps: None,
                present_mode: None,
                hotkeys: HotkeysConfig::default(),
                keys: HashMap::new(),
                pads: PadsConfig::default(),
                input: InputConfig::default(),
                options: HashMap::new(),
            }
        );
        assert!(config.machines.is_empty());
    }

    fn parses_per_machine_sections() {
        let config = parse(
            r#"
            [default]
            shader = "crt"

            [machines.sinclair-zx-spectrum]
            shader = "scanlines"

            [machines.commodore-c64]
            shader_intensity = 0.8
            "#,
        )
        .unwrap();

        assert_eq!(config.default.shader, Some("crt".to_string()));
        assert_eq!(
            config.machines.get("sinclair-zx-spectrum").unwrap().shader,
            Some("scanlines".to_string())
        );
        assert_eq!(
            config
                .machines
                .get("commodore-c64")
                .unwrap()
                .shader_intensity,
            Some(0.8)
        );
    }

    fn parses_window_and_frame_pacing_settings() {
        let config = parse(
            r#"
            [default]
            fullscreen = true
            vsync = false
            max_fps = 60
            present_mode = "immediate"
            "#,
        )
        .unwrap();
        assert_eq!(config.default.fullscreen, Some(true));
        assert_eq!(config.default.vsync, Some(false));
        assert_eq!(config.default.max_fps, Some(60));
        assert_eq!(config.default.present_mode.as_deref(), Some("immediate"));
        assert!(config.default.options.is_empty());
    }
    /// Merged (every check kept): `parses_default_section`, `parses_per_machine_sections`, `parses_window_and_frame_pacing_settings`.
    #[test]
    fn window_size_and_bezel_are_settings() {
        let config = parse(
            r#"
            [default]
            window_size = "1280x960"
            bezel = "default"

            [machines.commodore-c64]
            window_size = "800x600"
            bezel = "bezels/c64.png"
            "#,
        )
        .unwrap();
        assert_eq!(config.default.window_size.as_deref(), Some("1280x960"));
        assert_eq!(config.default.bezel.as_deref(), Some("default"));
        let c64 = config.machines.get("commodore-c64").unwrap();
        assert_eq!(c64.window_size.as_deref(), Some("800x600"));
        assert_eq!(c64.bezel.as_deref(), Some("bezels/c64.png"));
        assert!(!c64.options.contains_key("window_size"));
    }

    #[test]
    fn parses_host_settings() {
        parses_default_section();
        parses_per_machine_sections();
        parses_window_and_frame_pacing_settings();
    }

    #[test]
    fn machine_options_live_flat_beside_host_settings() {
        let config = parse(
            r#"
            [machines.amstrad-cpc6128]
            shader = "crt"
            ram_banks = 3
            tape_mode = "caprice"
            rom = "roms/cpc/cpc6128.rom"
            "#,
        )
        .unwrap();

        let machine = config.machines.get("amstrad-cpc6128").unwrap();
        assert_eq!(machine.shader, Some("crt".to_string()));
        let options = &machine.options;
        assert!(!options.contains_key("shader"));
        assert_eq!(options.get("ram_banks"), Some(&toml::Value::Integer(3)));
        assert_eq!(
            options.get("tape_mode"),
            Some(&toml::Value::String("caprice".to_string()))
        );
        assert_eq!(
            options.get("rom"),
            Some(&toml::Value::String("roms/cpc/cpc6128.rom".to_string()))
        );
    }

    fn parses_global_and_machine_hotkeys() {
        let config = parse(
            r#"
            [hotkeys]
            modifier = "alt_right"
            reset = "f12"
            mute = ["f9", "ctrl+m"]
            quit = "none"

            [machines.commodore-c64.hotkeys]
            reset = "ctrl+f12"
            "#,
        )
        .unwrap();
        assert_eq!(config.hotkeys.modifier.as_deref(), Some("alt_right"));
        assert_eq!(config.hotkeys.bindings["reset"].as_slice(), ["f12"]);
        assert_eq!(config.hotkeys.bindings["mute"].as_slice(), ["f9", "ctrl+m"]);
        assert!(!config.hotkeys.bindings.contains_key("modifier"));
        let c64 = &config.machines["commodore-c64"];
        assert_eq!(c64.hotkeys.bindings["reset"].as_slice(), ["ctrl+f12"]);
        // `hotkeys` is a typed field, not swallowed into the options map.
        assert!(!c64.options.contains_key("hotkeys"));
    }

    fn a_non_string_hotkey_value_is_rejected() {
        assert!(parse("[hotkeys]\nreset = 12").is_err());
    }

    fn parses_global_and_machine_key_bindings() {
        let config = parse(
            r#"
            [keys]
            semicolon = "colon"
            "shift+2" = ["caps_shift", "2"]
            backquote = "none"

            [machines.commodore-c64.keys]
            f2 = "f2"
            "#,
        )
        .unwrap();
        assert_eq!(config.keys["semicolon"].as_slice(), ["colon"]);
        assert_eq!(config.keys["shift+2"].as_slice(), ["caps_shift", "2"]);
        assert_eq!(config.keys["backquote"].as_slice(), ["none"]);
        let c64 = &config.machines["commodore-c64"];
        assert_eq!(c64.keys["f2"].as_slice(), ["f2"]);
        // `keys` is a typed field, not swallowed into the options map.
        assert!(!c64.options.contains_key("keys"));
    }

    #[test]
    fn the_old_keymap_section_still_parses_so_the_app_can_explain_the_change() {
        let config = parse("[keymap.default]\nleft = \"left\"").unwrap();
        assert!(config.keymap.is_some());
    }

    #[test]
    fn unknown_top_level_field_is_rejected() {
        assert!(parse(r#"defalut = {}"#).is_err());
    }

    #[test]
    fn a_nested_file_set_table_is_kept_as_an_option() {
        let config = parse(
            r#"
            [machines.amstrad-cpc6128.rom_slot]
            7 = "amsdos.rom"
            "#,
        )
        .unwrap();
        assert!(matches!(
            config.machines["amstrad-cpc6128"].options.get("rom_slot"),
            Some(toml::Value::Table(_))
        ));
    }

    fn wrongly_typed_host_setting_is_rejected() {
        assert!(parse("[default]\nmax_fps = \"fast\"").is_err());
        assert!(parse("[default]\nfullscreen = 1").is_err());
    }

    fn malformed_toml_is_rejected() {
        assert!(parse("default = ").is_err());
    }

    fn parses_global_and_machine_pads() {
        let config = parse(
            r#"
            [pads]
            deadzone = 0.4
            [pads.1]
            south = "Joy1Fire1"
            west = ["Joy1Fire1", "Joy1Up"]
            [machines.commodore-c64.pads.2]
            start = "none"
            "#,
        )
        .unwrap();
        assert_eq!(config.pads.deadzone, Some(0.4));
        assert_eq!(config.pads.slots["1"]["south"].as_slice(), ["Joy1Fire1"]);
        assert_eq!(
            config.pads.slots["1"]["west"].as_slice(),
            ["Joy1Fire1", "Joy1Up"]
        );
        assert!(!config.pads.slots.contains_key("deadzone"));
        let c64 = &config.machines["commodore-c64"];
        assert_eq!(c64.pads.slots["2"]["start"].as_slice(), ["none"]);
        // `pads` is a typed field, not swallowed into the options map.
        assert!(!c64.options.contains_key("pads"));
    }

    fn a_pad_button_must_be_a_string_or_list() {
        assert!(parse("[pads.1]\nsouth = 3").is_err());
    }
    /// Merged (every check kept): `a_non_string_hotkey_value_is_rejected`, `a_pad_button_must_be_a_string_or_list`, `wrongly_typed_host_setting_is_rejected`, `malformed_toml_is_rejected`.
    #[test]
    fn rejects_bad_values() {
        a_non_string_hotkey_value_is_rejected();
        a_pad_button_must_be_a_string_or_list();
        wrongly_typed_host_setting_is_rejected();
        malformed_toml_is_rejected();
    }

    fn parses_input_sections_and_keymap_files() {
        let config = parse(
            r#"
            [input]
            layout = "symbolic"
            keymap = ["a.toml", "b.toml"]
            [machines.commodore-c64.input]
            keymap = "c64.toml"
            "#,
        )
        .unwrap();
        assert_eq!(config.input.layout.as_deref(), Some("symbolic"));
        assert_eq!(
            config.input.keymap.unwrap().as_slice(),
            ["a.toml", "b.toml"]
        );
        let c64 = &config.machines["commodore-c64"];
        assert_eq!(c64.input.keymap.as_ref().unwrap().as_slice(), ["c64.toml"]);
        assert!(!c64.options.contains_key("input"));
        assert!(parse("[input]\nlayoutt = \"x\"").is_err());

        let map = parse_keymap(
            r#"
            layout = "symbolic"
            [keys]
            semicolon = "colon"
            [machines.sinclair-zx-spectrum.keys]
            "shift+2" = "at"
            "#,
        )
        .unwrap();
        assert_eq!(map.layout.as_deref(), Some("symbolic"));
        assert_eq!(map.keys["semicolon"].as_slice(), ["colon"]);
        assert_eq!(
            map.machines["sinclair-zx-spectrum"].keys["shift+2"].as_slice(),
            ["at"]
        );
        assert!(parse_keymap("[hotkeys]\nreset = \"f1\"").is_err());
        assert!(parse_keymap("[machines.commodore-c64]\nrom = \"x\"").is_err());
    }
    /// Merged (every check kept): `parses_global_and_machine_hotkeys`, `parses_global_and_machine_key_bindings`, `parses_global_and_machine_pads`, `parses_input_sections_and_keymap_files`.
    #[test]
    fn parses_input_sections() {
        parses_global_and_machine_hotkeys();
        parses_global_and_machine_key_bindings();
        parses_global_and_machine_pads();
        parses_input_sections_and_keymap_files();
    }

    #[test]
    fn the_config_folder_follows_the_platform() {
        let env = |set: &'static [(&str, &str)]| {
            move |name: &str| {
                set.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let dir = |set, os| user_config_dir(env(set), os);
        let under = |base: &str, parts: &[&str]| {
            parts
                .iter()
                .fold(PathBuf::from(base), |p, part| p.join(part))
        };
        assert_eq!(
            dir(&[("APPDATA", "/roaming"), ("HOME", "/h")], "windows"),
            Some(under("/roaming", &["retroclawd"]))
        );
        assert_eq!(
            dir(&[("HOME", "/h")], "macos"),
            Some(under(
                "/h",
                &["Library", "Application Support", "retroclawd"]
            ))
        );
        assert_eq!(
            dir(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")], "linux"),
            Some(under("/x", &["retroclawd"]))
        );
        assert_eq!(
            dir(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/h")], "linux"),
            Some(under("/h", &[".config", "retroclawd"]))
        );
        assert_eq!(
            dir(
                &[("RETROCLAWD_CONFIG_DIR", "/own"), ("APPDATA", "/roaming")],
                "windows"
            ),
            Some(PathBuf::from("/own"))
        );
        assert_eq!(dir(&[("APPDATA", "")], "windows"), None);
    }
}
