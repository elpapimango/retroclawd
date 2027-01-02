mod extended;

use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, DebugCommand, DebugResponse, DisassemblyLine};
use adapter_api::{
    BinaryBlob, BitmapExplorerDefaults, BitmapPaletteColor, CpuFamily, DebugValue, DiskStatus,
    FnAdapter, HostMouseButton, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineMetadata, MachineOptionInfo,
    MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSnapshot, NamedValue,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES, TapeStatus,
};
#[cfg(feature = "debug")]
use adapter_api::{ChipSnapshot, RegisterField, RegisterSnapshot};
use machine::{AUDIO_SAMPLE_RATE, Machine, Region};
use zx_spectrum::{
    AyStereo, FullerButton, JoystickType, KempstonButton, Model, MouseButton, SpeakerType,
    ZxSpectrum, ZxSpectrumKey,
};

const ADAPTER_ID: &str = "retroclawd.zx-spectrum.machine";

fn bitmap_palette() -> Vec<BitmapPaletteColor> {
    let base = [
        ("black", (0x00, 0x00, 0x00)),
        ("blue", (0x00, 0x00, 0xCD)),
        ("red", (0xCD, 0x00, 0x00)),
        ("magenta", (0xCD, 0x00, 0xCD)),
        ("green", (0x00, 0xCD, 0x00)),
        ("cyan", (0x00, 0xCD, 0xCD)),
        ("yellow", (0xCD, 0xCD, 0x00)),
        ("white", (0xCD, 0xCD, 0xCD)),
    ];
    base.into_iter()
        .flat_map(|(name, (r, g, b))| {
            [
                BitmapPaletteColor {
                    name: name.to_string(),
                    rgb: [r, g, b],
                },
                BitmapPaletteColor {
                    name: format!("bright {name}"),
                    rgb: [
                        if r == 0 { 0 } else { 0xFF },
                        if g == 0 { 0 } else { 0xFF },
                        if b == 0 { 0 } else { 0xFF },
                    ],
                },
            ]
        })
        .collect()
}

fn bitmap_defaults() -> BitmapExplorerDefaults {
    BitmapExplorerDefaults {
        address: 0x4000,
        bytes_width: 32,
        bitplanes: 1,
        zoom: 3,
    }
}
const ADAPTER_VERSION: &str = build_info::version_tag!();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpectrumKind {
    Spectrum48,
    Spectrum128,
    Spectrum2A3,
}

impl SpectrumKind {
    fn all() -> [Self; 3] {
        [Self::Spectrum48, Self::Spectrum128, Self::Spectrum2A3]
    }

    fn from_machine_id(machine_id: &str) -> Option<Self> {
        if machine_id.eq_ignore_ascii_case("sinclair-zx-spectrum") {
            Some(Self::Spectrum48)
        } else if machine_id.eq_ignore_ascii_case("sinclair-zx-spectrum-128") {
            Some(Self::Spectrum128)
        } else if machine_id.eq_ignore_ascii_case("sinclair-zx-spectrum-2a3") {
            Some(Self::Spectrum2A3)
        } else {
            None
        }
    }

    fn machine_id(self) -> &'static str {
        match self {
            Self::Spectrum48 => "sinclair-zx-spectrum",
            Self::Spectrum128 => "sinclair-zx-spectrum-128",
            Self::Spectrum2A3 => "sinclair-zx-spectrum-2a3",
        }
    }

    fn model(self) -> Model {
        match self {
            Self::Spectrum48 => Model::Spectrum48,
            Self::Spectrum128 => Model::Spectrum128,
            Self::Spectrum2A3 => Model::Spectrum2A3,
        }
    }

    fn rom_size(self) -> usize {
        match self {
            Self::Spectrum48 => zx_spectrum::ROM_SIZE,
            Self::Spectrum128 => zx_spectrum::ROM_SIZE_128K,
            Self::Spectrum2A3 => zx_spectrum::ROM_SIZE_2A3,
        }
    }
}

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: ZxSpectrum,
    kind: SpectrumKind,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    region: String,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    paused: bool,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    breakpoints: Vec<u64>,
    /// Drive A and drive B.
    disk_attached: [bool; DRIVES],
    disk_image_id: [Option<String>; DRIVES],
    /// The drive's disk is in the interface of `disk_interface` (or the like), not in the +3.
    on_interface: [bool; DRIVES],
    /// The `[ ] ~ | \ { }` keys, typed as the ROM's extended-mode sequence.
    extended: extended::ExtendedKeys,
    /// Key events that arrived while an extended-mode key was being typed, in order.
    pending_keys: std::collections::VecDeque<(String, bool)>,
    /// T-states before the next waiting event may play: each is held for a keyboard scan or two, like a typed key.
    key_wait: u32,
    /// Where the ZX Printer's paper goes when the machine ends.
    printer_file: Option<std::path::PathBuf>,
    /// The option `snapshot_file`: which snapshot of a +D disk image to load.
    snapshot_file: Option<String>,
}

/// Writes what the ZX Printer printed, if anything, as a black and white picture.
fn write_printout(record: &InstanceRecord) -> Result<(), String> {
    let (Some(path), Some(paper)) = (&record.printer_file, record.machine.printed()) else {
        return Ok(());
    };
    if paper.is_empty() {
        return Ok(());
    }
    let width = zx_spectrum::PRINTER_WIDTH;
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut encoder = png::Encoder::new(file, width as u32, (paper.len() / width) as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let dots: Vec<u8> = paper
            .iter()
            .map(|&d| if d == 0 { 255 } else { 0 })
            .collect();
        encoder.write_header()?.write_image_data(&dots)?;
        Ok(())
    };
    write().map_err(|e| format!("zx_printer \"{}\": {e}", path.display()))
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

fn machine_profiles() -> Vec<MachineProfile> {
    SpectrumKind::all()
        .into_iter()
        .map(machine_profile)
        .collect()
}

fn machine_profile(kind: SpectrumKind) -> MachineProfile {
    MachineProfile {
        machine_id: kind.machine_id().to_string(),
        display_name: kind.machine_id().to_string(),
        cpu_family: CpuFamily::Z80,
        default_region: Some("pal".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::Tape,
            MachineCapability::SaveState,
            MachineCapability::Snapshot,
            MachineCapability::Debug,
        ],
        media_kinds: vec![
            MediaKind::Snapshot,
            MediaKind::Tape,
            MediaKind::Program,
            MediaKind::Disk,
        ],
        options: zx_spectrum_options(kind),
        key_names: key_names(),
        cpus: Vec::new(),
        axis_names: Vec::new(),
        // the ROM takes a key pressed again within 5 frames of its release for the same press
        typing_ms: Some(120),
    }
}

/// A device's ROM file, `rom_name` as an option and `--rom-name` on the command line.
fn rom_option(key: &str, description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::File,
        default: None,
        required: false,
        description: description.to_string(),
    }
}

/// The ROM of a device that an option asked for.
fn device_rom(roms: &[BinaryBlob], option: &str, key: &str) -> Result<Vec<u8>, String> {
    blob(roms, key).map(<[u8]>::to_vec).ok_or_else(|| {
        format!(
            "{option} needs the ROM option {key} (--{}, or --firmware auto)",
            key.replace('_', "-")
        )
    })
}

