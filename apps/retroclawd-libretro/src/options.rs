//! The core options: the machine, the television system, and each machine's own on/off, choice and small number options.
//! Options that name files, connect to something outside the machine or only make sense on a command line are not offered.

use std::collections::HashMap;
use std::ffi::{CString, c_uint};
use std::ptr;
use std::sync::OnceLock;

use adapter_api::{DebugValue, MachineOptionInfo, MachineOptionKind, MachineProfile};

use crate::ffi::{self, env};
use crate::frontend;

pub const MACHINE: &str = "retroclawd_machine";
pub const REGION: &str = "retroclawd_region";
pub const AUTO_START: &str = "retroclawd_auto_start";
/// Stands for "not set" in an option without a default: the machine decides.
const UNSET: &str = "default";

/// Output to files and printers, connections to the outside, and settings another option or the core itself decides.
const NOT_OFFERED: [&str; 22] = [
    "run",
    "printer",
    "printer_output",
    "serial",
    "serial_baud",
    "serial_rts",
    "serial_loopback",
    "midi_loopback",
    "rrnet",
    "net4cpc",
    "overwrite_outputs",
    "storage_read_only",
    "tape_record",
    "rzx_record",
    "rtc_time",
    "rtc_mode",
    "tape_leader",
    "vic_accuracy",
    "io_page",
    "rr_flash_jumper",
    "rr_bank_jumper",
    "div_interface",
];

/// The sizes of the number options too wide to list every value.
const SIZES: [(&str, &[i64]); 3] = [
    ("chip_ram", &[512, 1024, 2048]),
    ("slow_ram", &[0, 512, 1024, 1536]),
    ("fast_ram", &[0, 1024, 2048, 4096, 8192]),
];

pub struct CoreOption {
    pub key: String,
    /// The machine it belongs to; `None` is shown for every machine.
    pub machine: Option<String>,
    pub title: String,
    pub info: String,
    /// The value and its label.
    pub values: Vec<(String, String)>,
    pub default: String,
}

pub fn profiles() -> &'static [MachineProfile] {
    static PROFILES: OnceLock<Vec<MachineProfile>> = OnceLock::new();
    PROFILES.get_or_init(|| {
        let mut profiles = host::adapter_bridge::startup_report().map_or_else(
            |e| {
                frontend::log(ffi::LOG_ERROR, &e);
                Vec::new()
            },
            |r| r.profiles,
        );
        profiles.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
        profiles
    })
}

pub fn profile(machine: &str) -> Option<&'static MachineProfile> {
    profiles().iter().find(|p| p.machine_id == machine)
}

pub fn machine_key(machine: &str, option: &str) -> String {
    format!("retroclawd_{}_{option}", machine.replace('-', "_"))
}

/// The name shown for a machine: the profile's, unless that is only the id again.
pub fn machine_title(profile: &MachineProfile) -> String {
    if profile.display_name != profile.machine_id {
        return profile.display_name.trim_end_matches(" (adapter)").into();
    }
    match profile.machine_id.as_str() {
        "amstrad-cpc464" => "Amstrad CPC 464",
        "amstrad-cpc464plus" => "Amstrad CPC 464 Plus",
        "amstrad-cpc664" => "Amstrad CPC 664",
        "amstrad-cpc6128" => "Amstrad CPC 6128",
        "amstrad-cpc6128plus" => "Amstrad CPC 6128 Plus",
        "amstrad-gx4000" => "Amstrad GX4000",
        "commodore-c64" => "Commodore 64",
        "sinclair-zx-spectrum" => "Sinclair ZX Spectrum 48K",
        "sinclair-zx-spectrum-128" => "Sinclair ZX Spectrum 128K / +2",
        "sinclair-zx-spectrum-2a3" => "Sinclair ZX Spectrum +2A / +3",
        other => other,
    }
    .to_string()
}

fn text_of(value: &DebugValue) -> Option<String> {
    Some(match value {
        DebugValue::Bool(v) => if *v { "on" } else { "off" }.to_string(),
        DebugValue::U64(v) => v.to_string(),
        DebugValue::I64(v) => v.to_string(),
        DebugValue::Text(v) => v.clone(),
        DebugValue::Bytes(_) => return None,
    })
}

