//! The Sega Master System and Game Gear as a machine adapter: two machine ids (`sega-master-system`, `sega-game-gear`) over the
//! `sms` machine crate. It is linked into the program and answers the host through `adapter_api::MachineAdapter`: an instance
//! registry behind a mutex, every entry point wrapped by `adapter_api::guard`, and the plain fast path for `step`/`halted`/`pc`.

use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::ChipSnapshot;
#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, DebugCommand, DebugResponse};
use adapter_api::{
    BinaryBlob, CpuFamily, CpuInfo, DebugValue, FnAdapter, HostMouseButton, ListProfilesRequest,
    ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCommand, MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
#[cfg(feature = "debug")]
use adapter_api::{DisassemblyLine, NamedValue, RegisterField, RegisterSnapshot};
use sms::{Config, Model, Region, SAMPLE_RATE, Sms, Tv};

const ADAPTER_ID: &str = "retroclawd.sega.sms.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();
const MASTER_SYSTEM: &str = "sega-master-system";
const GAME_GEAR: &str = "sega-game-gear";
const SG_1000: &str = "sega-sg-1000";
const SC_3000: &str = "sega-sc-3000";

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    /// The id the host asked for: a Game Gear in Master System mode runs as a Master System inside.
    id: &'static str,
    machine: Sms,
    breakpoints: Vec<u64>,
    /// The cartridge RAM's file and the contents read from it (written back at exit when they changed).
    sram: Option<(std::path::PathBuf, Vec<u8>)>,
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        let (Some((path, loaded)), Some(now)) = (&self.sram, self.machine.battery_ram()) else {
            return;
        };
        if now != loaded.as_slice() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, now).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

impl AdapterState {
    fn new() -> Self {
        Self {
            next_instance: 1,
            instances: Default::default(),
        }
    }

    fn allocate_instance(&mut self) -> MachineInstanceHandle {
        let instance = self.next_instance;
        self.next_instance = self.next_instance.wrapping_add(1).max(1);
        instance
    }

    fn record_mut(
        &mut self,
        instance: MachineInstanceHandle,
    ) -> Result<&mut InstanceRecord, String> {
        self.instances
            .get_mut(&instance)
            .ok_or_else(|| format!("unknown machine instance handle {instance}"))
    }
}

fn state() -> &'static Mutex<AdapterState> {
    STATE.get_or_init(|| Mutex::new(AdapterState::new()))
}

fn enum_option(key: &str, choices: &[&str], default: &str, description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: choices.iter().map(|c| c.to_string()).collect(),
        },
        default: Some(DebugValue::Text(default.to_string())),
        required: false,
        description: description.to_string(),
    }
}