fn zx_spectrum_options(kind: SpectrumKind) -> Vec<MachineOptionInfo> {
    let mut options = vec![
        MachineOptionInfo {
            key: "rom".to_string(),
            flag: "rom".to_string(),
            short: None,
            kind: MachineOptionKind::File,
            default: None,
            required: true,
            description: "ROM image (16K for 48K, 32K for 128K, 64K for +2A/+3)".to_string(),
        },
        MachineOptionInfo {
            key: "speaker_type".to_string(),
            flag: "speaker-type".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec![
                    "unfiltered".to_string(),
                    "beeper".to_string(),
                    "tv-speaker".to_string(),
                ],
            },
            default: Some(DebugValue::Text("unfiltered".to_string())),
            required: false,
            description: "Post-mix speaker frequency-rolloff approximation".to_string(),
        },
        MachineOptionInfo {
            key: "joystick_type".to_string(),
            flag: "joystick".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec![
                    "kempston".to_string(),
                    "sinclair1".to_string(),
                    "sinclair2".to_string(),
                    "cursor".to_string(),
                    "fuller".to_string(),
                ],
            },
            default: Some(DebugValue::Text("kempston".to_string())),
            required: false,
            description: "Joystick convention arrow-keys+Space drive".to_string(),
        },
        MachineOptionInfo {
            key: "fast_tape_load".to_string(),
            flag: "fast-tape-load".to_string(),
            short: None,
            kind: MachineOptionKind::Bool,
            default: Some(DebugValue::Bool(false)),
            required: false,
            description: "Trap the ROM LD-BYTES routine for near-instant tape loading".to_string(),
        },
        MachineOptionInfo {
            key: "tape_start".to_string(),
            flag: "tape-start".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec!["rom-load".to_string(), "any-read".to_string()],
            },
            default: Some(DebugValue::Text("rom-load".to_string())),
            required: false,
            description: "When a --tape starts playing: rom-load = when the ROM's LOAD asks for it \
                (like pressing Play); any-read = at the first read of port 0xFE, i.e. from power-on \
                (for a custom loader started from a snapshot)"
                .to_string(),
        },
    ];

    options.push(MachineOptionInfo {
        key: "ay_stereo".to_string(),
        flag: "ay-stereo".to_string(),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: vec!["mono".to_string(), "abc".to_string(), "acb".to_string()],
        },
        default: Some(DebugValue::Text("mono".to_string())),
        required: false,
        description: "Where the AY channels sit: mono, abc (A left, B centre, C right) or acb (A left, C centre, B right); \
            on a 48K, for the AY of ay_box"
            .to_string(),
    });
    if kind == SpectrumKind::Spectrum128 {
        options.push(MachineOptionInfo {
            key: "country".to_string(),
            flag: "country".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec!["uk".to_string(), "es".to_string()],
            },
            default: None,
            required: false,
            description: "Which country's ROM `--firmware auto` fetches: uk, or es for the Spanish 128 (a keymap may name it)"
                .to_string(),
        });
    }
    if kind == SpectrumKind::Spectrum48 {
        options.push(MachineOptionInfo {
            key: "ay_box".to_string(),
            flag: "ay-box".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec!["none".to_string(), "melodik".to_string(), "fuller".to_string()],
            },
            default: Some(DebugValue::Text("none".to_string())),
            required: false,
            description: "An add-on with an AY-3-8910: melodik (the 128K's ports) or fuller (the Fuller Audio Box, ports \
                0x3F and 0x5F; its joystick is joystick = fuller)"
                .to_string(),
        });
    }
    options.push(MachineOptionInfo {
        key: "disk_interface".to_string(),
        flag: "disk-interface".to_string(),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: std::iter::once("none".to_string())
                .chain(zx_spectrum::DiskInterface::ALL.iter().map(|(name, _)| (*name).to_string()))
                .collect(),
        },
        default: Some(DebugValue::Text("none".to_string())),
        required: false,
        description: "A disk interface on the expansion connector (needs rom_disk_interface): beta128 (TR-DOS, .trd/.scl), \
            plusd or disciple (.mgt/.img), opus (.opd/.opu), didaktik (.d40/.d80)"
            .to_string(),
    });
    options.push(rom_option(
        "rom_disk_interface",
        "The disk interface's ROM (16 KB for beta128 and didaktik, 8 KB for the others)",
    ));
    options.push(MachineOptionInfo {
        key: "interface1".to_string(),
        flag: "interface1".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description: "Fit a ZX Interface 1 with eight Microdrives (needs rom_interface1; cartridges are .mdr files, an empty \
                      file is a blank one)"
            .to_string(),
    });
    options.push(rom_option("rom_interface1", "The Interface 1's 8 KB ROM"));
    let choice = |key: &str, values: &[&str], description: &str| MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: values.iter().map(|v| (*v).to_string()).collect(),
        },
        default: Some(DebugValue::Text("none".to_string())),
        required: false,
        description: description.to_string(),
    };
    options.push(choice(
        "multiface",
        &["none", "1", "128", "3"],
        "A Romantic Robot Multiface (needs rom_multiface): 1 for the 48K, 128 for the 48K and 128K, 3 for the +2A and +3. The \
         key InterfaceButton presses its button",
    ));
    options.push(rom_option("rom_multiface", "The Multiface's 8 KB ROM"));
    options.push(choice(
        "div_interface",
        &["none", "divide", "divmmc"],
        "A DivIDE with the drive ide_image or a DivMMC with the card mmc_image (needs rom_div, an ESXDOS ROM). The key \
         InterfaceButton presses its button",
    ));
    options.push(rom_option("rom_div", "The DivIDE's or DivMMC's 8 KB ROM"));
    options.push(MachineOptionInfo {
        key: "zx_printer".to_string(),
        flag: "zx-printer".to_string(),
        short: None,
        kind: MachineOptionKind::Text,
        default: None,
        required: false,
        description: "Fit a ZX Printer; what it printed is written to this .png file at the end"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "overwrite_outputs".to_string(),
        flag: "overwrite-outputs".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description:
            "Let zx_printer replace a file that already exists (otherwise that is an error)"
                .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "uspeech".to_string(),
        flag: "uspeech".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description: "Fit a Currah uSpeech speech synthesiser (needs rom_uspeech and rom_sp0256)"
            .to_string(),
    });
    options.push(rom_option("rom_uspeech", "The Currah uSpeech's 2 KB ROM"));
    options.push(rom_option(
        "rom_sp0256",
        "The 2 KB ROM inside the uSpeech's SP0256-AL2 speech chip",
    ));
    options.push(MachineOptionInfo {
        key: "dac".to_string(),
        flag: "dac".to_string(),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: DAC_BOARDS.iter().map(|(name, _)| (*name).to_string()).collect(),
        },
        default: Some(DebugValue::Text("none".to_string())),
        required: false,
        description: "An 8-bit DAC board mixed into the sound: covox (port 0xFB), specdrum (0xDF), gs-covox (0xB3), \
            stereo-covox (0x0F/0x4F), profi-covox (0x3F/0x5F), soundrive1 (0x1F 0x0F 0x4F 0x5F) or soundrive2 (0xF1 0xF3 \
            0xF9 0xFB); a stereo board needs ay_stereo to be heard in stereo"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "snapshot_file".to_string(),
        flag: "snapshot-file".to_string(),
        short: None,
        kind: MachineOptionKind::Text,
        default: None,
        required: false,
        description: "With a +D or DISCiPLE disk image (.mgt/.img) as the snapshot: the name of the snapshot file on it (the \
            first one if not given)"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "rzx_record".to_string(),
        flag: "rzx-record".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description: "Record an RZX input recording from the first instruction; save it with a snapshot save to a .rzx file. The key RzxRecord starts one later"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "ulaplus".to_string(),
        flag: "ulaplus".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description:
            "Fit ULAplus: a 64-colour palette on ports 0xBF3B and 0xFF3B that a program switches on"
                .to_string(),
    });

    options.push(MachineOptionInfo {
        key: "timex_video".to_string(),
        flag: "timex-video".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description: "Add the Timex screen modes on port 0xFF: second screen, 8x1 colour cells and 512x192; with \
            ulaplus its mode group sets them too"
            .to_string(),
    });

    if matches!(kind, SpectrumKind::Spectrum128 | SpectrumKind::Spectrum2A3) {
        options.push(MachineOptionInfo {
            key: "turbosound".to_string(),
            flag: "turbosound".to_string(),
            short: None,
            kind: MachineOptionKind::Bool,
            default: Some(DebugValue::Bool(false)),
            required: false,
            description: "Second AY-3-8910 selected via the real Turbosound chip-select protocol"
                .to_string(),
        });
    }

    options.push(MachineOptionInfo {
        key: "ide_image".to_string(),
        flag: "ide-image".to_string(),
        short: None,
        kind: MachineOptionKind::Text,
        default: None,
        required: false,
        description: "Hard disk image (raw 512-byte sectors) on the +3e 8-bit IDE interface; \
            use with a +3e ROM that has IDE support (plus3e_sm8*). Written in place"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "mmc_image".to_string(),
        flag: "mmc-image".to_string(),
        short: None,
        kind: MachineOptionKind::Text,
        default: None,
        required: false,
        description: "SD/MMC card image (raw 512-byte blocks) on a ZXMMC interface; use with a \
            +3e ROM that has MMC support (plus3e_mmc*). Written in place"
            .to_string(),
    });
    options.push(MachineOptionInfo {
        key: "storage_read_only".to_string(),
        flag: "storage-read-only".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description:
            "Open the IDE and MMC images read-only: writes are refused, the file stays as it is"
                .to_string(),
    });

    options
}

fn parse_region(region: Option<&str>) -> Result<Region, String> {
    match region.map(|s| s.to_ascii_lowercase()) {
        None => Ok(Region::Pal),
        Some(value) if value == "pal" => Ok(Region::Pal),
        Some(value) if value == "ntsc" => Ok(Region::Ntsc),
        Some(value) if value == "japan" => Ok(Region::Japan),
        Some(other) => Err(format!("unsupported region \"{other}\"")),
    }
}

fn region_name(region: Region) -> &'static str {
    match region {
        Region::Pal => "pal",
        Region::Ntsc => "ntsc",
        Region::Japan => "japan",
    }
}

fn blob<'a>(roms: &'a [BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|blob| blob.key.eq_ignore_ascii_case(key))
        .map(|blob| blob.bytes.as_slice())
}

fn option_value<'a>(options: &'a [NamedValue], key: &str) -> Option<&'a DebugValue> {
    options
        .iter()
        .find(|item| item.key.eq_ignore_ascii_case(key))
        .map(|item| &item.value)
}

fn option_u32(options: &[NamedValue], key: &str) -> Result<Option<u32>, String> {
    let Some(value) = option_value(options, key) else {
        return Ok(None);
    };

    match value {
        DebugValue::U64(v) => u32::try_from(*v)
            .map(Some)
            .map_err(|_| format!("option \"{key}\" out of range for u32")),
        _ => Err(format!("option \"{key}\" must be an unsigned integer")),
    }
}

fn option_bool(options: &[NamedValue], key: &str) -> Result<Option<bool>, String> {
    let Some(value) = option_value(options, key) else {
        return Ok(None);
    };

    match value {
        DebugValue::Bool(v) => Ok(Some(*v)),
        _ => Err(format!("option \"{key}\" must be a bool")),
    }
}

fn option_text(options: &[NamedValue], key: &str) -> Result<Option<String>, String> {
    let Some(value) = option_value(options, key) else {
        return Ok(None);
    };

    match value {
        DebugValue::Text(v) => Ok(Some(v.clone())),
        _ => Err(format!("option \"{key}\" must be text")),
    }
}

/// Opens a hard disk or card image in place. An image must be a whole number of 512-byte sectors.
fn open_image(
    option: &str,
    path: &str,
    read_only: bool,
) -> Result<Box<dyn zx_spectrum::storage::BlockStore>, String> {
    let store = zx_spectrum::storage::FileStore::open(std::path::Path::new(path), read_only)
        .map_err(|e| format!("{option} \"{path}\": {e}"))?;
    let len = zx_spectrum::storage::BlockStore::len(&store);
    if len == 0 || len % zx_spectrum::storage::SECTOR as u64 != 0 {
        return Err(format!(
            "{option} \"{path}\": the size ({len} bytes) is not a whole number of 512-byte sectors"
        ));
    }
    Ok(Box::new(store))
}

fn parse_speaker_type(value: &str) -> Result<SpeakerType, String> {
    match value {
        "unfiltered" => Ok(SpeakerType::Unfiltered),
        "beeper" => Ok(SpeakerType::Beeper),
        "tv-speaker" => Ok(SpeakerType::TvSpeaker),
        other => Err(format!("unsupported speaker type \"{other}\"")),
    }
}

const DAC_BOARDS: [(&str, Option<zx_spectrum::dac::DacKind>); 8] = {
    use zx_spectrum::dac::DacKind;
    [
        ("none", None),
        ("covox", Some(DacKind::Covox)),
        ("specdrum", Some(DacKind::SpecDrum)),
        ("gs-covox", Some(DacKind::GsCovox)),
        ("stereo-covox", Some(DacKind::StereoCovox)),
        ("profi-covox", Some(DacKind::ProfiCovox)),
        ("soundrive1", Some(DacKind::Soundrive1)),
        ("soundrive2", Some(DacKind::Soundrive2)),
    ]
};

fn parse_dac(value: &str) -> Result<Option<zx_spectrum::dac::DacKind>, String> {
    DAC_BOARDS
        .iter()
        .find(|(name, _)| *name == value)
        .map(|(_, kind)| *kind)
        .ok_or_else(|| {
            let names: Vec<&str> = DAC_BOARDS.iter().map(|(name, _)| *name).collect();
            format!("unsupported dac \"{value}\" ({})", names.join(", "))
        })
}

fn parse_ay_stereo(value: &str) -> Result<AyStereo, String> {
    match value {
        "mono" => Ok(AyStereo::Mono),
        "abc" => Ok(AyStereo::Abc),
        "acb" => Ok(AyStereo::Acb),
        other => Err(format!("unsupported ay_stereo layout \"{other}\"")),
    }
}