/// The values of a machine option a core option can offer; `None` when it is not one to offer.
fn choices(info: &MachineOptionInfo) -> Option<Vec<String>> {
    if NOT_OFFERED.contains(&info.key.as_str()) {
        return None;
    }
    match &info.kind {
        MachineOptionKind::Bool => Some(vec!["off".into(), "on".into()]),
        MachineOptionKind::Enum { choices } => Some(choices.clone()),
        MachineOptionKind::Int {
            min: Some(min),
            max: Some(max),
        } => {
            let sizes = SIZES.iter().find(|(key, _)| *key == info.key);
            let values: Vec<i64> = match sizes {
                Some((_, sizes)) => sizes
                    .iter()
                    .copied()
                    .filter(|v| (min..=max).contains(&v))
                    .collect(),
                None if max - min <= 32 => (*min..=*max).collect(),
                None => return None,
            };
            Some(values.iter().map(i64::to_string).collect())
        }
        _ => None,
    }
    .filter(|values| values.len() > 1 && values.len() < ffi::OPTION_VALUES_MAX - 1)
}

/// `execution_mode` as `Execution mode`.
fn title_of(key: &str) -> String {
    let text = key.replace('_', " ");
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn machine_option(profile: &MachineProfile, info: &MachineOptionInfo) -> Option<CoreOption> {
    let mut values = choices(info)?;
    let default = match info.default.as_ref().and_then(text_of) {
        Some(default) => {
            if !values.contains(&default) {
                values.push(default.clone());
            }
            default
        }
        None if info.kind == MachineOptionKind::Bool => "off".to_string(),
        None => {
            values.insert(0, UNSET.to_string());
            UNSET.to_string()
        }
    };
    Some(CoreOption {
        key: machine_key(&profile.machine_id, &info.key),
        machine: Some(profile.machine_id.clone()),
        title: title_of(&info.key),
        info: info.description.clone(),
        values: values.into_iter().map(|v| (v.clone(), v)).collect(),
        default,
    })
}

pub fn all() -> &'static [CoreOption] {
    static ALL: OnceLock<Vec<CoreOption>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut machines = vec![("auto".to_string(), "Automatic".to_string())];
        machines.extend(
            profiles()
                .iter()
                .map(|p| (p.machine_id.clone(), machine_title(p))),
        );
        let same = |v: &str, label: &str| (v.to_string(), label.to_string());
        let mut options = vec![
            CoreOption {
                key: MACHINE.into(),
                machine: None,
                title: "Machine (restart)".into(),
                info: "The machine to run. Automatic finds it from the file: its type, its contents, then the name of \
                       its folder. Without a file, the machine chosen here starts by itself."
                    .into(),
                values: machines,
                default: "auto".into(),
            },
            CoreOption {
                key: REGION.into(),
                machine: None,
                title: "Television system (restart)".into(),
                info: "For the machines that were built for one. Consoles that read it from the game have their own option."
                    .into(),
                values: vec![same("pal", "PAL"), same("ntsc", "NTSC"), same("japan", "Japan")],
                default: "pal".into(),
            },
            CoreOption {
                key: AUTO_START.into(),
                machine: None,
                title: "Start tapes, disks and programs (restart)".into(),
                info: "Types the command that loads and runs them on the home computers that need one.".into(),
                values: vec![same("on", "on"), same("off", "off")],
                default: "on".into(),
            },
        ];
        for profile in profiles() {
            options.extend(
                profile
                    .options
                    .iter()
                    .filter_map(|info| machine_option(profile, info)),
            );
        }
        options
    })
}

/// A chosen value as the machine wants it.
fn parse(info: &MachineOptionInfo, text: &str) -> Option<DebugValue> {
    match &info.kind {
        MachineOptionKind::Bool => Some(DebugValue::Bool(text == "on")),
        MachineOptionKind::Int { .. } => {
            let value: i64 = text.parse().ok()?;
            Some(u64::try_from(value).map_or(DebugValue::I64(value), DebugValue::U64))
        }
        _ => Some(DebugValue::Text(text.to_string())),
    }
}