fn machine_profile(id: &str) -> MachineProfile {
    let gg = id == GAME_GEAR;
    let sg = id == SG_1000 || id == SC_3000;
    MachineProfile {
        machine_id: id.to_string(),
        display_name: match id {
            GAME_GEAR => "Sega Game Gear",
            SG_1000 => "Sega SG-1000",
            SC_3000 => "Sega SC-3000",
            _ => "Sega Master System / Mark III",
        }
        .to_string(),
        cpu_family: CpuFamily::Z80,
        default_region: Some("ntsc".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::SaveState,
            MachineCapability::Debug,
        ],
        media_kinds: vec![MediaKind::Cartridge],
        options: if sg {
            sg_options()
        } else {
            [vec![
            MachineOptionInfo {
                key: "rom".to_string(),
                flag: "rom".to_string(),
                short: None,
                kind: MachineOptionKind::File,
                default: None,
                required: true,
                description: "ROM image (.sms, .gg, .bin): Sega or Codemasters mapper, found by its checksum; a 512-byte copier header is dropped".to_string(),
            },
            MachineOptionInfo {
                key: "rom_bios".to_string(),
                flag: "rom-bios".to_string(),
                short: None,
                kind: MachineOptionKind::File,
                default: None,
                required: false,
                description: if gg {
                    "The Game Gear's 1 KB BIOS (bios.gg): it runs first, shows the logo and starts the cartridge. Giving it turns `bios` on"
                } else {
                    "The console's 8 KB BIOS (bios_U.sms, bios_E.sms or bios_J.sms): it runs first, shows the logo and starts the cartridge. Giving it turns `bios` on"
                }
                .to_string(),
            },
            enum_option(
                "bios",
                &["auto", "off", "on"],
                "auto",
                "Run the console's BIOS before the cartridge: auto does when a BIOS file is given; off starts the machine where the BIOS leaves off",
            ),
            enum_option(
                "console_region",
                &["auto", "export", "japan"],
                "auto",
                "The console's region (what software finds out through the I/O ports): auto takes it from the cartridge header; a Master System cartridge without one is taken as Japanese, other machines' as export",
            ),
            enum_option(
                "mapper",
                &["auto", "sega", "codemasters", "korean", "msx", "nemesis", "janggun"],
                "auto",
                "The cartridge's bank chip: auto tells the Sega and Codemasters ones by the ROM (the Codemasters one also has the RAM of Ernie Els Golf); the Korean ones (korean: one register at $A000; msx: four 8 KB registers at $0000-$0003; nemesis: msx with the last bank at $0000; janggun: 8 KB registers at $4000-$A000) cannot be told from the ROM and are named here",
            ),
            enum_option(
                "tv",
                &["auto", "ntsc", "pal"],
                "auto",
                "The TV system: NTSC is 262 lines at 59.92 Hz, PAL 313 lines at 49.70 Hz; auto takes PAL for the cartridges known to need it, NTSC otherwise",
            ),
            enum_option(
                "fm",
                &["auto", "off", "on"],
                "auto",
                "The FM sound of the Japanese console (YM2413): auto has it when the region is Japan. Games that know it use it by themselves",
            ),
            MachineOptionInfo {
                key: "sram".to_string(),
                flag: "sram".to_string(),
                short: None,
                kind: MachineOptionKind::Text,
                default: None,
                required: false,
                description: "The cartridge RAM's file for a game that saves (default saves/<machine>-<hash>.sav; a missing file is empty RAM), read at start and written at exit when it changed; none: keep it in memory only".to_string(),
            },
        ], if gg {
            vec![
                enum_option(
                    "gg_mode",
                    &["auto", "gg", "sms"],
                    "auto",
                    "Game Gear only: the mode the cartridge puts the console in. auto runs the cartridges known to be Master System games as such; sms shows the whole 256-wide picture (see gg_screen)",
                ),
                enum_option(
                    "gg_screen",
                    &["full", "lcd"],
                    "full",
                    "Game Gear only, for Master System mode cartridges: full shows the whole 256-wide picture; lcd shrinks it to 160x144 as the console's own screen does",
                ),
            ]
        } else {
            ["port1", "port2"]
                .into_iter()
                .enumerate()
                .map(|(i, key)| {
                    enum_option(
                        key,
                        &["pad", "phaser", "paddle"],
                        "pad",
                        [
                            "What is plugged into controller port 1: a pad, the Light Phaser (aim with the host mouse, the left button is the trigger) or the Paddle Control (the host mouse turns the knob, the left button fires)",
                            "What is plugged into controller port 2 (see port1; one Light Phaser or Paddle Control only)",
                        ][i],
                    )
                })
                .collect()
        }]
        .concat()
        },
        key_names: key_names(id),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "Zilog Z80".to_string(),
            family: CpuFamily::Z80,
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The inputs and their default host keys: arrows, X (button 1), Z (button 2), Enter (Pause on the Master System, Start on the
/// Game Gear).
const KEYS: [(&str, &[&str]); 12] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["x", "keyx"]),
    ("Joy1B", &["z", "keyz"]),
    ("Joy1Start", &["enter", "return"]),
    ("Joy2Up", &[]),
    ("Joy2Down", &[]),
    ("Joy2Left", &[]),
    ("Joy2Right", &[]),
    ("Joy2A", &[]),
];

/// Port B's second button, kept out of the const above so the array stays one fixed length.
const KEY_2B: (&str, &[&str]) = ("Joy2B", &[]);

fn key_names(id: &str) -> Vec<MachineKeyInfo> {
    let sc = id == SC_3000;
    let mut keys: Vec<MachineKeyInfo> = KEYS
        .iter()
        .chain(std::iter::once(&KEY_2B))
        // the SC-3000's Enter, X and Z keys are the keyboard's, so the buttons do not take them there
        .map(|(name, aliases)| {
            MachineKeyInfo::with_aliases(
                name,
                if sc && matches!(*name, "Joy1Start" | "Joy1A" | "Joy1B") {
                    &[]
                } else {
                    aliases
                },
            )
        })
        .collect();
    if sc {
        keys.extend(
            sms::SC_KEYS
                .iter()
                .chain(sms::SC_KEYS_ROW6_B)
                .map(|(name, ..)| {
                    MachineKeyInfo::with_aliases(name, &sc_aliases(name)).with_chars(sc_chars(name))
                }),
        );
        keys.extend(
            SC_SHIFTED
                .iter()
                .map(|(name, _, chars)| MachineKeyInfo::new(name).with_chars(chars)),
        );
    }
    keys
}

/// What an SC-3000 key types without Shift (fact K2). A letter key types the capital, and Shift gives the small letter.
fn sc_chars(name: &str) -> &str {
    match name.strip_prefix("Kbd").unwrap_or(name) {
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Semicolon" => ";",
        "Colon" => ":",
        "At" => "@",
        "Minus" => "-",
        "Caret" => "^",
        "LBracket" => "[",
        "RBracket" => "]",
        "Yen" => "\\\u{a5}",
        "Pi" => "\u{3c0}",
        "Space" => " ",
        one if one.len() == 1 => one,
        _ => "",
    }
}

/// The characters an SC-3000 types with Shift held (fact K2): a name, the key pressed with Shift, the characters.
const SC_SHIFTED: &[(&str, &str, &str)] = &[
    ("Exclamation", "Kbd1", "!"),
    ("DoubleQuote", "Kbd2", "\""),
    ("Hash", "Kbd3", "#"),
    ("Dollar", "Kbd4", "$"),
    ("Percent", "Kbd5", "%"),
    ("Ampersand", "Kbd6", "&"),
    ("Apostrophe", "Kbd7", "'"),
    ("LeftParen", "Kbd8", "("),
    ("RightParen", "Kbd9", ")"),
    ("Equals", "KbdMinus", "="),
    ("Tilde", "KbdCaret", "~"),
    ("Backtick", "KbdAt", "`"),
    ("LeftBrace", "KbdLBracket", "{"),
    ("RightBrace", "KbdRBracket", "}"),
    ("Plus", "KbdSemicolon", "+"),
    ("Asterisk", "KbdColon", "*"),
    ("Bar", "KbdYen", "|\u{a6}"),
    ("LessThan", "KbdComma", "<"),
    ("GreaterThan", "KbdPeriod", ">"),
    ("Question", "KbdSlash", "?"),
];

/// The host key names that press an SC-3000 key by default (letters and digits by their own name; the arrow keys stay on the
/// joypad).
fn sc_aliases(name: &str) -> Vec<&'static str> {
    let rest = name.strip_prefix("Kbd").unwrap_or(name);
    let table: &[(&str, &[&str])] = &[
        ("Comma", &["comma"]),
        ("Period", &["period"]),
        ("Slash", &["slash"]),
        ("Semicolon", &["semicolon"]),
        ("Minus", &["minus"]),
        ("Space", &["space"]),
        ("Enter", &["enter", "return"]),
        ("Shift", &["shift", "shiftleft", "shiftright"]),
        ("Ctrl", &["control", "controlleft", "controlright"]),
        ("Break", &["escape"]),
        ("Home", &["home"]),
        ("Insert", &["insert", "delete"]),
    ];
    if let Some((_, a)) = table.iter().find(|(n, _)| *n == rest) {
        return a.to_vec();
    }
    // one letter or digit: its own name, and the key code `keyx` / `digit1`
    if rest.len() == 1 {
        let c = rest.as_bytes()[0].to_ascii_lowercase();
        let (own, code): (&'static str, &'static str) = match c {
            b'a'..=b'z' => (
                LETTERS[usize::from(c - b'a')],
                KEY_CODES[usize::from(c - b'a')],
            ),
            _ => (
                DIGITS[usize::from(c - b'0')],
                DIGIT_CODES[usize::from(c - b'0')],
            ),
        };
        return vec![own, code];
    }
    Vec::new()
}