fn parse_joystick_type(value: &str) -> Result<JoystickType, String> {
    match value {
        "kempston" => Ok(JoystickType::Kempston),
        "sinclair1" => Ok(JoystickType::Sinclair1),
        "sinclair2" => Ok(JoystickType::Sinclair2),
        "cursor" => Ok(JoystickType::Cursor),
        "fuller" => Ok(JoystickType::Fuller),
        other => Err(format!("unsupported joystick type \"{other}\"")),
    }
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let kind = SpectrumKind::from_machine_id(&req.machine_id)
        .ok_or_else(|| format!("unsupported machine id \"{}\"", req.machine_id))?;
    let rom =
        blob(&req.roms, "rom").ok_or_else(|| "missing required binary blob: rom".to_string())?;
    if rom.len() != kind.rom_size() {
        return Err(format!(
            "rom blob has wrong size: expected {} bytes, got {}",
            kind.rom_size(),
            rom.len()
        ));
    }

    let region = parse_region(req.region.as_deref())?;
    let mut machine = ZxSpectrum::new(rom.to_vec(), region, kind.model());

    if let Some(enabled) = option_bool(&req.options, "border_enabled")? {
        machine.set_border(enabled);
    }
    if let Some(enabled) = option_bool(&req.options, "fast_tape_load")? {
        machine.set_fast_tape_load(enabled);
    }
    if let Some(start) = option_text(&req.options, "tape_start")? {
        match start.as_str() {
            "rom-load" => machine.set_tape_start_on_any_read(false),
            "any-read" => machine.set_tape_start_on_any_read(true),
            other => {
                return Err(format!(
                    "tape_start must be rom-load or any-read, not \"{other}\""
                ));
            }
        }
    }
    if let Some(speaker) = option_text(&req.options, "speaker_type")? {
        machine.set_speaker_type(parse_speaker_type(&speaker)?);
    }
    if let Some(joystick) = option_text(&req.options, "joystick_type")? {
        machine.set_joystick_type(parse_joystick_type(&joystick)?);
    }
    if let Some(enabled) = option_bool(&req.options, "turbosound")? {
        machine.set_turbosound(enabled);
    }
    if let Some(layout) = option_text(&req.options, "ay_stereo")? {
        machine.set_ay_stereo(parse_ay_stereo(&layout)?);
    }
    if let Some(kind) = option_text(&req.options, "dac")? {
        machine.set_dac(parse_dac(&kind)?);
    }
    match option_text(&req.options, "ay_box")?.as_deref() {
        None | Some("none") => {}
        Some("melodik") => machine.fit_ay_box(zx_spectrum::AyBox::Melodik),
        Some("fuller") => machine.fit_ay_box(zx_spectrum::AyBox::Fuller),
        Some(other) => return Err(format!("unsupported ay_box \"{other}\"")),
    }
    if let Some(name) = option_text(&req.options, "disk_interface")?.filter(|n| n != "none") {
        let (_, kind) = zx_spectrum::DiskInterface::ALL
            .into_iter()
            .find(|(candidate, _)| *candidate == name)
            .ok_or_else(|| format!("unsupported disk_interface \"{name}\""))?;
        machine.fit_disk_interface(
            kind,
            device_rom(&req.roms, "disk_interface", "rom_disk_interface")?,
        )?;
    }
    if option_bool(&req.options, "interface1")?.unwrap_or(false) {
        machine.fit_interface1(device_rom(&req.roms, "interface1", "rom_interface1")?)?;
    }
    if let Some(name) = option_text(&req.options, "multiface")?.filter(|n| n != "none") {
        let (_, kind) = zx_spectrum::MultifaceKind::ALL
            .into_iter()
            .find(|(candidate, _)| *candidate == name)
            .ok_or_else(|| format!("unsupported multiface \"{name}\""))?;
        machine.fit_multiface(kind, device_rom(&req.roms, "multiface", "rom_multiface")?)?;
    }
    let printer_file = option_text(&req.options, "zx_printer")?
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from);
    if let Some(path) = &printer_file {
        if path.exists() && !option_bool(&req.options, "overwrite_outputs")?.unwrap_or(false) {
            return Err(format!(
                "zx_printer \"{}\": the file exists (--overwrite-outputs replaces it)",
                path.display()
            ));
        }
        machine.fit_zx_printer();
    }
    if option_bool(&req.options, "uspeech")?.unwrap_or(false) {
        machine.fit_uspeech(
            device_rom(&req.roms, "uspeech", "rom_uspeech")?,
            device_rom(&req.roms, "uspeech", "rom_sp0256")?,
        )?;
    }
    if option_bool(&req.options, "rzx_record")?.unwrap_or(false) {
        machine.arm_rzx_recording();
    }
    if let Some(enabled) = option_bool(&req.options, "ulaplus")? {
        machine.set_ulaplus(enabled);
    }
    if let Some(enabled) = option_bool(&req.options, "timex_video")? {
        machine.set_timex_video(enabled);
    }

    let read_only = option_bool(&req.options, "storage_read_only")?.unwrap_or(false);
    let image = |key: &str| -> Result<Option<Box<dyn zx_spectrum::storage::BlockStore>>, String> {
        option_text(&req.options, key)?
            .filter(|p| !p.is_empty())
            .map(|path| open_image(key, &path, read_only))
            .transpose()
    };
    let mut ide = image("ide_image")?;
    let mut mmc = image("mmc_image")?;
    match option_text(&req.options, "div_interface")?.as_deref() {
        None | Some("none") => {}
        Some(name @ ("divide" | "divmmc")) => {
            let is_mmc = name == "divmmc";
            let (store, key) = if is_mmc {
                (mmc.take(), "mmc_image")
            } else {
                (ide.take(), "ide_image")
            };
            machine.fit_div(
                is_mmc,
                device_rom(&req.roms, "div_interface", "rom_div")?,
                store.ok_or_else(|| format!("div_interface {name} needs {key}"))?,
            )?;
        }
        Some(other) => return Err(format!("unsupported div_interface \"{other}\"")),
    }
    if let Some(store) = ide {
        machine.attach_ide(store);
    }
    if let Some(store) = mmc {
        machine.attach_mmc(store);
    }

    let audio_channels = machine.audio_channels();
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            kind,
            region: region_name(region).to_string(),
            paused: false,
            breakpoints: Vec::new(),
            disk_attached: [false; DRIVES],
            disk_image_id: Default::default(),
            on_interface: [false; DRIVES],
            extended: extended::ExtendedKeys::default(),
            pending_keys: std::collections::VecDeque::new(),
            key_wait: 0,
            printer_file,
            snapshot_file: option_text(&req.options, "snapshot_file")?.filter(|n| !n.is_empty()),
        },
    );

    Ok(MachineCreateResponse {
        instance,
        metadata: MachineMetadata {
            machine_id: kind.machine_id().to_string(),
            model: Some(kind.machine_id().to_string()),
            region: Some(region_name(region).to_string()),
            notes: vec!["external machine adapter v1".to_string()],
            bitmap_palette: bitmap_palette(),
            bitmap_defaults: Some(bitmap_defaults()),
            audio_channels,
            ..MachineMetadata::default()
        },
    })
}

fn media_extension(kind: MediaKind, name: Option<&str>) -> String {
    if let Some(filename) = name
        && let Some(ext) = filename.rsplit('.').next()
    {
        return ext.to_ascii_lowercase();
    }

    match kind {
        MediaKind::Snapshot => "z80".to_string(),
        MediaKind::Tape => "tap".to_string(),
        MediaKind::Disk => "dsk".to_string(),
        MediaKind::Program => "bin".to_string(),
        MediaKind::Cartridge => "cart".to_string(),
        MediaKind::RomSet => "rom".to_string(),
        MediaKind::Other(other) => other,
    }
}

fn save_snapshot_bytes(record: &InstanceRecord, extension: &str) -> Result<Vec<u8>, String> {
    match extension {
        "z80" => z80_snapshot::write(&record.machine.save_snapshot()).map_err(|e| e.to_string()),
        "sna" => {
            let snapshot = record.machine.save_sna_snapshot()?;
            sna_snapshot::write(&snapshot).map_err(|e| e.to_string())
        }
        "szx" => {
            let snapshot = record.machine.save_szx_snapshot();
            Ok(szx_snapshot::write(&snapshot))
        }
        other => Err(format!(
            "unsupported snapshot save extension for zx-spectrum adapter: .{other} (expected .z80, .sna, or .szx)"
        )),
    }
}

fn load_snapshot_bytes(
    record: &mut InstanceRecord,
    extension: &str,
    bytes: &[u8],
) -> Result<(), String> {
    match extension {
        "z80" => {
            let snapshot = z80_snapshot::parse(bytes).map_err(|e| e.to_string())?;
            record.machine.load_snapshot(snapshot)
        }
        "sna" => {
            let snapshot = sna_snapshot::parse(bytes).map_err(|e| e.to_string())?;
            record.machine.load_sna_snapshot(snapshot)
        }
        "szx" => {
            let snapshot = szx_snapshot::parse(bytes).map_err(|e| e.to_string())?;
            record.machine.load_szx_snapshot(snapshot)
        }
        "sp" => {
            let snapshot = zx_spectrum::snapshot_files::parse_sp(bytes)?;
            record.machine.load_snapshot(snapshot)
        }
        // A +D or DISCiPLE disk with a snapshot file on it.
        "mgt" | "img" => {
            let snapshot = zx_spectrum::snapshot_files::parse_mgt(
                bytes,
                extension,
                record.snapshot_file.as_deref(),
            )?;
            record.machine.load_snapshot(snapshot)
        }
        // An input recording to replay, not a snapshot: it loads its own snapshot first.
        "rzx" => record.machine.start_rzx(bytes),
        other => Err(format!(
            "unsupported snapshot extension for zx-spectrum adapter: .{other} (expected .z80, .sna, .szx, .sp, .rzx, or a +D disk's .mgt or .img)"
        )),
    }
}