/// What the machine is created with: its defaults, then the player's choices (`chosen` answers a core option's key).
pub fn machine_values(
    profile: &MachineProfile,
    chosen: &dyn Fn(&str) -> Option<String>,
) -> HashMap<String, DebugValue> {
    let mut values = HashMap::new();
    for info in &profile.options {
        if let Some(default) = &info.default {
            values.insert(info.key.clone(), default.clone());
        }
        let Some(offered) = choices(info) else {
            continue;
        };
        // a value an older version of the core saved may not exist any more
        if let Some(text) = chosen(&machine_key(&profile.machine_id, &info.key))
            && offered.contains(&text)
            && let Some(value) = parse(info, &text)
        {
            // an unset switch stays unset, as in rcd
            if info.default.is_none() && value == DebugValue::Bool(false) {
                continue;
            }
            values.insert(info.key.clone(), value);
        }
    }
    values
}

/// Tells the frontend every option there is.
pub fn declare() {
    let mut version: c_uint = 0;
    if environment_version(&mut version) >= 2 {
        declare_v2();
    } else {
        declare_v0();
    }
}

fn environment_version(version: &mut c_uint) -> c_uint {
    if frontend::environment(env::GET_CORE_OPTIONS_VERSION, version) {
        *version
    } else {
        0
    }
}

fn declare_v2() {
    // the frontend copies everything during the call
    let mut texts: Vec<CString> = Vec::new();
    let mut c = |text: &str| {
        texts.push(frontend::cstring(text));
        texts.last().map_or(ptr::null(), |t| t.as_ptr())
    };
    let none = ffi::CoreOptionValue {
        value: ptr::null(),
        label: ptr::null(),
    };
    let mut definitions: Vec<ffi::CoreOptionV2> = all()
        .iter()
        .map(|option| {
            let mut values = [none; ffi::OPTION_VALUES_MAX];
            for (slot, (value, label)) in values[..ffi::OPTION_VALUES_MAX - 1]
                .iter_mut()
                .zip(&option.values)
            {
                *slot = ffi::CoreOptionValue {
                    value: c(value),
                    label: c(label),
                };
            }
            ffi::CoreOptionV2 {
                key: c(&option.key),
                desc: c(&option.title),
                desc_categorized: ptr::null(),
                info: c(&option.info),
                info_categorized: ptr::null(),
                category_key: ptr::null(),
                values,
                default_value: c(&option.default),
            }
        })
        .collect();
    definitions.push(ffi::CoreOptionV2 {
        key: ptr::null(),
        desc: ptr::null(),
        desc_categorized: ptr::null(),
        info: ptr::null(),
        info_categorized: ptr::null(),
        category_key: ptr::null(),
        values: [none; ffi::OPTION_VALUES_MAX],
        default_value: ptr::null(),
    });
    let mut categories = ffi::CoreOptionV2Category {
        key: ptr::null(),
        desc: ptr::null(),
        info: ptr::null(),
    };
    let mut options = ffi::CoreOptionsV2 {
        categories: &raw mut categories,
        definitions: definitions.as_mut_ptr(),
    };
    frontend::environment(env::SET_CORE_OPTIONS_V2, &mut options);
}

/// The first form of the interface: `title; default|other|other`.
fn declare_v0() {
    let texts: Vec<(CString, CString)> = all()
        .iter()
        .map(|option| {
            let others = option
                .values
                .iter()
                .map(|(v, _)| v.as_str())
                .filter(|v| *v != option.default);
            let values: Vec<&str> = std::iter::once(option.default.as_str())
                .chain(others)
                .collect();
            (
                frontend::cstring(&option.key),
                frontend::cstring(&format!(
                    "{}; {}",
                    option.title.replace(';', ","),
                    values.join("|")
                )),
            )
        })
        .collect();
    let mut variables: Vec<ffi::Variable> = texts
        .iter()
        .map(|(key, value)| ffi::Variable {
            key: key.as_ptr(),
            value: value.as_ptr(),
        })
        .collect();
    variables.push(ffi::Variable {
        key: ptr::null(),
        value: ptr::null(),
    });
    frontend::environment_list(env::SET_VARIABLES, &mut variables);
}

/// Shows only the options of `machine` (and the general ones).
pub fn show_for(machine: Option<&str>) {
    for option in all() {
        let key = frontend::cstring(&option.key);
        let mut display = ffi::CoreOptionDisplay {
            key: key.as_ptr(),
            visible: option.machine.as_deref().is_none_or(|m| Some(m) == machine),
        };
        frontend::environment(env::SET_CORE_OPTIONS_DISPLAY, &mut display);
    }
}