const LETTERS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];
const KEY_CODES: [&str; 26] = [
    "keya", "keyb", "keyc", "keyd", "keye", "keyf", "keyg", "keyh", "keyi", "keyj", "keyk", "keyl",
    "keym", "keyn", "keyo", "keyp", "keyq", "keyr", "keys", "keyt", "keyu", "keyv", "keyw", "keyx",
    "keyy", "keyz",
];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const DIGIT_CODES: [&str; 10] = [
    "digit0", "digit1", "digit2", "digit3", "digit4", "digit5", "digit6", "digit7", "digit8",
    "digit9",
];

/// The options of the SG-1000 and the SC-3000: the cartridge and the TV system (no BIOS, region, memory or I/O control).
fn sg_options() -> Vec<MachineOptionInfo> {
    vec![
        MachineOptionInfo {
            key: "rom".to_string(),
            flag: "rom".to_string(),
            short: None,
            kind: MachineOptionKind::File,
            default: None,
            required: true,
            description:
                "ROM image (.sg, .sc, .bin), mapped from $0000; a 512-byte copier header is dropped"
                    .to_string(),
        },
        enum_option(
            "tv",
            &["ntsc", "pal"],
            "ntsc",
            "The TV system: NTSC is 262 lines at 59.92 Hz, PAL 313 lines at 49.70 Hz",
        ),
    ]
}