fn attach_media(
    slot: adapter_api::MediaSlot,
    record: &mut InstanceRecord,
    kind: MediaKind,
    name: Option<String>,
    bytes: Vec<u8>,
    options: Vec<NamedValue>,
) -> Result<(), String> {
    match kind {
        MediaKind::Snapshot => {
            let extension = media_extension(MediaKind::Snapshot, name.as_deref());
            load_snapshot_bytes(record, &extension, &bytes)
        }
        MediaKind::Tape => {
            let extension = media_extension(MediaKind::Tape, name.as_deref());
            let tape = match extension.as_str() {
                "tap" => zx_tape::parse_tap(&bytes).map_err(|e| e.to_string())?,
                "tzx" | "cdt" => zx_tape::parse_tzx(&bytes).map_err(|e| e.to_string())?,
                "pzx" => zx_tape::parse_pzx(&bytes).map_err(|e| e.to_string())?,
                "csw" => zx_tape::parse_csw(&bytes).map_err(|e| e.to_string())?,
                "voc" => zx_tape::parse_voc(&bytes).map_err(|e| e.to_string())?,
                "wav" => zx_tape::parse_wav(&bytes).map_err(|e| e.to_string())?,
                other => {
                    return Err(format!(
                        "unsupported tape extension for zx-spectrum adapter: .{other} (expected .tap, .tzx, .cdt, .pzx, .csw, .voc or .wav)"
                    ));
                }
            };
            let speed = option_u32(&options, "tape_speed")
                .or_else(|_| option_u32(&options, "speed_multiplier"))?
                .unwrap_or(1);
            record.machine.load_tape(tape);
            record.machine.set_tape_speed(speed);
            Ok(())
        }
        MediaKind::Disk => {
            let extension = media_extension(MediaKind::Disk, name.as_deref());
            let drive = match slot {
                adapter_api::MediaSlot::Disk { drive } => disk_drive(drive)?,
                _ => 0,
            };
            if !matches!(extension.as_str(), "dsk" | "edsk") {
                if !record.machine.takes_media(&extension) {
                    return Err(format!(
                        ".{extension} needs its interface: {}",
                        interface_hint(&extension)
                    ));
                }
                record.machine.insert_media(drive, &extension, &bytes)?;
                record.disk_attached[drive] = true;
                record.disk_image_id[drive] = name;
                record.on_interface[drive] = true;
                return Ok(());
            }
            let disk = match extension.as_str() {
                "dsk" | "edsk" => dsk::parse(&bytes).map_err(|e| e.to_string())?,
                other => {
                    return Err(format!(
                        "unsupported disk extension for zx-spectrum adapter: .{other} (expected .dsk or .edsk)"
                    ));
                }
            };
            record.machine.load_disk_in(drive, disk)?;
            record.on_interface[drive] = false;
            record.disk_attached[drive] = true;
            record.disk_image_id[drive] = name;
            Ok(())
        }
        MediaKind::Program => {
            let org = option_u32(&options, "org")?.unwrap_or(0x4000);
            let org = u16::try_from(org)
                .map_err(|_| format!("program org out of range for u16: {org}"))?;
            record.machine.load(org.into(), &bytes);
            Ok(())
        }
        other => Err(format!(
            "unsupported media kind for zx-spectrum adapter: {:?}",
            other
        )),
    }
}

/// Drives a host can address: eight Microdrives at most.
const DRIVES: usize = 8;

/// A drive number from the host. The +3 has drives A (0) and B (1), a fitted interface up to eight.
fn disk_drive(drive: u8) -> Result<usize, String> {
    if usize::from(drive) < DRIVES {
        Ok(usize::from(drive))
    } else {
        Err(format!(
            "drive {drive} does not exist (drives 0 to {})",
            DRIVES - 1
        ))
    }
}

/// Drives A and B always have a slot; more only with an interface that has them.
fn has_drive(record: &InstanceRecord, drive: usize) -> Result<(), String> {
    if drive < record.machine.interface_drives().max(2) {
        Ok(())
    } else {
        Err(format!("this machine has no drive {drive}"))
    }
}

/// The option that makes a machine take files with this extension.
fn interface_hint(extension: &str) -> String {
    zx_spectrum::DiskInterface::ALL
        .iter()
        .find(|(_, kind)| kind.extensions().contains(&extension))
        .map_or_else(
            || match extension {
                "mdr" => "--interface1".to_string(),
                _ => "no interface here takes it".to_string(),
            },
            |(name, _)| format!("--disk-interface {name}"),
        )
}

fn media_snapshot(record: &InstanceRecord) -> MediaSnapshot {
    let tape = record.machine.tape_playback_state().map(|s| TapeStatus {
        attached: true,
        playing: s.playing,
        finished: s.finished,
        speed_multiplier: s.speed_multiplier,
        position: Some(s.position as u64),
        total: Some(s.events as u64),
        motor_on: None,
        ear_bit: record.machine.tape_ear_bit(),
        cycles_until_next_edge: record.machine.tape_cycles_until_next_edge().map(u64::from),
        spin_down_cycles: None,
    });

    let drives = match record.machine.interface_drives() {
        0 if record.kind == SpectrumKind::Spectrum2A3 => 2,
        drives => drives,
    };
    let disks = {
        (0..drives)
            .map(|drive| DiskStatus {
                attached: record.disk_attached[drive],
                image_id: record.disk_image_id[drive].clone(),
                drive: Some(drive as u8),
                head: None,
                track: None,
                sector: None,
                controller_phase: record.machine.overlay_fdc_phase(),
            })
            .collect()
    };

    MediaSnapshot {
        tape,
        disks,
        cartridge: None,
    }
}

#[cfg(feature = "debug")]
fn nv_text(key: &str, value: impl Into<String>) -> NamedValue {
    NamedValue {
        key: key.to_string(),
        value: DebugValue::Text(value.into()),
    }
}

#[cfg(feature = "debug")]
fn nv_bool(key: &str, value: bool) -> NamedValue {
    NamedValue {
        key: key.to_string(),
        value: DebugValue::Bool(value),
    }
}

#[cfg(feature = "debug")]
/// Machine-agnostic overlay chip snapshot (`chip_id: "overlay"`) consumed
/// by the on-screen `--show-overlay` GUI panel -- same generic field
/// vocabulary as `cpc-adapter`'s own `generic_overlay_chip_snapshot`
/// (`memory_summary`/`fdc_phase`/`disk_motor`/`tape_motor` +
/// `tape_waveform` blob), letting the host render one uniform panel set
/// without per-machine branching. Fields are omitted (not defaulted to a
/// placeholder) when this model/config has nothing to report -- e.g. no
/// `fdc_phase`/`disk_motor` off `Model::Spectrum2A3`, no `tape_motor` with
/// no tape installed.
fn nv_u64(key: &str, value: u64) -> NamedValue {
    NamedValue {
        key: key.to_string(),
        value: DebugValue::U64(value),
    }
}

#[cfg(feature = "debug")]
fn generic_overlay_chip_snapshot(record: &InstanceRecord) -> ChipSnapshot {
    let mut fields = Vec::new();
    if let Some(summary) = record.machine.overlay_memory_summary() {
        fields.push(nv_text("memory_summary", summary));
    }
    if let Some(phase) = record.machine.overlay_fdc_phase() {
        fields.push(nv_text("fdc_phase", phase));
    }
    if let Some(motor) = record.machine.overlay_disk_motor() {
        fields.push(nv_bool("disk_motor", motor));
    }
    if let Some(playback) = record.machine.tape_playback_state() {
        fields.push(nv_bool("tape_motor", playback.playing));
        fields.push(nv_u64("tape_position", playback.position as u64));
        fields.push(nv_u64("tape_total", playback.events as u64));
    }
    if let Some(edge_cycles) = record.machine.tape_cycles_until_next_edge() {
        fields.push(nv_u64("tape_edge_cycles", u64::from(edge_cycles)));
    }
    let pulse_width_bytes = record
        .machine
        .overlay_tape_pulse_widths()
        .iter()
        .flat_map(|width| width.to_le_bytes())
        .collect();
    ChipSnapshot {
        chip_id: "overlay".to_string(),
        fields,
        blobs: vec![
            BinaryBlob {
                key: "tape_waveform".to_string(),
                bytes: record.machine.overlay_tape_waveform(),
            },
            BinaryBlob {
                key: "tape_pulse_widths".to_string(),
                bytes: pulse_width_bytes,
            },
        ],
    }
}

fn spectrum_combo_table() -> &'static [(&'static str, (ZxSpectrumKey, ZxSpectrumKey))] {
    use ZxSpectrumKey::*;
    &[
        ("Exclamation", (SymShift, Digit1)),
        ("At", (SymShift, Digit2)),
        ("Hash", (SymShift, Digit3)),
        ("Dollar", (SymShift, Digit4)),
        ("Percent", (SymShift, Digit5)),
        ("Ampersand", (SymShift, Digit6)),
        ("Apostrophe", (SymShift, Digit7)),
        ("LeftParen", (SymShift, Digit8)),
        ("RightParen", (SymShift, Digit9)),
        ("Underscore", (SymShift, Digit0)),
        // Probed on the 48K ROM with Symbol Shift + the key in L mode.
        ("LessEqual", (SymShift, Q)),
        ("NotEqual", (SymShift, W)),
        ("GreaterEqual", (SymShift, E)),
        ("LessThan", (SymShift, R)),
        ("GreaterThan", (SymShift, T)),
        ("DoubleQuote", (SymShift, P)),
        ("Quote", (SymShift, P)),
        ("Semicolon", (SymShift, O)),
        ("Colon", (SymShift, Z)),
        ("Pound", (SymShift, X)),
        ("Question", (SymShift, C)),
        ("Caret", (SymShift, H)),
        ("Minus", (SymShift, J)),
        ("Plus", (SymShift, K)),
        ("Equals", (SymShift, L)),
        ("Slash", (SymShift, V)),
        ("Asterisk", (SymShift, B)),
        ("Comma", (SymShift, N)),
        ("Period", (SymShift, M)),
        ("Delete", (CapsShift, Digit0)),
    ]
}

/// The keys the ROM types in extended mode (Caps Shift + Symbol Shift, let go, then Symbol Shift + the key), by the key
/// that follows the shifts. Probed on the 48K ROM: A is `~`, S `|`, D backslash, F `{`, G `}`, Y `[`, U `]` and P the
/// copyright sign.
fn spectrum_extended_table() -> &'static [(&'static str, ZxSpectrumKey)] {
    use ZxSpectrumKey::*;
    &[
        ("Tilde", A),
        ("Pipe", S),
        ("Backslash", D),
        ("LeftBrace", F),
        ("RightBrace", G),
        ("LeftBracket", Y),
        ("RightBracket", U),
        ("Copyright", P),
    ]
}

fn spectrum_extended_from_name(name: &str) -> Option<ZxSpectrumKey> {
    spectrum_extended_table()
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, key)| *key)
}

fn spectrum_combo_from_name(name: &str) -> Option<(ZxSpectrumKey, ZxSpectrumKey)> {
    spectrum_combo_table()
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, value)| *value)
}

/// Every key name this machine's `KeyEvent` accepts -- built from the same
/// tables the event handler looks names up in, so the list cannot drift.
fn key_names() -> Vec<adapter_api::MachineKeyInfo> {
    let mut infos = adapter_api::key_infos(
        spectrum_key_table()
            .iter()
            .map(|(name, _)| *name)
            .chain(spectrum_combo_table().iter().map(|(name, _)| *name))
            .chain(spectrum_extended_table().iter().map(|(name, _)| *name))
            .chain(JOYSTICK_KEYS.iter().map(|(name, _)| *name))
            .chain([BUTTON_KEY, RECORD_KEY]),
    );
    adapter_api::set_key_chars(&mut infos, SPECTRUM_CHARS);
    infos
}