fn metadata(id: &str, tv: Tv) -> MachineMetadata {
    let (w, h) = if id == GAME_GEAR {
        (160, 144)
    } else {
        (256, 192)
    };
    let _ = (w, h);
    MachineMetadata {
        machine_id: id.to_string(),
        region: Some(if tv == Tv::Pal { "pal" } else { "ntsc" }.to_string()),
        // 228 clocks a line, 262 (NTSC) or 313 (PAL) lines a frame
        frame_rate: (
            tv.clock_hz() as u32,
            u32::from(tv.lines()) * sms::LINE_CYCLES,
        ),
        pixel_aspect: (8, 7),
        audio_channels: 2,
        audio_sample_rate: SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

fn save_path(option: Option<&str>, id: &str, rom: &[u8]) -> Option<std::path::PathBuf> {
    match option {
        Some("none") => None,
        Some(p) => Some(p.into()),
        None => {
            // FNV-1a of the ROM names the file
            let mut h: u64 = 0xcbf29ce484222325;
            for b in rom {
                h = (h ^ u64::from(*b)).wrapping_mul(0x100000001b3);
            }
            Some(format!("saves/{id}-{h:016x}.sav").into())
        }
    }
}

fn blob<'a>(roms: &'a [BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|b| b.key.eq_ignore_ascii_case(key))
        .map(|b| b.bytes.as_slice())
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let id = match req.machine_id.as_str() {
        MASTER_SYSTEM => MASTER_SYSTEM,
        GAME_GEAR => GAME_GEAR,
        SG_1000 => SG_1000,
        SC_3000 => SC_3000,
        other => {
            return Err(format!(
                "unsupported machine id \"{other}\" (adapter supports {MASTER_SYSTEM}, {GAME_GEAR}, {SG_1000}, {SC_3000})"
            ));
        }
    };
    let (mut sram_option, mut bios_option, mut region_option, mut tv) =
        (None, "auto".to_string(), "auto".to_string(), None);
    let mut gg_mode = "auto".to_string();
    let mut gg_lcd = false;
    let mut phaser = None;
    let mut paddle = None;
    let mut mapper = None;
    let mut fm = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("sram", DebugValue::Text(v)) => sram_option = Some(v.clone()),
            ("bios", DebugValue::Text(v)) if matches!(v.as_str(), "auto" | "off" | "on") => {
                bios_option = v.clone();
            }
            ("console_region", DebugValue::Text(v))
                if matches!(v.as_str(), "auto" | "export" | "japan") =>
            {
                region_option = v.clone();
            }
            ("gg_screen", DebugValue::Text(v))
                if id == GAME_GEAR && matches!(v.as_str(), "full" | "lcd") =>
            {
                gg_lcd = v == "lcd";
            }
            ("gg_mode", DebugValue::Text(v))
                if id == GAME_GEAR && matches!(v.as_str(), "auto" | "gg" | "sms") =>
            {
                gg_mode = v.clone();
            }
            (key @ ("port1" | "port2"), DebugValue::Text(v))
                if id == MASTER_SYSTEM && matches!(v.as_str(), "pad" | "phaser" | "paddle") =>
            {
                let port = usize::from(key == "port2");
                if v == "phaser" && phaser.replace(port).is_some() {
                    return Err("only one Light Phaser can be plugged in".to_string());
                }
                if v == "paddle" && paddle.replace(port).is_some() {
                    return Err("only one Paddle Control can be plugged in".to_string());
                }
            }
            ("mapper", DebugValue::Text(v)) if v == "auto" => {}
            ("fm", DebugValue::Text(v)) if v == "auto" => {}
            ("fm", DebugValue::Text(v)) if v == "on" => fm = Some(true),
            ("fm", DebugValue::Text(v)) if v == "off" => fm = Some(false),
            ("mapper", DebugValue::Text(v)) if sms::cart::Mapper::named(v).is_some() => {
                mapper = sms::cart::Mapper::named(v);
            }
            ("tv", DebugValue::Text(v)) if v == "auto" => {}
            ("tv", DebugValue::Text(v)) if v == "ntsc" => tv = Some(Tv::Ntsc),
            ("tv", DebugValue::Text(v)) if v == "pal" => tv = Some(Tv::Pal),
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {id}"
                ));
            }
        }
    }
    let rom = blob(&req.roms, "rom")
        .ok_or_else(|| "missing required binary blob: rom".to_string())?
        .to_vec();
    let tv = tv.unwrap_or(if sms::cart::cart_needs_pal(&rom) {
        Tv::Pal
    } else {
        Tv::Ntsc
    });
    let sms_mode = match gg_mode.as_str() {
        "sms" => true,
        "auto" => id == GAME_GEAR && sms::cart::gg_cart_runs_in_sms_mode(&rom),
        _ => false,
    };
    let model = match id {
        SG_1000 => Model::Sg1000,
        SC_3000 => Model::Sc3000,
        GAME_GEAR if !sms_mode => Model::GameGear,
        _ => Model::MasterSystem,
    };
    let region = match region_option.as_str() {
        "export" => Region::Export,
        "japan" => Region::Japan,
        // a Master System cartridge without a header is a Japanese one to the references (fact V17)
        _ => sms::cart::header_region(&rom).map_or(
            if id == MASTER_SYSTEM {
                Region::Japan
            } else {
                Region::Export
            },
            |(_, r)| r,
        ),
    };
    let bios = blob(&req.roms, "rom_bios").map(<[u8]>::to_vec);
    let bios = match (bios_option.as_str(), bios) {
        ("off", _) | ("auto", None) => None,
        ("on", None) => {
            return Err("option \"bios\": on needs the BIOS file (rom_bios)".to_string());
        }
        (_, Some(b)) => {
            let want = if id == GAME_GEAR { 1024 } else { 8192 };
            if b.len() != want {
                return Err(format!(
                    "option \"rom_bios\": the BIOS is {want} bytes, this file has {}",
                    b.len()
                ));
            }
            Some(b)
        }
        (_, None) => None,
    };
    let mut machine = Sms::new(Config {
        model,
        region,
        tv,
        rom: rom.clone(),
        bios,
    })
    .map_err(|e| format!("option \"rom\": {e}"))?;
    machine.sys.gg_in_sms_mode = sms_mode;
    machine.sys.gg_lcd = gg_lcd;
    if fm.unwrap_or(id == MASTER_SYSTEM && machine.sys.region == Region::Japan) {
        machine.sys.fm = Some(Default::default());
    }
    if let Some(mapper) = mapper {
        machine.sys.cart.set_mapper(mapper);
    }
    if let Some(port) = phaser {
        machine.plug_phaser(port);
    }
    if let Some(port) = paddle {
        machine.plug_paddle(port);
    }
    let sram = save_path(sram_option.as_deref(), id, &rom).and_then(|path| {
        let bytes = std::fs::read(&path).ok()?;
        machine.set_battery_ram(&bytes);
        let loaded = machine.battery_ram().map(<[u8]>::to_vec)?;
        Some((path, loaded))
    });
    // a game that has not saved yet gets its file the first time it uses the RAM
    let sram =
        sram.or_else(|| save_path(sram_option.as_deref(), id, &rom).map(|p| (p, Vec::new())));
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            id,
            machine,
            breakpoints: Vec::new(),
            sram,
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata(id, tv),
    })
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &Sms) -> RegisterSnapshot {
    let c = &machine.cpu;
    let field = |name: &str, value: u64, bits: u16| RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value,
        width_bits: bits,
    };
    let flag = |name: &str, bit: u8| NamedValue {
        key: name.to_string(),
        value: DebugValue::Bool(c.af as u8 & bit != 0),
    };
    RegisterSnapshot {
        cpu_family: CpuFamily::Z80,
        registers: c
            .registers()
            .into_iter()
            .map(|(name, value)| {
                let bits = match name {
                    "I" | "R" | "IM" | "IFF1" | "IFF2" | "HALT" => 8,
                    _ => 16,
                };
                field(name, value, bits)
            })
            .collect(),
        flags: vec![
            flag("S", 0x80),
            flag("Z", 0x40),
            flag("H", 0x10),
            flag("P/V", 0x04),
            flag("N", 0x02),
            flag("C", 0x01),
        ],
    }
}

#[cfg(feature = "debug")]
fn disassemble(machine: &Sms, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut out = Vec::new();
    let mut pc = start as u16;
    for _ in 0..lines {
        let bytes: Vec<u8> = (0..4)
            .map(|i| machine.sys.peek(pc.wrapping_add(i)))
            .collect();
        let (text, len) = z80::disassemble::disassemble_at(&bytes, pc);
        out.push(DisassemblyLine {
            address: u64::from(pc),
            bytes: bytes[..len].to_vec(),
            text,
        });
        pc = pc.wrapping_add(len as u16);
    }
    out
}

#[cfg(feature = "debug")]
fn handle_debug_command(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        DebugCommand::Pause | DebugCommand::Resume => Ok(DebugResponse::Ack),
        DebugCommand::StepInstruction | DebugCommand::StepOver => {
            record.machine.step();
            Ok(DebugResponse::Ack)
        }
        DebugCommand::SetBreakpoint { address } => {
            if !record.breakpoints.contains(&address) {
                record.breakpoints.push(address);
                record.breakpoints.sort_unstable();
            }
            Ok(DebugResponse::Ack)
        }
        DebugCommand::ClearBreakpoint { address } => {
            record.breakpoints.retain(|bp| *bp != address);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::ClearAllBreakpoints => {
            record.breakpoints.clear();
            Ok(DebugResponse::Ack)
        }
        DebugCommand::ListBreakpoints => Ok(DebugResponse::Breakpoints(record.breakpoints.clone())),
        DebugCommand::GetRegisters => {
            Ok(DebugResponse::Registers(register_snapshot(&record.machine)))
        }
        #[cfg(feature = "debug")]
        DebugCommand::Layers => Ok(DebugResponse::Names(
            sms::LAYERS.iter().map(ToString::to_string).collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::HideLayers { hidden } => {
            record.machine.sys.vdp.hidden_layers = adapter_api::layer_bits(&sms::LAYERS, &hidden)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .sys
                .write_log
                .enable(&sms::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => {
            Ok(DebugResponse::WriteLog(record.machine.sys.write_log.take()))
        }
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            sms::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            [
                ("main", 16),
                ("vram", 14),
                ("cram", 6),
                ("rom", 22),
                ("sram", 15),
            ]
            .into_iter()
            .filter(|(name, _)| cfg!(feature = "debug") || !matches!(*name, "rom" | "sram"))
            .map(|(name, bits)| AddressSpaceInfo {
                name: name.to_string(),
                addr_width_bits: bits,
                bank_context: Vec::new(),
            })
            .collect(),
        )),
        DebugCommand::ReadMemory {
            address,
            len,
            space,
        } => {
            let space = space.as_deref().unwrap_or("main");
            (0..u64::from(len))
                .map(|i| {
                    (cfg!(feature = "debug") || !matches!(space, "rom" | "sram"))
                        .then(|| record.machine.peek_space(space, address.wrapping_add(i)))
                        .flatten()
                        .ok_or_else(|| {
                            format!(
                                "unknown memory space \"{space}\" (main, vram, cram, rom, sram)"
                            )
                        })
                })
                .collect::<Result<Vec<u8>, String>>()
                .map(DebugResponse::Memory)
        }
        #[cfg(feature = "debug")]
        DebugCommand::GetChipSnapshots => {
            let sys = &record.machine.sys;
            Ok(DebugResponse::ChipSnapshots(vec![
                ChipSnapshot::new("vdp", sys.vdp.debug_fields())
                    .with_blob("registers", sys.vdp.registers().to_vec()),
                ChipSnapshot::new("psg", sys.psg.debug_fields()),
                ChipSnapshot::new("mapper", sys.cart.debug_fields()),
            ]))
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let start = start.unwrap_or_else(|| u64::from(record.machine.cpu.pc));
            Ok(DebugResponse::Disassembly(disassemble(
                &record.machine,
                start,
                lines,
            )))
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata(
            record.id,
            record.machine.sys.tv,
        ))),
        DebugCommand::OnCpu { command, .. } => handle_debug_command(record, *command),
        _ => Err(
            "unsupported: this debug command is not implemented for the Master System yet"
                .to_string(),
        ),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => {
            Ok(MachineResponse::ClockHz(record.machine.sys.tv.clock_hz()))
        }
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(
            if record.machine.sys.tv == Tv::Pal {
                50
            } else {
                60
            },
        )),
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => Ok(MachineResponse::FrameRate(
            record.machine.sys.tv.clock_hz() as u32,
            record.machine.frame_cycles(),
        )),
        MachineCommand::RequestInterrupt => Ok(MachineResponse::Ack),
        MachineCommand::Reset => {
            record.machine.reset();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let cycles = record.machine.step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: u64::from(record.machine.cpu.pc),
                halted: record.machine.cpu.halted,
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.cpu.halted)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc))),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.sys.peek(address.wrapping_add(i) as u16))
                .collect(),
        )),
        MachineCommand::KeyEvent { key, pressed } => {
            let canonical = key_names(record.id)
                .into_iter()
                .find(|info| info.matches(&key))
                .map_or(key.clone(), |info| info.name);
            if record.id == SC_3000
                && let Some((_, base, _)) = SC_SHIFTED.iter().find(|(name, ..)| *name == canonical)
            {
                record.machine.set_key("KbdShift", pressed);
                record.machine.set_key(base, pressed);
                return Ok(MachineResponse::Ack);
            }
            if record.machine.set_key(&canonical, pressed) {
                Ok(MachineResponse::Ack)
            } else {
                Err(format!("unknown key \"{key}\" (try --list-keys)"))
            }
        }
        MachineCommand::MouseMotion { dx, dy } => {
            record.machine.phaser_move(i32::from(dx), i32::from(dy));
            // one mouse step turns the knob by two of its 256 positions
            record.machine.paddle_move(2 * i32::from(dx));
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            if button == HostMouseButton::Left {
                record.machine.phaser_trigger(pressed);
                record.machine.paddle_button(pressed);
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record.machine.render_rgb();
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            samples: record.machine.take_audio(),
        }),
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.machine.save_state())),
        MachineCommand::LoadState { bytes } => {
            record.machine.load_state(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => Ok(MachineResponse::Debug(handle_debug_command(
            record, command,
        )?)),
        _ => Err(
            "unsupported: this command is not implemented for the Master System yet".to_string(),
        ),
    }
}