/// The ASCII character each key types on a real Spectrum (its Symbol Shift
/// legends), for the host's symbolic keyboard layout. `LessEqual`/
/// `GreaterEqual`/`Quote` have no single character of their own.
const SPECTRUM_CHARS: &[(&str, &str)] = &[
    ("Space", " "),
    ("Exclamation", "!"),
    ("At", "@"),
    ("Hash", "#"),
    ("Dollar", "$"),
    ("Percent", "%"),
    ("Ampersand", "&"),
    ("Apostrophe", "'"),
    ("LeftParen", "("),
    ("RightParen", ")"),
    ("Underscore", "_"),
    ("LessThan", "<"),
    ("GreaterThan", ">"),
    ("Question", "?"),
    ("LeftBracket", "["),
    ("RightBracket", "]"),
    ("Tilde", "~"),
    ("Pipe", "|"),
    ("Backslash", "\\"),
    ("LeftBrace", "{"),
    ("RightBrace", "}"),
    ("Caret", "^"),
    ("Pound", "\u{a3}"),
    ("Copyright", "\u{a9}"),
    ("DoubleQuote", "\""),
    ("Semicolon", ";"),
    ("Colon", ":"),
    ("Minus", "-"),
    ("Plus", "+"),
    ("Equals", "="),
    ("Slash", "/"),
    ("Asterisk", "*"),
    ("Comma", ","),
    ("Period", "."),
];

/// The button of the fitted interface: the Multiface's, the +D's and DISCiPLE's snapshot button, the Beta 128's magic button.
const BUTTON_KEY: &str = "InterfaceButton";
/// Starts an RZX recording from here; a snapshot save to a `.rzx` file ends it.
const RECORD_KEY: &str = "RzxRecord";

/// Joystick-only key names (`[pads]` and `[keys]` can bind to these): each
/// drives the joystick the `joystick_type` option selected (Kempston, Fuller,
/// or the Sinclair/Cursor keyboard-wired ones) without pressing the matching
/// cursor key as the arrow keys do. The second field is the arrow-key/Space
/// name the handler's joystick tables are written in.
const JOYSTICK_KEYS: [(&str, &str); 5] = [
    ("Joy1Up", "ArrowUp"),
    ("Joy1Down", "ArrowDown"),
    ("Joy1Left", "ArrowLeft"),
    ("Joy1Right", "ArrowRight"),
    ("Joy1Fire1", "Space"),
];

fn joystick_key_alias(name: &str) -> Option<&'static str> {
    JOYSTICK_KEYS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, alias)| *alias)
}

fn spectrum_key_table() -> &'static [(&'static str, ZxSpectrumKey)] {
    use ZxSpectrumKey::*;
    &[
        ("KeyA", A),
        ("KeyB", B),
        ("KeyC", C),
        ("KeyD", D),
        ("KeyE", E),
        ("KeyF", F),
        ("KeyG", G),
        ("KeyH", H),
        ("KeyI", I),
        ("KeyJ", J),
        ("KeyK", K),
        ("KeyL", L),
        ("KeyM", M),
        ("KeyN", N),
        ("KeyO", O),
        ("KeyP", P),
        ("KeyQ", Q),
        ("KeyR", R),
        ("KeyS", S),
        ("KeyT", T),
        ("KeyU", U),
        ("KeyV", V),
        ("KeyW", W),
        ("KeyX", X),
        ("KeyY", Y),
        ("KeyZ", Z),
        ("Digit0", Digit0),
        ("Digit1", Digit1),
        ("Digit2", Digit2),
        ("Digit3", Digit3),
        ("Digit4", Digit4),
        ("Digit5", Digit5),
        ("Digit6", Digit6),
        ("Digit7", Digit7),
        ("Digit8", Digit8),
        ("CapsShift", CapsShift),
        ("ShiftLeft", CapsShift),
        ("ShiftRight", CapsShift),
        ("shift", CapsShift),
        ("SymShift", SymShift),
        ("SymbolShift", SymShift),
        ("symbol_shift", SymShift),
        ("Digit9", Digit9),
        ("Space", Space),
        ("Enter", Enter),
        ("ArrowLeft", Digit5),
        ("ArrowDown", Digit6),
        ("ArrowUp", Digit7),
        ("ArrowRight", Digit8),
    ]
}

fn spectrum_key_from_name(name: &str) -> Option<ZxSpectrumKey> {
    spectrum_key_table()
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, value)| *value)
}

fn kempston_button_from_name(name: &str) -> Option<KempstonButton> {
    use KempstonButton::*;

    Some(match name {
        "ArrowRight" => Right,
        "ArrowLeft" => Left,
        "ArrowDown" => Down,
        "ArrowUp" => Up,
        "Space" => Fire,
        _ => return None,
    })
}

fn fuller_button_from_name(name: &str) -> Option<FullerButton> {
    use FullerButton::*;

    Some(match name {
        "ArrowRight" => Right,
        "ArrowLeft" => Left,
        "ArrowDown" => Down,
        "ArrowUp" => Up,
        "Space" => Fire,
        _ => return None,
    })
}

fn keyboard_joystick_key(joystick: JoystickType, key_name: &str) -> Option<ZxSpectrumKey> {
    use ZxSpectrumKey::*;

    Some(match (joystick, key_name) {
        (JoystickType::Sinclair1, "ArrowLeft") => Digit1,
        (JoystickType::Sinclair1, "ArrowRight") => Digit2,
        (JoystickType::Sinclair1, "ArrowDown") => Digit3,
        (JoystickType::Sinclair1, "ArrowUp") => Digit4,
        (JoystickType::Sinclair1, "Space") => Digit5,

        (JoystickType::Sinclair2, "ArrowLeft") => Digit6,
        (JoystickType::Sinclair2, "ArrowRight") => Digit7,
        (JoystickType::Sinclair2, "ArrowDown") => Digit8,
        (JoystickType::Sinclair2, "ArrowUp") => Digit9,
        (JoystickType::Sinclair2, "Space") => Digit0,

        (JoystickType::Cursor, "ArrowLeft") => Digit5,
        (JoystickType::Cursor, "ArrowDown") => Digit6,
        (JoystickType::Cursor, "ArrowUp") => Digit7,
        (JoystickType::Cursor, "ArrowRight") => Digit8,
        (JoystickType::Cursor, "Space") => Digit0,

        (JoystickType::Kempston, _) | (JoystickType::Fuller, _) => return None,
        _ => return None,
    })
}

fn mouse_button_from_host(button: HostMouseButton) -> Option<MouseButton> {
    match button {
        HostMouseButton::Left => Some(MouseButton::Left),
        HostMouseButton::Right => Some(MouseButton::Right),
        HostMouseButton::Middle => Some(MouseButton::Middle),
        HostMouseButton::Other(_) => None,
    }
}

/// Most key events kept waiting behind an extended-mode key.
const PENDING_KEYS_MAX: usize = 1024;

/// A key event from the host. While an extended-mode key is being typed (a few frames) the others wait their turn, so
/// the characters of a paste arrive in order.
fn apply_key_event(record: &mut InstanceRecord, key: &str, pressed: bool) {
    if !pressed
        && spectrum_extended_from_name(key).is_some_and(|base| record.extended.is_current(base))
    {
        apply_key_now(record, key, pressed);
    } else if record.extended.busy() || record.key_wait > 0 || !record.pending_keys.is_empty() {
        if record.pending_keys.len() < PENDING_KEYS_MAX {
            record.pending_keys.push_back((key.to_string(), pressed));
        }
    } else {
        apply_key_now(record, key, pressed);
    }
}

/// Time passed (`cycles` T-states): moves the extended-mode sequence on and plays the events that waited for it.
fn advance_keys(record: &mut InstanceRecord, cycles: u32) {
    record.extended.advance(&mut record.machine, cycles);
    record.key_wait = record.key_wait.saturating_sub(cycles);
    // A release of the extended key being typed goes through at once; everything else waits while one is typed.
    while let Some((key, pressed)) = record.pending_keys.front() {
        let ends_current = !*pressed
            && spectrum_extended_from_name(key)
                .is_some_and(|base| record.extended.is_current(base));
        if !ends_current && (record.extended.busy() || record.key_wait > 0) {
            break;
        }
        let Some((key, pressed)) = record.pending_keys.pop_front() else {
            break;
        };
        apply_key_now(record, &key, pressed);
        if !ends_current {
            record.key_wait = extended::STEP_TSTATES;
        }
    }
}

fn apply_key_now(record: &mut InstanceRecord, key: &str, pressed: bool) {
    if adapter_api::normalize_key_name(key) == adapter_api::normalize_key_name(BUTTON_KEY) {
        if pressed {
            record.machine.press_button();
        }
        return;
    }
    if adapter_api::normalize_key_name(key) == adapter_api::normalize_key_name(RECORD_KEY) {
        if pressed {
            match record.machine.start_rzx_recording() {
                Ok(()) => eprintln!("RZX recording started: save a snapshot as .rzx to end it"),
                Err(error) => eprintln!("{error}"),
            }
        }
        return;
    }
    if let Some(base) = spectrum_extended_from_name(key) {
        if pressed {
            record.extended.press(&mut record.machine, base);
        } else {
            record.extended.release(&mut record.machine, base);
        }
        return;
    }
    if let Some((modifier, base)) = spectrum_combo_from_name(key) {
        for emulated_key in [modifier, base] {
            if pressed {
                record.machine.press_key(emulated_key);
            } else {
                record.machine.release_key(emulated_key);
            }
        }
    } else if let Some(key) = spectrum_key_from_name(key) {
        if pressed {
            record.machine.press_key(key);
        } else {
            record.machine.release_key(key);
        }
    }

    // The arrow keys and Space double as the joystick; `Joy1*` names reach
    // the same joystick tables without touching the keyboard.
    let key = joystick_key_alias(key).unwrap_or(key);
    match record.machine.joystick_type() {
        JoystickType::Kempston => {
            if let Some(button) = kempston_button_from_name(key) {
                if pressed {
                    record.machine.press_kempston(button);
                } else {
                    record.machine.release_kempston(button);
                }
            }
        }
        joystick @ (JoystickType::Sinclair1 | JoystickType::Sinclair2 | JoystickType::Cursor) => {
            if let Some(key) = keyboard_joystick_key(joystick, key) {
                if pressed {
                    record.machine.press_key(key);
                } else {
                    record.machine.release_key(key);
                }
            }
        }
        JoystickType::Fuller => {
            if let Some(button) = fuller_button_from_name(key) {
                if pressed {
                    record.machine.press_fuller(button);
                } else {
                    record.machine.release_fuller(button);
                }
            }
        }
    }
}