fn handle_instance_call(
    instance: MachineInstanceHandle,
    request: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let record = state.record_mut(instance)?;
    let response = handle_machine_command(record, request.command)?;
    Ok(MachineInstanceCallResponse { response })
}

fn adapter_list_profiles(_request: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: [MASTER_SYSTEM, GAME_GEAR, SG_1000, SC_3000]
                .map(machine_profile)
                .to_vec(),
        })
    })
}

fn adapter_create_instance(request: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || create_machine(request))
}

fn adapter_destroy_instance(instance: MachineInstanceHandle) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        let mut state = state()
            .lock()
            .map_err(|_| "adapter state mutex poisoned".to_string())?;
        if state.instances.remove(&instance).is_some() {
            Ok(())
        } else {
            Err(format!("unknown machine instance handle {instance}"))
        }
    })
}

fn adapter_instance_call(
    instance: MachineInstanceHandle,
    request: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || handle_instance_call(instance, request))
}

fn adapter_step(instance: MachineInstanceHandle) -> u32 {
    if adapter_api::guard::has_crashed() {
        return 4;
    }
    adapter_api::guard::guarded("step", 4, || {
        let Ok(mut state) = state().lock() else {
            return 0;
        };
        match state.instances.get_mut(&instance) {
            Some(record) => record.machine.step(),
            None => 0,
        }
    })
}

/// One instruction and whether a frame ended in it: frames end where the line counter wraps to the first line.
fn adapter_step_frame(instance: MachineInstanceHandle) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || {
        let Ok(mut state) = state().lock() else {
            return (0, false);
        };
        match state.instances.get_mut(&instance) {
            Some(record) => record.machine.step_frame(),
            None => (0, false),
        }
    })
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_api::guard::has_crashed()
        || !state().lock().is_ok_and(|s| {
            s.instances
                .get(&instance)
                .is_some_and(|r| !r.machine.cpu.halted)
        })
}

fn adapter_pc(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || {
        let Ok(state) = state().lock() else { return 0 };
        state
            .instances
            .get(&instance)
            .map_or(0, |r| u64::from(r.machine.cpu.pc))
    })
}

/// A copy for run-ahead. It owns no file: what the original saves at exit stays with the original.
fn adapter_clone_instance(
    instance: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut state = state().lock().ok()?;
    let record = state.instances.get(&instance)?;
    let copy = InstanceRecord {
        id: record.id,
        machine: record.machine.clone(),
        breakpoints: record.breakpoints.clone(),
        sram: None,
    };
    let handle = state.allocate_instance();
    state.instances.insert(handle, copy);
    Some(Ok(handle))
}

static ADAPTER: FnAdapter = FnAdapter {
    id: ADAPTER_ID,
    version: ADAPTER_VERSION,
    list_profiles: adapter_list_profiles,
    create_instance: adapter_create_instance,
    destroy_instance: adapter_destroy_instance,
    instance_call: adapter_instance_call,
    step: adapter_step,
    halted: adapter_halted,
    pc: adapter_pc,
    step_frame: Some(adapter_step_frame),
    clone_instance: Some(adapter_clone_instance),
};

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: &str, options: Vec<adapter_api::NamedValue>) -> MachineCreateRequest {
        // a 32 KB cartridge: `jr $`
        let mut rom = vec![0u8; 0x8000];
        rom[..2].copy_from_slice(&[0x18, 0xFE]);
        MachineCreateRequest {
            machine_id: id.to_string(),
            options,
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom,
            }],
            region: None,
        }
    }

    #[test]
    fn both_machines_are_listed() {
        let ids: Vec<_> = adapter_list_profiles(ListProfilesRequest {
            include_experimental: false,
        })
        .unwrap()
        .profiles
        .into_iter()
        .map(|p| p.machine_id)
        .collect();
        assert_eq!(ids, [MASTER_SYSTEM, GAME_GEAR, SG_1000, SC_3000]);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_game_gear_renders_its_window_and_the_master_system_the_whole_frame() {
        for (id, want) in [(MASTER_SYSTEM, (256, 192)), (GAME_GEAR, (160, 144))] {
            let created = create_machine(request(id, Vec::new())).unwrap();
            let mut state = state().lock().unwrap();
            let record = state.record_mut(created.instance).unwrap();
            let Ok(MachineResponse::Frame { width, height, rgb }) =
                handle_machine_command(record, MachineCommand::RenderFrame)
            else {
                panic!("no frame");
            };
            assert_eq!((width, height), want);
            assert_eq!(rgb.len(), (width * height * 3) as usize);
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn gg_mode_picks_the_hardware_a_game_gear_cartridge_runs_on() {
        let size_and_id = |options: Vec<NamedValue>| {
            let created = create_machine(request(GAME_GEAR, options)).unwrap();
            let mut state = state().lock().unwrap();
            let record = state.record_mut(created.instance).unwrap();
            let Ok(MachineResponse::Frame { width, height, .. }) =
                handle_machine_command(record, MachineCommand::RenderFrame)
            else {
                panic!("no frame");
            };
            let Ok(DebugResponse::MachineMetadata(meta)) =
                handle_debug_command(record, DebugCommand::GetMachineMetadata)
            else {
                panic!("no metadata");
            };
            ((width, height), meta.machine_id)
        };
        let mode = |v: &str| {
            vec![NamedValue {
                key: "gg_mode".to_string(),
                value: DebugValue::Text(v.to_string()),
            }]
        };
        // the test cartridge is not one of the listed ones
        assert_eq!(size_and_id(Vec::new()), ((160, 144), GAME_GEAR.to_string()));
        assert_eq!(size_and_id(mode("gg")), ((160, 144), GAME_GEAR.to_string()));
        assert_eq!(
            size_and_id(mode("sms")),
            ((256, 192), GAME_GEAR.to_string())
        );
        assert!(create_machine(request(MASTER_SYSTEM, mode("sms"))).is_err());
        assert!(create_machine(request(GAME_GEAR, mode("maybe"))).is_err());
    }

    #[cfg(feature = "debug")]
    #[test]
    fn every_machine_starts_with_the_defaults_of_its_own_options() {
        // the host sends every option that has a default
        for id in [MASTER_SYSTEM, GAME_GEAR, SG_1000, SC_3000] {
            let options = machine_profile(id)
                .options
                .into_iter()
                .filter_map(|o| {
                    Some(NamedValue {
                        key: o.key,
                        value: o.default?,
                    })
                })
                .collect();
            create_machine(request(id, options)).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn host_key_names_resolve_to_machine_keys() {
        let keys = key_names(MASTER_SYSTEM);
        for (host, want) in [
            ("x", "Joy1A"),
            ("Enter", "Joy1Start"),
            ("ArrowUp", "Joy1Up"),
        ] {
            assert_eq!(
                keys.iter()
                    .find(|k| k.matches(host))
                    .map(|k| k.name.as_str()),
                Some(want),
                "{host}"
            );
        }
        assert!(keys.iter().any(|k| k.name == "Joy2B"));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_bios_of_the_wrong_size_and_a_bad_option_are_refused() {
        let mut req = request(MASTER_SYSTEM, Vec::new());
        req.roms.push(BinaryBlob {
            key: "rom_bios".to_string(),
            bytes: vec![0; 100],
        });
        assert!(create_machine(req).unwrap_err().contains("8192"));
        let bad = request(
            MASTER_SYSTEM,
            vec![NamedValue {
                key: "tv".to_string(),
                value: DebugValue::Text("secam".to_string()),
            }],
        );
        assert!(create_machine(bad).is_err());
        let on = request(
            MASTER_SYSTEM,
            vec![NamedValue {
                key: "bios".to_string(),
                value: DebugValue::Text("on".to_string()),
            }],
        );
        assert!(create_machine(on).unwrap_err().contains("rom_bios"));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_tv_system_is_ntsc_for_an_unlisted_cartridge_unless_asked() {
        for (value, want) in [("auto", "ntsc"), ("ntsc", "ntsc"), ("pal", "pal")] {
            let option = NamedValue {
                key: "tv".to_string(),
                value: DebugValue::Text(value.to_string()),
            };
            let created = create_machine(request(MASTER_SYSTEM, vec![option])).unwrap();
            assert_eq!(created.metadata.region.as_deref(), Some(want), "{value}");
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn save_states_go_through_the_save_and_load_commands() {
        let created = create_machine(request(MASTER_SYSTEM, Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        for _ in 0..100 {
            record.machine.step();
        }
        let Ok(MachineResponse::StateBlob(blob)) =
            handle_machine_command(record, MachineCommand::SaveState)
        else {
            panic!("SaveState gave no blob");
        };
        let cycles = record.machine.sys.cycles;
        for _ in 0..50 {
            record.machine.step();
        }
        handle_machine_command(record, MachineCommand::LoadState { bytes: blob }).unwrap();
        assert_eq!(record.machine.sys.cycles, cycles);
        assert!(
            handle_machine_command(
                record,
                MachineCommand::LoadState {
                    bytes: vec![1, 2, 3]
                }
            )
            .is_err()
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_copy_has_the_same_state_and_owns_no_file() {
        let handle = create_machine(request(MASTER_SYSTEM, Vec::new()))
            .unwrap()
            .instance;
        state().lock().unwrap().record_mut(handle).unwrap().sram =
            Some((std::path::PathBuf::from("unused"), Vec::new()));
        let run = |h| {
            for _ in 0..2_000 {
                adapter_step(h);
            }
        };
        let state_of = |h| {
            let mut state = state().lock().unwrap();
            let record = state.record_mut(h).unwrap();
            match handle_machine_command(record, MachineCommand::SaveState) {
                Ok(MachineResponse::StateBlob(blob)) => blob,
                other => panic!("{other:?}"),
            }
        };
        run(handle);
        let copy = ADAPTER
            .clone_instance(handle)
            .expect("the adapter copies")
            .expect("copy");
        assert!(
            state()
                .lock()
                .unwrap()
                .record_mut(copy)
                .unwrap()
                .sram
                .is_none()
        );
        run(handle);
        run(copy);
        assert_eq!(state_of(copy), state_of(handle));
        state().lock().unwrap().record_mut(handle).unwrap().sram = None;
        adapter_destroy_instance(copy).unwrap();
        adapter_destroy_instance(handle).unwrap();
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_sg_1000_and_sc_3000_take_a_cartridge_and_the_sc_3000_has_a_keyboard() {
        for id in [SG_1000, SC_3000] {
            let created = create_machine(request(id, Vec::new())).unwrap();
            assert_eq!(created.metadata.machine_id, id);
            let profile = machine_profile(id);
            assert!(profile.options.iter().all(|o| o.key != "rom_bios"));
            assert_eq!(
                profile.key_names.iter().any(|k| k.name == "KbdQ"),
                id == SC_3000
            );
        }
        // the Enter key is the keyboard's on the SC-3000: the pause button has no default key
        let sc = machine_profile(SC_3000);
        assert!(
            sc.key_names
                .iter()
                .any(|k| k.name == "KbdEnter" && k.matches("enter"))
        );
        assert!(
            !sc.key_names
                .iter()
                .any(|k| k.name == "Joy1Start" && k.matches("enter"))
        );
        let phaser = NamedValue {
            key: "port1".to_string(),
            value: DebugValue::Text("phaser".to_string()),
        };
        assert!(create_machine(request(SG_1000, vec![phaser])).is_err());
    }

    /// Paste and `--type` find a key for every character an SC-3000 BASIC program is made of, once each, and a shifted one
    /// holds Shift with the key that carries it.
    #[test]
    fn the_sc_3000_types_every_printable_character() {
        let keys = key_names(SC_3000);
        let typed: String = keys.iter().map(|k| k.chars.as_str()).collect();
        for c in (' '..='~').filter(|c| !c.is_ascii_lowercase() && *c != '_') {
            assert_eq!(typed.matches(c).count(), 1, "{c:?}");
        }
        assert!(key_names(SG_1000).iter().all(|k| k.chars.is_empty()));

        let created = create_machine(request(SC_3000, Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let place = |name: &str| {
            let (_, row, col) = *sms::SC_KEYS
                .iter()
                .chain(sms::SC_KEYS_ROW6_B)
                .find(|k| k.0 == name)
                .unwrap_or_else(|| panic!("{name} is not a key"));
            (usize::from(row), 1u16 << col)
        };
        let shift = place("KbdShift");
        for (name, base, _) in SC_SHIFTED {
            let base = place(base);
            for pressed in [true, false] {
                let key = name.to_string();
                handle_machine_command(record, MachineCommand::KeyEvent { key, pressed }).unwrap();
                for (row, bit) in [shift, base] {
                    assert_eq!(record.machine.sys.keys[row] & bit != 0, pressed, "{name}");
                }
            }
        }
        assert!(record.machine.sys.keys.iter().all(|row| *row == 0));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn chip_snapshots_name_every_chip() {
        let created = create_machine(request(MASTER_SYSTEM, Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let DebugResponse::ChipSnapshots(chips) =
            handle_debug_command(record, DebugCommand::GetChipSnapshots).unwrap()
        else {
            panic!("not chips");
        };
        let ids: Vec<&str> = chips.iter().map(|c| c.chip_id.as_str()).collect();
        assert_eq!(ids, ["vdp", "psg", "mapper"]);
        assert!(chips.iter().all(|c| !c.fields.is_empty()));
    }
}