#[cfg(feature = "debug")]
fn register_snapshot(registers: Vec<(&'static str, u64)>) -> RegisterSnapshot {
    let registers = registers
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "main".to_string(),
            name: name.to_string(),
            value,
            width_bits: inferred_width_bits(value),
        })
        .collect();

    RegisterSnapshot {
        cpu_family: CpuFamily::Z80,
        registers,
        flags: Vec::new(),
    }
}

#[cfg(feature = "debug")]
fn inferred_width_bits(value: u64) -> u16 {
    if value <= u8::MAX as u64 {
        8
    } else if value <= u16::MAX as u64 {
        16
    } else if value <= u32::MAX as u64 {
        32
    } else {
        64
    }
}

fn ram_bank_from_space(space: &str) -> Result<u8, String> {
    let value = space
        .strip_prefix("ram-bank:")
        .ok_or_else(|| format!("unsupported memory space {space:?}"))?
        .parse::<u8>()
        .map_err(|_| format!("invalid RAM bank memory space {space:?}"))?;
    if value >= 8 {
        return Err(format!("RAM bank out of range: {value}"));
    }
    Ok(value)
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(record.machine.clock_hz())),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(record.machine.frame_hz())),
        MachineCommand::RequestInterrupt => {
            record.machine.request_interrupt();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let cycles = record.machine.step();
            advance_keys(record, cycles);
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: record.machine.pc(),
                halted: record.machine.halted(),
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.halted())),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(record.machine.pc())),
        MachineCommand::Reset => {
            record.extended.clear(&mut record.machine);
            record.pending_keys.clear();
            record.key_wait = 0;
            record.machine.reset();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ReadMemory {
            address,
            len,
            space,
        } => Ok(MachineResponse::Memory(read_space(
            &record.machine,
            space.as_deref(),
            address,
            len,
        )?)),
        MachineCommand::WriteMemory {
            address,
            bytes,
            space,
        } => {
            let written = match space {
                None => record.machine.load(address, &bytes),
                Some(space) => {
                    let bank = ram_bank_from_space(&space)?;
                    record
                        .machine
                        .write_ram_bank(bank, address.try_into().unwrap(), &bytes)
                }
            };
            Ok(MachineResponse::BytesWritten(written as u32))
        }
        MachineCommand::LoadBytes { address, bytes } => {
            let written = record.machine.load(address, &bytes);
            Ok(MachineResponse::BytesWritten(written as u32))
        }
        MachineCommand::SetPc { address } => {
            record.machine.set_pc(address);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.machine.save_state())),
        MachineCommand::SaveSnapshot { extension } => {
            let extension = extension.to_ascii_lowercase();
            if extension == "rzx" {
                // Ends the recording and returns the file.
                return Ok(MachineResponse::SnapshotBlob(
                    record.machine.finish_rzx_recording()?,
                ));
            }
            Ok(MachineResponse::SnapshotBlob(save_snapshot_bytes(
                record, &extension,
            )?))
        }
        MachineCommand::LoadState { bytes } => {
            record.machine.load_state(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia {
            slot,
            kind,
            name,
            bytes,
            options,
        } => {
            attach_media(slot, record, kind, name, bytes, options)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia { slot } => match slot {
            adapter_api::MediaSlot::Tape => {
                record.machine.eject_tape();
                Ok(MachineResponse::Ack)
            }
            adapter_api::MediaSlot::Disk { drive } => {
                let drive = disk_drive(drive)?;
                if std::mem::take(&mut record.on_interface[drive]) {
                    record.machine.eject_media(drive);
                } else if drive < 2 {
                    record.machine.eject_disk_from(drive);
                }
                record.disk_attached[drive] = false;
                record.disk_image_id[drive] = None;
                Ok(MachineResponse::Ack)
            }
            other => Err(format!(
                "nothing to eject from slot {other:?} on the zx-spectrum adapter (tape or a disk drive)"
            )),
        },
        MachineCommand::ExportDisk {
            drive,
            only_if_modified,
        } => {
            let drive = disk_drive(drive)?;
            has_drive(record, drive)?;
            let image = if record.on_interface[drive] {
                if only_if_modified {
                    record.machine.modified_media_image(drive)
                } else {
                    record.machine.media_image(drive)
                }
            } else if drive >= 2 {
                None
            } else if only_if_modified {
                record.machine.take_modified_disk_image_of(drive)
            } else {
                record.machine.disk_in(drive).map(dsk::Disk::to_bytes)
            };
            Ok(MachineResponse::DiskImage(image))
        }
        MachineCommand::MarkDiskSaved { drive } => {
            let drive = disk_drive(drive)?;
            has_drive(record, drive)?;
            if record.on_interface[drive] {
                record.machine.mark_media_saved(drive);
            } else if drive < 2 {
                record.machine.mark_disk_saved_in(drive);
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ExportTape { format } => {
            let Some(tape) = record.machine.recorded_tape() else {
                return Ok(MachineResponse::TapeImage(None));
            };
            let image = match format.to_ascii_lowercase().as_str() {
                "tzx" => zx_tape::write_tzx(&tape),
                "voc" => zx_tape::write_voc(&tape, 44_100)
                    .map_err(|e| format!("cannot write the recording as .voc: {e}"))?,
                other => {
                    return Err(format!(
                        "unsupported tape format \"{other}\" (expected tzx or voc)"
                    ));
                }
            };
            Ok(MachineResponse::TapeImage(Some(image)))
        }
        MachineCommand::Freeze
        | MachineCommand::ExportCartridge
        | MachineCommand::ExportPrinter => {
            Err("unsupported: the zx-spectrum has no freezer or writable cartridge".to_string())
        }
        MachineCommand::GetMediaSnapshot => {
            Ok(MachineResponse::MediaSnapshot(media_snapshot(record)))
        }
        MachineCommand::SetBorder { enabled } => {
            record.machine.set_border(enabled);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::KeyEvent { key, pressed } => {
            apply_key_event(record, &key, pressed);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseMotion { dx, dy } => {
            record.machine.move_mouse(dx, dy);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            if let Some(button) = mouse_button_from_host(button) {
                if pressed {
                    record.machine.press_mouse_button(button);
                } else {
                    record.machine.release_mouse_button(button);
                }
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseWheel { delta } => {
            record.machine.scroll_mouse(delta);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::WriteIo { port, value } => {
            record.machine.write_port(port, value);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SetPortWatches { watches } => {
            record.machine.set_port_watches(
                watches
                    .into_iter()
                    .map(|w| machine::PortWatch {
                        port: w.port,
                        mask: w.mask,
                        on_read: w.on_read,
                        on_write: w.on_write,
                    })
                    .collect(),
            );
            Ok(MachineResponse::Ack)
        }
        // the frame length is the metadata's, fixed
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => Err("unsupported: GetFrameRate".to_string()),
        MachineCommand::TakePortHit => Ok(MachineResponse::PortHit(
            record
                .machine
                .take_port_hit()
                .map(|hit| adapter_api::PortHitInfo {
                    port: hit.port,
                    value: hit.value,
                    write: hit.write,
                }),
        )),
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record.machine.render_frame().ok_or_else(|| {
                format!("render_frame unavailable for {}", record.kind.machine_id())
            })?;
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::AxisEvent { .. } => Err("this machine has no analogue axes".to_string()),
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: record.machine.audio_channels(),
            sample_rate: AUDIO_SAMPLE_RATE,
            samples: record.machine.drain_audio(),
        }),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => {
            let response = handle_debug_command(record, command)?;
            Ok(MachineResponse::Debug(response))
        }
    }
}

/// Bytes of the CPU's memory or of an add-on's own; past its end such a space reads 0xFF.
fn read_space(
    machine: &ZxSpectrum,
    space: Option<&str>,
    address: u64,
    len: u32,
) -> Result<Vec<u8>, String> {
    let Some(space) = space.filter(|name| *name != "cpu") else {
        return Ok((0..len)
            .map(|offset| machine.read_memory(address.wrapping_add(offset.into())))
            .collect());
    };
    let (_, memory) = machine
        .debug_memories()
        .into_iter()
        .find(|(name, _)| cfg!(feature = "debug") && *name == space)
        .ok_or_else(|| format!("no memory space \"{space}\" with what is fitted"))?;
    Ok((0..u64::from(len))
        .map(|offset| {
            usize::try_from(address.wrapping_add(offset))
                .ok()
                .and_then(|at| memory.get(at))
                .copied()
                .unwrap_or(0xFF)
        })
        .collect())
}

#[cfg(feature = "debug")]
fn handle_debug_command(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        DebugCommand::Layers => Ok(DebugResponse::Names(Vec::new())),
        DebugCommand::HideLayers { hidden } => {
            adapter_api::layer_bits(&[], &hidden).map(|_| DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .write_log_mut()
                .enable(&zx_spectrum::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            zx_spectrum::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        #[cfg(not(feature = "debug"))]
        DebugCommand::SetWriteLog { .. }
        | DebugCommand::TakeWriteLog
        | DebugCommand::WriteLogChips => Err("no write log in this build".to_string()),
        DebugCommand::Pause => {
            record.paused = true;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::Resume => {
            record.paused = false;
            Ok(DebugResponse::Ack)
        }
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
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(register_snapshot(
            record.machine.registers(),
        ))),
        DebugCommand::SetRegister { name, value } => {
            record.machine.set_register(&name, value)?;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetAddressSpaces => {
            let mut spaces = vec![AddressSpaceInfo {
                name: "cpu".to_string(),
                addr_width_bits: 16,
                bank_context: Vec::new(),
            }];
            if cfg!(feature = "debug") {
                for (name, bytes) in record.machine.debug_memories() {
                    spaces.push(AddressSpaceInfo {
                        name: name.to_string(),
                        addr_width_bits: bytes.len().next_power_of_two().trailing_zeros() as u8,
                        bank_context: Vec::new(),
                    });
                }
            }
            Ok(DebugResponse::AddressSpaces(spaces))
        }
        DebugCommand::ReadMemory {
            address,
            len,
            space,
        } => Ok(DebugResponse::Memory(read_space(
            &record.machine,
            space.as_deref(),
            address,
            len,
        )?)),
        DebugCommand::WriteMemory {
            address,
            bytes,
            space,
        } => {
            if let Some(name) = space.filter(|name| name != "cpu") {
                return Err(format!("the memory space \"{name}\" is read only"));
            }
            record.machine.load(address, &bytes);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let mut cursor = start.unwrap_or(record.machine.pc());
            let mut out = Vec::with_capacity(lines as usize);
            for _ in 0..lines {
                let raw: Vec<u8> = (0..4u16)
                    .map(|offset| {
                        record
                            .machine
                            .read_memory(cursor.wrapping_add(offset.into()))
                    })
                    .collect();
                let (text, consumed) = z80::disassemble::disassemble(&raw);
                let consumed = consumed.clamp(1, 4);
                out.push(DisassemblyLine {
                    address: cursor,
                    bytes: raw[..consumed].to_vec(),
                    text,
                });
                cursor = cursor.wrapping_add((consumed as u16).into());
            }
            Ok(DebugResponse::Disassembly(out))
        }
        DebugCommand::GetMediaSnapshot => Ok(DebugResponse::MediaSnapshot(media_snapshot(record))),
        DebugCommand::GetChipSnapshots => {
            let mut chips = vec![generic_overlay_chip_snapshot(record)];
            chips.extend(
                cfg!(feature = "debug")
                    .then(|| record.machine.chip_dumps())
                    .into_iter()
                    .flatten()
                    .map(|(id, fields, registers)| {
                        let chip = ChipSnapshot::new(id, fields);
                        match registers.is_empty() {
                            true => chip,
                            false => chip.with_blob("registers", registers),
                        }
                    }),
            );
            Ok(DebugResponse::ChipSnapshots(chips))
        }
        DebugCommand::OnCpu { cpu, command } => {
            if cpu == "main" {
                handle_debug_command(record, *command)
            } else {
                Err(format!(
                    "unknown cpu \"{cpu}\" (this machine has only \"main\")"
                ))
            }
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(MachineMetadata {
            machine_id: record.kind.machine_id().to_string(),
            model: Some(record.kind.machine_id().to_string()),
            region: Some(record.region.clone()),
            notes: vec!["external machine adapter v1".to_string()],
            bitmap_palette: bitmap_palette(),
            bitmap_defaults: Some(bitmap_defaults()),
            ..MachineMetadata::default()
        })),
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
            profiles: machine_profiles(),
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
        let record = state
            .instances
            .remove(&instance)
            .ok_or_else(|| format!("unknown machine instance handle {instance}"))?;
        drop(state);
        write_printout(&record)
    })
}

fn adapter_instance_call(
    instance: MachineInstanceHandle,
    request: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || handle_instance_call(instance, request))
}

fn adapter_step_v1(instance: MachineInstanceHandle) -> u32 {
    adapter_step_frame(instance).0
}

/// One instruction, and whether the video frame ended in it.
fn adapter_step_frame(instance: MachineInstanceHandle) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        // A crashed machine idles like a halted CPU; 0 would spin the host.
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || adapter_step_inner(instance))
}

fn adapter_step_inner(instance: MachineInstanceHandle) -> (u32, bool) {
    let Ok(mut state) = state().lock() else {
        return (0, false);
    };
    match state.instances.get_mut(&instance) {
        Some(record) => {
            let cycles = record.machine.step();
            advance_keys(record, cycles);
            (cycles, record.machine.take_frame_end())
        }
        None => (0, false),
    }
}

fn adapter_halted_v1(instance: MachineInstanceHandle) -> u8 {
    if adapter_api::guard::has_crashed() {
        return 1;
    }
    adapter_api::guard::guarded("halted", 1, || adapter_halted_inner(instance))
}

fn adapter_halted_inner(instance: MachineInstanceHandle) -> u8 {
    let Ok(state) = state().lock() else {
        return 1;
    };
    match state.instances.get(&instance) {
        Some(record) => u8::from(record.machine.halted()),
        None => 1,
    }
}

fn adapter_pc_wide_v1(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || adapter_pc_inner(instance))
}

fn adapter_pc_inner(instance: MachineInstanceHandle) -> u64 {
    let Ok(state) = state().lock() else {
        return 0;
    };
    match state.instances.get(&instance) {
        Some(record) => record.machine.pc(),
        None => 0,
    }
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_halted_v1(instance) != 0
}

static ADAPTER: FnAdapter = FnAdapter {
    id: ADAPTER_ID,
    version: ADAPTER_VERSION,
    list_profiles: adapter_list_profiles,
    create_instance: adapter_create_instance,
    destroy_instance: adapter_destroy_instance,
    instance_call: adapter_instance_call,
    step: adapter_step_v1,
    halted: adapter_halted,
    pc: adapter_pc_wide_v1,
    step_frame: Some(adapter_step_frame),
    clone_instance: None,
};

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_dac_option_names_the_two_peripherals_and_refuses_others() {
        use zx_spectrum::dac::DacKind;
        assert_eq!(super::parse_dac("none"), Ok(None));
        assert_eq!(super::parse_dac("covox"), Ok(Some(DacKind::Covox)));
        assert_eq!(super::parse_dac("specdrum"), Ok(Some(DacKind::SpecDrum)));
        assert!(super::parse_dac("soundrive").is_err());
    }

    // Byte-level shims over the typed functions, so these tests still check what a message looks like serialised.
    use adapter_api::testkit::{RcCallResult, RcSlice, RcStatus, StatusCode};

    fn adapter_list_profiles_v1(req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes()).and_then(adapter_list_profiles),
        )
    }

    fn adapter_create_instance_v1(req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes()).and_then(adapter_create_instance),
        )
    }

    fn adapter_destroy_instance_v1(instance: MachineInstanceHandle) -> RcStatus {
        RcStatus {
            code: u32::from(adapter_destroy_instance(instance).is_err()),
        }
    }

    fn adapter_instance_call_v1(instance: MachineInstanceHandle, req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes())
                .and_then(|request| adapter_instance_call(instance, request)),
        )
    }
    #[test]
    fn every_typed_character_belongs_to_a_listed_key() {
        let mut infos = key_names();
        assert!(adapter_api::set_key_chars(&mut infos, SPECTRUM_CHARS).is_empty());
        let typed = |name: &str| {
            infos
                .iter()
                .find(|k| k.name == name)
                .map(|k| k.chars.clone())
        };
        assert_eq!(typed("Exclamation").as_deref(), Some("!"));
        assert_eq!(typed("DoubleQuote").as_deref(), Some("\""));
        // The extended-mode keys and the ones the ROM puts on Symbol Shift + C/H/X: typed by the symbolic layout.
        for (name, text) in [
            ("Backslash", "\\"),
            ("Pipe", "|"),
            ("LeftBrace", "{"),
            ("RightBrace", "}"),
            ("Tilde", "~"),
            ("LeftBracket", "["),
            ("RightBracket", "]"),
            ("Caret", "^"),
            ("Question", "?"),
        ] {
            assert_eq!(typed(name).as_deref(), Some(text), "{name}");
        }
        // No character is claimed by two keys.
        let all: String = infos.iter().map(|k| k.chars.as_str()).collect();
        let unique: std::collections::HashSet<char> = all.chars().collect();
        assert_eq!(all.chars().count(), unique.len(), "{all}");
    }

    #[test]
    fn key_names_list_everything_the_key_event_path_accepts() {
        let names = key_names();
        let listed: Vec<&str> = names.iter().map(|k| k.name.as_str()).collect();
        for expected in [
            "KeyA",
            "Digit5",
            "CapsShift",
            "SymShift",
            "Space",
            "Enter",
            "ArrowLeft",
            "Exclamation",
            "Delete",
            "Joy1Up",
            "Joy1Fire1",
        ] {
            assert!(
                listed.contains(&expected),
                "{expected} missing from {listed:?}"
            );
        }
        // Unique (ignoring case/underscores), and each entry matches its own name.
        let mut seen = std::collections::HashSet::new();
        for key in &names {
            assert!(
                seen.insert(adapter_api::normalize_key_name(&key.name)),
                "{}",
                key.name
            );
            assert!(key.matches(&key.name));
        }
        // The free aliases work: `a` finds KeyA.
        assert!(names.iter().any(|k| k.name == "KeyA" && k.matches("a")));
    }

    use super::*;

    fn payload(result: RcCallResult) -> Vec<u8> {
        assert_eq!(result.status.code, StatusCode::Ok as u32);
        // SAFETY: tests consume payload exactly once.
        result.payload.into_vec()
    }

    fn create_request(machine_id: &str) -> MachineCreateRequest {
        let kind = SpectrumKind::from_machine_id(machine_id).expect("known machine id");
        MachineCreateRequest {
            machine_id: machine_id.to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: vec![0; kind.rom_size()],
            }],
            options: Vec::new(),
        }
    }

    #[test]
    fn the_plus3_has_two_drives_and_the_others_none() {
        let disk = |name: &str, drive: u8| MachineCommand::AttachMedia {
            slot: adapter_api::MediaSlot::Disk { drive },
            kind: MediaKind::Disk,
            name: Some(name.to_string()),
            bytes: dsk::Disk::new(1).to_bytes(),
            options: Vec::new(),
        };
        let export = |drive: u8| MachineCommand::ExportDisk {
            drive,
            only_if_modified: false,
        };
        let create = create_machine(create_request("sinclair-zx-spectrum-2a3")).unwrap();
        let mut guard = state().lock().unwrap();
        let record = guard.instances.get_mut(&create.instance).unwrap();
        assert!(matches!(
            handle_machine_command(record, export(1)),
            Ok(MachineResponse::DiskImage(None))
        ));
        handle_machine_command(record, disk("a.dsk", 0)).unwrap();
        handle_machine_command(record, disk("b.dsk", 1)).unwrap();
        assert_eq!(record.disk_image_id[0].as_deref(), Some("a.dsk"));
        assert_eq!(record.disk_image_id[1].as_deref(), Some("b.dsk"));
        for drive in 0..2 {
            assert!(matches!(
                handle_machine_command(record, export(drive)),
                Ok(MachineResponse::DiskImage(Some(_)))
            ));
        }
        let snapshot = media_snapshot(record);
        assert_eq!(snapshot.disks.len(), 2);
        assert!(snapshot.disks.iter().all(|d| d.attached));
        // Ejecting B leaves A in; there is no drive C.
        handle_machine_command(
            record,
            MachineCommand::DetachMedia {
                slot: adapter_api::MediaSlot::Disk { drive: 1 },
            },
        )
        .unwrap();
        assert!(!record.disk_attached[1] && record.disk_attached[0]);
        assert!(matches!(
            handle_machine_command(record, export(1)),
            Ok(MachineResponse::DiskImage(None))
        ));
        assert!(handle_machine_command(record, disk("c.dsk", 2)).is_err());
        assert!(handle_machine_command(record, export(2)).is_err());
        assert!(
            handle_machine_command(record, MachineCommand::MarkDiskSaved { drive: 2 }).is_err()
        );
        assert!(matches!(
            handle_machine_command(record, MachineCommand::MarkDiskSaved { drive: 1 }),
            Ok(MachineResponse::Ack)
        ));
        guard.instances.remove(&create.instance);
        drop(guard);

        // A 48K has no controller to put a disk in, in either slot.
        let create = create_machine(create_request("sinclair-zx-spectrum")).unwrap();
        let mut guard = state().lock().unwrap();
        let record = guard.instances.get_mut(&create.instance).unwrap();
        assert!(handle_machine_command(record, disk("a.dsk", 0)).is_err());
        assert!(handle_machine_command(record, disk("b.dsk", 1)).is_err());
        guard.instances.remove(&create.instance);
    }

    #[test]
    fn joystick_key_names_reach_every_joystick_type_through_the_arrow_tables() {
        let alias = |name| joystick_key_alias(name).expect(name);
        assert_eq!(
            kempston_button_from_name(alias("Joy1Left")),
            Some(KempstonButton::Left)
        );
        assert_eq!(
            kempston_button_from_name(alias("Joy1Fire1")),
            Some(KempstonButton::Fire)
        );
        assert_eq!(
            fuller_button_from_name(alias("Joy1Up")),
            Some(FullerButton::Up)
        );
        assert_eq!(
            keyboard_joystick_key(JoystickType::Sinclair1, alias("Joy1Right")),
            Some(ZxSpectrumKey::Digit2)
        );
        assert_eq!(
            keyboard_joystick_key(JoystickType::Cursor, alias("Joy1Fire1")),
            Some(ZxSpectrumKey::Digit0)
        );
        // They are joystick-only: no keyboard key answers to these names.
        assert!(spectrum_key_from_name("Joy1Left").is_none());
        assert!(spectrum_combo_from_name("Joy1Left").is_none());
        assert!(joystick_key_alias("KeyA").is_none());
    }

    #[test]
    fn punctuation_names_map_to_symbol_shift_combinations() {
        assert_eq!(
            spectrum_combo_from_name("Semicolon"),
            Some((ZxSpectrumKey::SymShift, ZxSpectrumKey::O))
        );
        assert_eq!(
            spectrum_combo_from_name("Delete"),
            Some((ZxSpectrumKey::CapsShift, ZxSpectrumKey::Digit0))
        );
        assert_eq!(
            spectrum_key_from_name("symbol_shift"),
            Some(ZxSpectrumKey::SymShift)
        );
    }

    #[test]
    fn list_profiles_returns_all_spectrum_models() {
        let req = adapter_api::ListProfilesRequest {
            include_experimental: false,
        };
        let req_bytes = adapter_api::encode_message(&req).expect("encode request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let result = { adapter_list_profiles_v1(RcSlice::from_bytes(&req_bytes)) };
        let bytes = payload(result);
        let response: adapter_api::ListProfilesResponse =
            adapter_api::decode_message(&bytes).expect("decode response");

        let ids: Vec<String> = response
            .profiles
            .into_iter()
            .map(|p| p.machine_id)
            .collect();
        assert_eq!(
            ids,
            vec![
                "sinclair-zx-spectrum",
                "sinclair-zx-spectrum-128",
                "sinclair-zx-spectrum-2a3"
            ]
        );
    }

    #[test]
    fn create_instance_and_get_pc_round_trip() {
        let create_req = adapter_api::encode_message(&create_request("sinclair-zx-spectrum"))
            .expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create_payload = payload(create_result);
        let create: MachineCreateResponse =
            adapter_api::decode_message(&create_payload).expect("decode create response");

        let call_req = MachineInstanceCallRequest {
            command: MachineCommand::GetPc,
        };
        let call_req_bytes = adapter_api::encode_message(&call_req).expect("encode call request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let call_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&call_req_bytes)) };
        let call_payload = payload(call_result);
        let call: MachineInstanceCallResponse =
            adapter_api::decode_message(&call_payload).expect("decode call response");

        assert_eq!(call.response, MachineResponse::Pc(0));

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }

    #[test]
    fn set_controls_and_snapshot_save_round_trip() {
        let create_req = adapter_api::encode_message(&create_request("sinclair-zx-spectrum"))
            .expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create_payload = payload(create_result);
        let create: MachineCreateResponse =
            adapter_api::decode_message(&create_payload).expect("decode create response");

        {
            let command = MachineCommand::SetBorder { enabled: false };
            let req = adapter_api::encode_message(&MachineInstanceCallRequest { command })
                .expect("encode command request");
            // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
            let result = { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&req)) };
            let payload = payload(result);
            let response: MachineInstanceCallResponse =
                adapter_api::decode_message(&payload).expect("decode command response");
            assert!(matches!(response.response, MachineResponse::Ack));
        }

        let save_req = adapter_api::encode_message(&MachineInstanceCallRequest {
            command: MachineCommand::SaveSnapshot {
                extension: "z80".to_string(),
            },
        })
        .expect("encode snapshot save request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let save_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&save_req)) };
        let save_payload = payload(save_result);
        let save_response: MachineInstanceCallResponse =
            adapter_api::decode_message(&save_payload).expect("decode snapshot save response");
        let MachineResponse::SnapshotBlob(bytes) = save_response.response else {
            panic!("expected SnapshotBlob response");
        };
        assert!(!bytes.is_empty());

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }

    #[cfg(feature = "debug")]
    fn debug_chip_snapshots_expose_generic_overlay_chip_for_gui_panel() {
        let create_req = adapter_api::encode_message(&create_request("sinclair-zx-spectrum-2a3"))
            .expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create_payload = payload(create_result);
        let create: MachineCreateResponse =
            adapter_api::decode_message(&create_payload).expect("decode create response");

        let call_req = MachineInstanceCallRequest {
            command: MachineCommand::Debug(DebugCommand::GetChipSnapshots),
        };
        let call_req_bytes = adapter_api::encode_message(&call_req).expect("encode call request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let call_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&call_req_bytes)) };
        let call_payload = payload(call_result);
        let call: MachineInstanceCallResponse =
            adapter_api::decode_message(&call_payload).expect("decode call response");

        let MachineResponse::Debug(DebugResponse::ChipSnapshots(snapshots)) = call.response else {
            panic!("expected debug chip snapshots response");
        };
        let overlay = snapshots
            .iter()
            .find(|chip| chip.chip_id == "overlay")
            .expect("generic overlay snapshot for the --show-overlay GUI panel");
        assert!(
            overlay.fields.iter().any(|f| f.key == "memory_summary"),
            "Spectrum2A3 has real paging -- overlay must report a memory_summary"
        );
        assert!(
            overlay.fields.iter().any(|f| f.key == "fdc_phase"),
            "Spectrum2A3 has a real FDC -- overlay must report fdc_phase"
        );
        assert!(
            overlay.fields.iter().any(|f| f.key == "disk_motor"),
            "Spectrum2A3 has a real disk motor line -- overlay must report disk_motor"
        );
        assert!(
            overlay.blobs.iter().any(|b| b.key == "tape_waveform"),
            "overlay blobs must include the (empty, no tape installed) tape_waveform key"
        );

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }

    #[cfg(feature = "debug")]
    fn debug_chip_snapshots_generic_overlay_omits_disk_fields_on_48k() {
        let create_req = adapter_api::encode_message(&create_request("sinclair-zx-spectrum"))
            .expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create_payload = payload(create_result);
        let create: MachineCreateResponse =
            adapter_api::decode_message(&create_payload).expect("decode create response");

        let call_req = MachineInstanceCallRequest {
            command: MachineCommand::Debug(DebugCommand::GetChipSnapshots),
        };
        let call_req_bytes = adapter_api::encode_message(&call_req).expect("encode call request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let call_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&call_req_bytes)) };
        let call_payload = payload(call_result);
        let call: MachineInstanceCallResponse =
            adapter_api::decode_message(&call_payload).expect("decode call response");

        let MachineResponse::Debug(DebugResponse::ChipSnapshots(snapshots)) = call.response else {
            panic!("expected debug chip snapshots response");
        };
        let overlay = snapshots
            .iter()
            .find(|chip| chip.chip_id == "overlay")
            .expect("generic overlay snapshot for the --show-overlay GUI panel");
        assert!(
            !overlay.fields.iter().any(|f| f.key == "memory_summary"),
            "48K has no paging concept -- overlay must NOT report memory_summary"
        );
        assert!(
            !overlay.fields.iter().any(|f| f.key == "fdc_phase"),
            "48K has no FDC -- overlay must NOT report fdc_phase"
        );
        assert!(
            !overlay.fields.iter().any(|f| f.key == "disk_motor"),
            "48K has no disk motor -- overlay must NOT report disk_motor"
        );

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }
    #[cfg(feature = "debug")]
    /// Merged (every check kept): `debug_chip_snapshots_expose_generic_overlay_chip_for_gui_panel`, `debug_chip_snapshots_generic_overlay_omits_disk_fields_on_48k`.
    #[test]
    fn debug_chip_snapshots() {
        debug_chip_snapshots_expose_generic_overlay_chip_for_gui_panel();
        debug_chip_snapshots_generic_overlay_omits_disk_fields_on_48k();
    }

    /// `firmware.toml` (next to the adapter's `Cargo.toml`) tells `--firmware auto` which file fills which machine
    /// option. An entry naming an option this adapter does not declare as a file option can never apply: this is
    /// exactly how the C64/C128 manifest once matched nothing (`rom_kernal` against the declared `kernal`).
    #[test]
    fn firmware_toml_names_only_file_options_the_adapter_declares() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../firmware.toml");
        let text = std::fs::read_to_string(path).expect("the adapter's firmware.toml");
        let manifest: toml::Value = text.parse().expect("firmware.toml is valid TOML");
        let profiles = machine_profiles();
        let mut checked = 0;
        for entry in manifest["rom"].as_array().expect("[[rom]] entries") {
            let option = entry["option"].as_str().expect("option = \"..\"");
            for machine in entry["machines"].as_array().expect("machines = [..]") {
                let id = machine.as_str().expect("a machine id");
                // Another adapter of the adapter serves the machines this one does not.
                let Some(profile) = profiles.iter().find(|p| p.machine_id == id) else {
                    continue;
                };
                let declared: Vec<&str> = profile
                    .options
                    .iter()
                    .filter(|o| o.kind == adapter_api::MachineOptionKind::File)
                    .map(|o| o.key.as_str())
                    .collect();
                assert!(
                    declared.contains(&option),
                    "firmware.toml: \"{}\" names option \"{option}\" for {id}, which declares the file options {declared:?}",
                    entry["label"].as_str().unwrap_or("?")
                );
                checked += 1;
            }
        }
        assert!(
            checked > 0,
            "no firmware.toml entry applies to this adapter's machines"
        );
    }
}
