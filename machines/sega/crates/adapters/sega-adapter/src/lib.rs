//! The `genesis` machine adapter: profile, options and commands over the `genesis` machine crate. It is linked into the program and answers the host through `adapter_api::MachineAdapter`: an instance registry
//! behind a mutex, every entry point wrapped by `adapter_api::guard`, and the plain fast path for `step`/`halted`/`pc`.
//! The machine crate forbids `unsafe`.

#![cfg_attr(not(feature = "debug"), allow(unused_mut))]

use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse};
use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, FnAdapter, HostMouseButton, ListProfilesRequest,
    ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCommand, MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
#[cfg(feature = "debug")]
use adapter_api::{DisassemblyLine, RegisterField, RegisterSnapshot};
use genesis::{Config, Genesis, Region, Tmss};
use machine::Machine;

const MACHINE_ID: &str = "sega-genesis";
const SEGACD_ID: &str = "sega-cd";
const S32X_ID: &str = "sega-32x";
const ADAPTER_ID: &str = "retroclawd.genesis.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();

#[cfg(feature = "debug")]
mod mcd_debug;
#[cfg(feature = "debug")]
mod s32x_debug;

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: Genesis,
    machine_id: &'static str,
    breakpoints: Vec<u64>,
    diag_file: Option<std::path::PathBuf>,
    /// Where battery RAM is kept between sessions (only for a cartridge with battery RAM).
    sram_path: Option<std::path::PathBuf>,
    /// A Sega CD's internal backup RAM file, and what was loaded from it (saved again only when it changed).
    backup: Option<(std::path::PathBuf, Vec<u8>)>,
}

/// The most a battery RAM file may hold when it is read.
const MAX_SRAM_FILE: u64 = 1 << 20;

/// Where battery RAM goes when the option does not say: `saves/<name>-<hash>.srm` under the working directory (the same
/// place convention as the host's `states/` and `screenshots/`).
fn default_sram_path(header: &md_cart::Header, rom: &[u8]) -> std::path::PathBuf {
    let name: String = header
        .overseas_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(24)
        .collect();
    let mut hash = 0x811C_9DC5u32;
    for b in rom {
        hash = (hash ^ u32::from(*b)).wrapping_mul(0x0100_0193);
    }
    let name = if name.is_empty() {
        "game".to_string()
    } else {
        name
    };
    std::path::Path::new("saves").join(format!("{name}-{hash:08x}.srm"))
}

impl InstanceRecord {
    /// Writes battery RAM to its file (through a temporary file, so a crash never leaves half of one).
    fn save_sram(&mut self) {
        let (Some(path), Some((data, true))) = (&self.sram_path, self.machine.sram()) else {
            return;
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            let temp = path.with_extension("srm.tmp");
            std::fs::write(&temp, data)?;
            std::fs::rename(&temp, path)
        };
        match write() {
            Ok(()) => self.machine.mark_sram_saved(),
            Err(e) => eprintln!(
                "genesis: cannot save battery RAM to {}: {e}",
                path.display()
            ),
        }
    }

    /// Writes the stop report once, to the diagnostic file or stderr; saves battery RAM the guest has just locked.
    fn after_step(&mut self) {
        if self.machine.take_sram_flush() {
            self.save_sram();
        }
        if let Some(report) = self.machine.take_stop_report() {
            match &self.diag_file {
                Some(path) => {
                    if let Err(e) = std::fs::write(path, &report) {
                        eprintln!("genesis: cannot write {}: {e}", path.display());
                    }
                }
                None => eprintln!("genesis: {report}"),
            }
        }
    }
}

impl InstanceRecord {
    /// Writes the Sega CD's backup RAM to its file when the guest changed it.
    fn save_backup(&self) {
        let (Some((path, loaded)), Some(side)) = (&self.backup, sub_side(&self.machine)) else {
            return;
        };
        if side.backup_ram() == loaded.as_slice() {
            return;
        }
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            let temp = path.with_extension("brm.tmp");
            std::fs::write(&temp, side.backup_ram())?;
            std::fs::rename(&temp, path)
        };
        if let Err(e) = write() {
            eprintln!("segacd: cannot save backup RAM to {}: {e}", path.display());
        }
    }
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        self.save_backup();
        if self.machine.sram_dirty() {
            self.save_sram();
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

fn option(
    key: &str,
    kind: MachineOptionKind,
    default: Option<DebugValue>,
    description: &str,
) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind,
        default,
        required: false,
        description: description.to_string(),
    }
}

fn machine_profile() -> MachineProfile {
    MachineProfile {
        machine_id: MACHINE_ID.to_string(),
        display_name: "Sega Mega Drive / Genesis".to_string(),
        cpu_family: CpuFamily::M68k,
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
        options: vec![
            MachineOptionInfo {
                required: true,
                ..option(
                    "rom",
                    MachineOptionKind::File,
                    None,
                    "ROM image (.md, .gen, .bin, or an interleaved .smd dump)",
                )
            },
            option(
                "lock_on",
                MachineOptionKind::File,
                None,
                "A cartridge to lock onto a Sonic & Knuckles cartridge (Sonic 3 for the combined game): its ROM shows from $200000. Ignored unless the main cartridge is Sonic & Knuckles",
            ),
            adapter_api::ExecutionMode::option_defaulting(
                adapter_api::ExecutionMode::Accurate,
                "Execution policy: accurate (the default: the 68000's bus refresh, the Z80's accesses to the 68000's bus and the VDP's FIFO slots hold the 68000 up, as Genesis Plus GX and BlastEm do) or fast (none of these: slightly faster, and the way emulators without them behave, MAME among them)",
            ),
            option(
                "port1",
                MachineOptionKind::Enum {
                    choices: ["six", "three", "mouse", "none", "4way"]
                        .iter()
                        .map(|c| c.to_string())
                        .collect(),
                },
                Some(DebugValue::Text("six".to_string())),
                "What is plugged into controller port 1: a 6-button pad, a 3-button pad, a Sega Mouse (host mouse and buttons), nothing, or an EA 4 Way Play adapter (four pads on Joy1-Joy4; port 2 is its selector)",
            ),
            option(
                "port2",
                MachineOptionKind::Enum {
                    choices: ["six", "three", "mouse", "none", "menacer"]
                        .iter()
                        .map(|c| c.to_string())
                        .collect(),
                },
                Some(DebugValue::Text("six".to_string())),
                "What is plugged into controller port 2 (see port1; menacer is Sega's light gun: aim with the host mouse, the left button is the trigger)",
            ),
            option(
                "interlace_output",
                MachineOptionKind::Enum {
                    choices: ["field", "weave"].iter().map(|c| c.to_string()).collect(),
                },
                Some(DebugValue::Text("field".to_string())),
                "What interlace mode 2 shows: one field per frame (field, 224 lines, as Genesis Plus GX does) or both fields woven into a 448-line picture (weave)",
            ),
            option(
                "cheats",
                MachineOptionKind::Text,
                None,
                "Cheat codes separated by commas: Game Genie codes (XXXX-YYYY, patching a word of the ROM), AAAAAA:DDDD (a ROM word patch below $400000) and FFxxxx:DD or FFxxxx:DDDD (work RAM written once a frame, as an Action Replay does). The cartridges themselves: option cheat_cart",
            ),
            option(
                "cheat_cart",
                MachineOptionKind::File,
                None,
                "The program of a Game Genie or an Action Replay (32 KB, ggenie.bin or areplay.bin): the cartridge sits in that device, whose menu comes first. The freeze hotkey flips the Action Replay's switch",
            ),
            option(
                "lock_on_chip",
                MachineOptionKind::File,
                None,
                "The 256 KB chip of a Sonic & Knuckles cartridge that Sonic 2 uses when locked on (a dump, sk2chip.bin); mapped at $300000 while $A130F1 bit 0 is set",
            ),
            option(
                "rom_tmss",
                MachineOptionKind::File,
                None,
                "The console's 2 KB boot ROM (TMSS, bios_MD.bin, SHA-1 3f50b76b...): it runs first, shows its licence screen and starts the cartridge. Optional; giving it turns the TMSS lock on",
            ),
            option(
                "tmss",
                MachineOptionKind::Enum {
                    choices: ["auto", "off", "on"]
                        .iter()
                        .map(|c| c.to_string())
                        .collect(),
                },
                Some(DebugValue::Text("auto".to_string())),
                "Trademark security: on shuts the VDP until the game writes SEGA to the TMSS register and makes the version register report a TMSS console; auto turns it on when a boot ROM is given",
            ),
            option(
                "console_region",
                MachineOptionKind::Enum {
                    choices: ["auto", "japan", "usa", "europe"]
                        .iter()
                        .map(|c| c.to_string())
                        .collect(),
                },
                Some(DebugValue::Text("auto".to_string())),
                "Console region: auto picks it from the cartridge header (the Americas first, then Japan, then Europe); europe is PAL (50 Hz, 313 lines), the others NTSC",
            ),
            option(
                "sram_file",
                MachineOptionKind::Text,
                None,
                "Where the cartridge's battery RAM is kept between sessions (default: saves/<game>-<hash>.srm); read at start, written when the game locks it after a change and at exit",
            ),
            #[cfg(feature = "debug")]
            option(
                "diag_file",
                MachineOptionKind::Text,
                None,
                "Write the diagnostic report of a stop at an unemulated device here (default: stderr)",
            ),
        ],
        key_names: key_names(),
        cpus: vec![
            CpuInfo {
                id: "main".to_string(),
                name: "MC68000".to_string(),
                family: CpuFamily::M68k,
                address_space: "main".to_string(),
            },
            CpuInfo {
                id: "z80".to_string(),
                name: "Z80".to_string(),
                family: CpuFamily::Z80,
                address_space: "z80".to_string(),
            },
        ],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The Sega CD: the Genesis profile with the CD's own options. No cartridge (the BIOS answers the whole cartridge area), a
/// BIOS file, a disc path, and the sub-CPU as a third CPU.
fn segacd_profile() -> MachineProfile {
    let mut profile = machine_profile();
    profile.machine_id = SEGACD_ID.to_string();
    profile.display_name = "Sega CD / Mega-CD".to_string();
    profile.media_kinds = vec![MediaKind::Other("disc-path".to_string())];
    profile.options.retain(|o| {
        matches!(
            o.key.as_str(),
            "execution_mode" | "port1" | "port2" | "console_region" | "diag_file"
        )
    });
    profile.options.insert(
        0,
        MachineOptionInfo {
            required: true,
            ..option(
                "rom_bios",
                MachineOptionKind::File,
                None,
                "The Sega CD BIOS (131072 bytes), the one that matches the console region: US, EU or JP",
            )
        },
    );
    profile.options.insert(
        2,
        option(
            "backup_ram",
            MachineOptionKind::Text,
            Some(DebugValue::Text("saves/segacd-backup.brm".to_string())),
            "Where the internal backup RAM (8 KB) is kept between sessions (default saves/segacd-backup.brm); read at start, written at exit when the game changed it. The BIOS asks to format an empty one; a formatted image (scd_U.brm on RomM) can be copied there",
        ),
    );
    profile.options.insert(
        1,
        option(
            "disc",
            MachineOptionKind::Text,
            None,
            "The disc to play: a .cue sheet (with its .bin files beside it), an .iso or a .chd (version 5, cdzl/cdlz/cdfl hunks), put in the drive at start-up; a .zip or romm:<id> holding one is unpacked first",
        ),
    );
    profile.cpus.insert(
        1,
        CpuInfo {
            id: "sub".to_string(),
            name: "MC68000 (Mega-CD)".to_string(),
            family: CpuFamily::M68k,
            address_space: "sub".to_string(),
        },
    );
    profile
}

/// The host keyboard names a pad 1 button answers to by default (arrows, Z X C, A S D, Enter, Right Shift).
/// The 32X: the Genesis profile without what belongs to its other cartridges, with the three boot programs and the SH-2s.
fn s32x_profile() -> MachineProfile {
    let mut profile = machine_profile();
    profile.machine_id = S32X_ID.to_string();
    profile.display_name = "Sega 32X".to_string();
    profile.options.retain(|o| {
        !matches!(
            o.key.as_str(),
            "lock_on" | "lock_on_chip" | "cheat_cart" | "rom_tmss" | "tmss" | "interlace_output"
        )
    });
    for o in &mut profile.options {
        match o.key.as_str() {
            "rom" => o.description = "ROM image (.32x, .bin)".to_string(),
            "execution_mode" => {
                o.description = "Execution policy: accurate (the default: the 68000 as on the Genesis, and the SH-2s wait for each other on the bus they share) or fast (neither: faster, and the processors take longer turns)".to_string();
            }
            _ => {}
        }
    }
    let boot = [
        (
            "rom_bios_68k",
            "The 68000's boot program of the 32X (32X_G_BIOS.BIN, 256 bytes)",
        ),
        (
            "rom_bios_master",
            "The boot ROM of the master SH-2 (32X_M_BIOS.BIN, 2048 bytes)",
        ),
        (
            "rom_bios_slave",
            "The boot ROM of the slave SH-2 (32X_S_BIOS.BIN, 1024 bytes)",
        ),
    ];
    for (i, (key, text)) in boot.into_iter().enumerate() {
        profile.options.insert(
            1 + i,
            MachineOptionInfo {
                required: true,
                ..option(key, MachineOptionKind::File, None, text)
            },
        );
    }
    for (i, (id, name)) in [("sh2m", "SH-2 (master)"), ("sh2s", "SH-2 (slave)")]
        .into_iter()
        .enumerate()
    {
        profile.cpus.insert(
            1 + i,
            CpuInfo {
                id: id.to_string(),
                name: name.to_string(),
                family: CpuFamily::Other("SH-2".to_string()),
                address_space: id.to_string(),
            },
        );
    }
    profile
}

/// The boot programs of a 32X from the files of a request.
fn s32x_bios(req: &MachineCreateRequest) -> Result<sega32x::Bios, String> {
    let file = |key: &str, size: usize| {
        let bytes =
            blob(&req.roms, key).ok_or_else(|| format!("missing required binary blob: {key}"))?;
        if bytes.len() != size {
            return Err(format!(
                "option \"{key}\": this boot program is {size} bytes, the file has {}",
                bytes.len()
            ));
        }
        Ok(bytes.to_vec())
    };
    Ok(sega32x::Bios {
        m68k: file("rom_bios_68k", 256)?,
        master: file("rom_bios_master", 2048)?,
        slave: file("rom_bios_slave", 1024)?,
    })
}

const PAD1_KEYBOARD: [(&str, &[&str]); 12] = [
    ("Up", &["up"]),
    ("Down", &["down"]),
    ("Left", &["left"]),
    ("Right", &["right"]),
    ("A", &["z"]),
    ("B", &["x"]),
    ("C", &["c"]),
    ("X", &["a"]),
    ("Y", &["s"]),
    ("Z", &["d"]),
    ("Start", &["enter", "return"]),
    ("Mode", &["shiftright"]),
];

/// The extra names the host's gamepad defaults bind (`Joy{n}Fire1` is B, `Fire2` A, `Fire3` C).
const FIRE_KEYS: [(&str, &str); 3] = [("Fire1", "B"), ("Fire2", "A"), ("Fire3", "C")];

fn key_names() -> Vec<MachineKeyInfo> {
    let mut keys = Vec::new();
    for port in 1..=4 {
        for (button, aliases) in PAD1_KEYBOARD {
            let aliases = if port == 1 { aliases } else { &[] };
            keys.push(MachineKeyInfo::with_aliases(
                &format!("Joy{port}{button}"),
                aliases,
            ));
        }
        for (name, _) in FIRE_KEYS {
            keys.push(MachineKeyInfo::new(&format!("Joy{port}{name}")));
        }
    }
    keys
}

/// The pad and button a key name stands for.
fn pad_key(name: &str) -> Option<(usize, &'static str)> {
    let rest = name.get(3..)?;
    if !name[..3].eq_ignore_ascii_case("joy") {
        return None;
    }
    let port = match rest.as_bytes().first()? {
        b'1' => 0,
        b'2' => 1,
        b'3' => 2,
        b'4' => 3,
        _ => return None,
    };
    let button = &rest[1..];
    for (n, _) in PAD1_KEYBOARD {
        if n.eq_ignore_ascii_case(button) {
            return Some((port, n));
        }
    }
    FIRE_KEYS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(button))
        .map(|&(_, b)| (port, b))
}

fn crate_cheats(text: &str) -> Result<Vec<genesis::Cheat>, String> {
    genesis::parse_cheats(text).map_err(|e| format!("option \"cheats\": {e}"))
}

fn metadata(machine: &Genesis, machine_id: &str) -> MachineMetadata {
    let rate = machine.frame_rate();
    MachineMetadata {
        machine_id: machine_id.to_string(),
        region: Some(machine.region().name().to_string()),
        frame_rate: (rate.num, rate.den),
        audio_channels: machine.audio_format().channels,
        audio_sample_rate: machine.audio_format().sample_rate,
        ..MachineMetadata::default()
    }
}

fn blob<'a>(roms: &'a [adapter_api::BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|blob| blob.key.eq_ignore_ascii_case(key))
        .map(|blob| blob.bytes.as_slice())
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    if req.machine_id == SEGACD_ID {
        return create_segacd(req);
    }
    let machine_id = match req.machine_id.as_str() {
        MACHINE_ID => MACHINE_ID,
        S32X_ID => S32X_ID,
        other => {
            return Err(format!(
                "unsupported machine id \"{other}\" (adapter supports {MACHINE_ID}, {SEGACD_ID} and {S32X_ID})"
            ));
        }
    };
    let rom =
        blob(&req.roms, "rom").ok_or_else(|| "missing required binary blob: rom".to_string())?;
    let cartridge = md_cart::Cartridge::parse(rom).map_err(|e| e.to_string())?;
    let mut console_region = None;
    let mut tmss_choice = "auto".to_string();
    #[allow(unused_mut)]
    let mut diag_file: Option<std::path::PathBuf> = None;
    let mut sram_file = None;
    let mut cheats = Vec::new();
    let mut weave = false;
    let mut pads = [genesis::PadKind::Six; 2];
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("tmss", DebugValue::Text(v))
                if machine_id == MACHINE_ID && matches!(v.as_str(), "auto" | "off" | "on") =>
            {
                tmss_choice = v.clone();
            }
            ("console_region", DebugValue::Text(v)) if v == "auto" => {}
            ("console_region", DebugValue::Text(v)) => {
                console_region =
                    Some(Region::parse(v).ok_or_else(|| {
                        format!("option \"console_region\": unknown value \"{v}\"")
                    })?);
            }
            #[cfg(feature = "debug")]
            ("diag_file", DebugValue::Text(v)) => diag_file = Some(std::path::PathBuf::from(v)),
            ("port1" | "port2", DebugValue::Text(v)) => {
                let kind = genesis::PadKind::parse(v)
                    .ok_or_else(|| format!("option \"{}\": unknown device \"{v}\"", option.key))?;
                pads[usize::from(option.key == "port2")] = kind;
            }
            ("interlace_output", DebugValue::Text(v)) if machine_id == MACHINE_ID => {
                weave = v == "weave"
            }
            ("cheats", DebugValue::Text(v)) => cheats = crate_cheats(v)?,
            ("sram_file", DebugValue::Text(v)) => sram_file = Some(std::path::PathBuf::from(v)),
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {machine_id}"
                ));
            }
        }
    }
    let region = console_region.unwrap_or_else(|| Region::from_header(cartridge.header.regions));
    let sram_default = default_sram_path(&cartridge.header, &cartridge.rom);
    let boot_rom = blob(&req.roms, "rom_tmss").map(<[u8]>::to_vec);
    if let Some(rom) = &boot_rom
        && rom.len() != 2048
    {
        return Err(format!(
            "option \"rom_tmss\": the boot ROM is 2048 bytes, this file has {}",
            rom.len()
        ));
    }
    let mut config = Config::new(cartridge.rom, region);
    if let Some(chip) = blob(&req.roms, "lock_on_chip") {
        if chip.len() != 0x4_0000 {
            return Err(format!(
                "option \"lock_on_chip\": the chip is 262144 bytes, this file has {}",
                chip.len()
            ));
        }
        config.lock_on_chip = Some(chip.to_vec());
    }
    config.exact_timing = adapter_api::ExecutionMode::from_options(&req.options)?
        .unwrap_or(adapter_api::ExecutionMode::Accurate)
        == adapter_api::ExecutionMode::Accurate;
    config.cheats = cheats;
    config.interlace_weave = weave;
    config.cheat_cart = blob(&req.roms, "cheat_cart").map(<[u8]>::to_vec);
    config.pads = pads;
    if let Some(bytes) = blob(&req.roms, "lock_on") {
        config.lock_on = Some(
            md_cart::Cartridge::parse(bytes)
                .map_err(|e| format!("option \"lock_on\": {e}"))?
                .rom,
        );
    }
    config.tmss = match tmss_choice.as_str() {
        "on" => Some(Tmss { boot_rom }),
        "auto" if boot_rom.is_some() => Some(Tmss { boot_rom }),
        _ => None,
    };
    let mut machine = if machine_id == S32X_ID {
        sega32x::machine(config, s32x_bios(&req)?)?
    } else {
        Genesis::new(config)?
    };
    let sram_path = machine
        .sram()
        .is_some_and(|(_, battery)| battery)
        .then(|| sram_file.unwrap_or(sram_default));
    if let Some(path) = &sram_path
        && let Ok(meta) = std::fs::metadata(path)
        && meta.is_file()
    {
        if meta.len() > MAX_SRAM_FILE {
            return Err(format!(
                "battery RAM file {} is {} bytes; at most {MAX_SRAM_FILE} are read",
                path.display(),
                meta.len()
            ));
        }
        machine.load_sram(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    let metadata = metadata(&machine, machine_id);
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            machine_id,
            breakpoints: Vec::new(),
            diag_file,
            sram_path,
            backup: None,
        },
    );
    Ok(MachineCreateResponse { instance, metadata })
}

/// A Sega CD: the BIOS is the required file; the cartridge slot is empty (CD-boot mode).
fn create_segacd(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let bios = blob(&req.roms, "rom_bios")
        .ok_or_else(|| "missing required binary blob: rom_bios".to_string())?
        .to_vec();
    let mut region = Region::Usa;
    #[allow(unused_mut)]
    let mut diag_file: Option<std::path::PathBuf> = None;
    let mut pads = [genesis::PadKind::Six; 2];
    let mut disc_path = None;
    let mut backup_file = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("backup_ram", DebugValue::Text(v)) => backup_file = Some(std::path::PathBuf::from(v)),
            ("console_region", DebugValue::Text(v)) if v == "auto" => {}
            ("console_region", DebugValue::Text(v)) => {
                region = Region::parse(v)
                    .ok_or_else(|| format!("option \"console_region\": unknown value \"{v}\""))?;
            }
            #[cfg(feature = "debug")]
            ("diag_file", DebugValue::Text(v)) => diag_file = Some(std::path::PathBuf::from(v)),
            ("port1" | "port2", DebugValue::Text(v)) => {
                let kind = genesis::PadKind::parse(v)
                    .ok_or_else(|| format!("option \"{}\": unknown device \"{v}\"", option.key))?;
                pads[usize::from(option.key == "port2")] = kind;
            }
            ("disc", DebugValue::Text(v)) => disc_path = Some(v.clone()),
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {SEGACD_ID}"
                ));
            }
        }
    }
    let mut config = segacd::SegaCdConfig::new(bios, region);
    config.disc = disc_path.map(std::path::PathBuf::from);
    config.pads = pads;
    config.exact_timing = adapter_api::ExecutionMode::from_options(&req.options)?
        .unwrap_or(adapter_api::ExecutionMode::Accurate)
        == adapter_api::ExecutionMode::Accurate;
    let mut machine = segacd::new_machine(config)?;
    let backup_path =
        backup_file.unwrap_or_else(|| std::path::PathBuf::from("saves/segacd-backup.brm"));
    let loaded = match std::fs::read(&backup_path) {
        Ok(bytes) if bytes.len() <= 1 << 20 => {
            if let Some(exp) = machine
                .bus_mut()
                .expansion_mut()
                .and_then(|e| e.as_any_mut().downcast_mut::<segacd::SegaCdExp>())
            {
                exp.load_backup_ram(&bytes);
            }
            sub_side(&machine).map_or_else(Vec::new, |s| s.backup_ram().to_vec())
        }
        _ => sub_side(&machine).map_or_else(Vec::new, |s| s.backup_ram().to_vec()),
    };
    let metadata = metadata(&machine, SEGACD_ID);
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            machine_id: SEGACD_ID,
            breakpoints: Vec::new(),
            diag_file,
            sram_path: None,
            backup: Some((backup_path, loaded)),
        },
    );
    Ok(MachineCreateResponse { instance, metadata })
}

/// The sub-CPU of a Sega CD, for the debugger.
fn sub_side(machine: &Genesis) -> Option<&segacd::SegaCdExp> {
    machine
        .bus()
        .expansion()?
        .as_any()
        .downcast_ref::<segacd::SegaCdExp>()
}

#[cfg(feature = "debug")]
fn sub_register_snapshot(machine: &Genesis) -> RegisterSnapshot {
    let mut registers = Vec::new();
    if let Some(side) = sub_side(machine) {
        let c = side.sub_cpu();
        let named = |name: &str, value: u32, bits: u16| RegisterField {
            bank: "sub".to_string(),
            name: name.to_string(),
            value: u64::from(value),
            width_bits: bits,
        };
        for (i, v) in c.d.iter().enumerate() {
            registers.push(named(&format!("D{i}"), *v, 32));
        }
        for (i, v) in c.a.iter().enumerate() {
            registers.push(named(&format!("A{i}"), *v, 32));
        }
        registers.push(named("A7", c.a7(), 32));
        registers.push(named("PC", c.pc, 24));
        registers.push(named("SR", u32::from(c.sr()), 16));
    }
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers,
        flags: Vec::new(),
    }
}

/// A debug command addressed to the sub-CPU (`OnCpu { cpu: "sub", .. }`).
#[cfg(feature = "debug")]
fn handle_sub_debug(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    let side = sub_side(&record.machine).ok_or("this machine has no sub-CPU")?;
    match command {
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(sub_register_snapshot(
            &record.machine,
        ))),
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(
            (0..len as u64)
                .map(|i| side.sub_peek((address.wrapping_add(i) & 0xFF_FFFF) as u32))
                .collect(),
        )),
        DebugCommand::GetDisassembly { start, lines } => {
            let mut cursor = start.unwrap_or(u64::from(side.sub_cpu().pc)) & 0xFF_FFFF;
            let mut out = Vec::with_capacity(lines as usize);
            for _ in 0..lines {
                let raw: Vec<u8> = (0..10u64)
                    .map(|i| side.sub_peek((cursor + i) as u32))
                    .collect();
                let (text, len) = genesis::m68k::disassemble::disassemble(
                    &raw,
                    cursor as u32,
                    genesis::m68k::Model::M68000,
                );
                let len = len.clamp(2, 10);
                out.push(DisassemblyLine {
                    address: cursor,
                    bytes: raw[..len].to_vec(),
                    text,
                });
                cursor = (cursor + len as u64) & 0xFF_FFFF;
            }
            Ok(DebugResponse::Disassembly(out))
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "sub".to_string(),
                addr_width_bits: 24,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::Pause | DebugCommand::Resume => Ok(DebugResponse::Ack),
        _ => Err(
            "unsupported: this debug command is not implemented for the sub-CPU yet".to_string(),
        ),
    }
}

#[cfg(feature = "debug")]
/// 68000 instructions from `start`.
fn disassembly_68k(machine: &Genesis, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut cursor = start & 0xFF_FFFF;
    let mut out = Vec::with_capacity(lines as usize);
    for _ in 0..lines {
        let raw: Vec<u8> = (0..10u64)
            .map(|i| machine.read_memory(cursor + i))
            .collect();
        let (text, len) = genesis::m68k::disassemble::disassemble(
            &raw,
            cursor as u32,
            genesis::m68k::Model::M68000,
        );
        let len = len.clamp(2, 10);
        out.push(DisassemblyLine {
            address: cursor,
            bytes: raw[..len].to_vec(),
            text,
        });
        cursor = (cursor + len as u64) & 0xFF_FFFF;
    }
    out
}

#[cfg(feature = "debug")]
/// Z80 instructions from `start`.
fn disassembly_z80(machine: &Genesis, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut cursor = (start & 0xFFFF) as u16;
    let mut out = Vec::with_capacity(lines as usize);
    for _ in 0..lines {
        let raw: Vec<u8> = (0..4u16)
            .map(|i| machine.z80_peek(cursor.wrapping_add(i)))
            .collect();
        let (text, len) = genesis::z80::disassemble::disassemble_at(&raw, cursor);
        let len = len.clamp(1, 4);
        out.push(DisassemblyLine {
            address: u64::from(cursor),
            bytes: raw[..len].to_vec(),
            text,
        });
        cursor = cursor.wrapping_add(len as u16);
    }
    out
}

#[cfg(feature = "debug")]
fn z80_register_snapshot(machine: &Genesis) -> RegisterSnapshot {
    let registers = machine
        .z80_registers()
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "z80".to_string(),
            name: name.to_string(),
            value,
            width_bits: match name {
                "I" | "R" | "IM" | "IFF1" | "IFF2" | "HALT" => 8,
                _ => 16,
            },
        })
        .collect();
    RegisterSnapshot {
        cpu_family: CpuFamily::Z80,
        registers,
        flags: Vec::new(),
    }
}

/// A debug command addressed to the Z80 (`OnCpu { cpu: "z80", .. }`).
#[cfg(feature = "debug")]
fn handle_z80_debug(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(z80_register_snapshot(
            &record.machine,
        ))),
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(
            (0..len as u64)
                .map(|i| {
                    record
                        .machine
                        .z80_peek((address.wrapping_add(i) & 0xFFFF) as u16)
                })
                .collect(),
        )),
        DebugCommand::GetDisassembly { start, lines } => {
            Ok(DebugResponse::Disassembly(disassembly_z80(
                &record.machine,
                start.unwrap_or(u64::from(record.machine.z80_pc())),
                lines,
            )))
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "z80".to_string(),
                addr_width_bits: 16,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::Pause | DebugCommand::Resume => Ok(DebugResponse::Ack),
        _ => Err("unsupported: this debug command is not implemented for the Z80 yet".to_string()),
    }
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &Genesis) -> RegisterSnapshot {
    let registers = machine
        .registers()
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "main".to_string(),
            name: name.to_string(),
            value,
            width_bits: match name {
                "PC" => 24,
                "SR" => 16,
                _ => 32,
            },
        })
        .collect();
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers,
        flags: Vec::new(),
    }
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
            record.after_step();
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
        DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(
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
                })
                .chain(s32x_debug::chips(&record.machine))
                .chain(mcd_debug::chips(&record.machine))
                .collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::Layers => Ok(DebugResponse::Names(
            record
                .machine
                .layers()
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::HideLayers { hidden } => {
            record
                .machine
                .hide_layers(adapter_api::layer_bits(record.machine.layers(), &hidden)?);
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record.machine.set_write_log(&chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(record.machine.take_write_log())),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            record
                .machine
                .log_chips()
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            [
                vec![
                    AddressSpaceInfo {
                        name: "main".to_string(),
                        addr_width_bits: 24,
                        bank_context: Vec::new(),
                    },
                    AddressSpaceInfo {
                        name: "z80".to_string(),
                        addr_width_bits: 16,
                        bank_context: Vec::new(),
                    },
                    #[cfg(feature = "debug")]
                    AddressSpaceInfo {
                        name: "vram".to_string(),
                        addr_width_bits: 16,
                        bank_context: Vec::new(),
                    },
                    #[cfg(feature = "debug")]
                    AddressSpaceInfo {
                        name: "cram".to_string(),
                        addr_width_bits: 7,
                        bank_context: Vec::new(),
                    },
                    #[cfg(feature = "debug")]
                    AddressSpaceInfo {
                        name: "vsram".to_string(),
                        addr_width_bits: 7,
                        bank_context: Vec::new(),
                    },
                ],
                s32x_debug::spaces(&record.machine),
                mcd_debug::spaces(&record.machine),
            ]
            .concat(),
        )),
        DebugCommand::ReadMemory {
            address,
            len,
            space,
        } => {
            let space = space.as_deref().unwrap_or("main");
            (0..u64::from(len))
                .map(|i| {
                    let at = address.wrapping_add(i);
                    if space == "main" {
                        return Ok(record.machine.read_memory(at));
                    }
                    (cfg!(feature = "debug") || space == "z80")
                        .then(|| record.machine.debug_space(space, at))
                        .flatten()
                        .or_else(|| s32x_debug::read_space(&record.machine, space, at))
                        .or_else(|| mcd_debug::read_space(&record.machine, space, at))
                        .ok_or_else(|| {
                            format!(
                                "unknown memory space \"{space}\" (main, z80, vram, cram, vsram; the 32X: sdram, frame0, frame1, palette; the Mega-CD: prg-ram, word-ram, backup-ram, cdc-ram, wave-ram)"
                            )
                        })
                })
                .collect::<Result<Vec<u8>, String>>()
                .map(DebugResponse::Memory)
        }
        DebugCommand::GetDisassembly { start, lines } => Ok(DebugResponse::Disassembly(
            disassembly_68k(&record.machine, start.unwrap_or(record.machine.pc()), lines),
        )),
        DebugCommand::OnCpu { cpu, command } => {
            if cpu == "main" {
                handle_debug_command(record, *command)
            } else if cpu == "z80" {
                handle_z80_debug(record, *command)
            } else if cpu == "sub" && record.machine_id == SEGACD_ID {
                handle_sub_debug(record, *command)
            } else if let Some(index) = s32x_debug::cpu_index(record.machine_id, &cpu) {
                s32x_debug::handle(record, index, *command)
            } else {
                Err(format!(
                    "unknown cpu \"{cpu}\" (this machine has \"main\", \"z80\"{})",
                    match record.machine_id {
                        SEGACD_ID => " and \"sub\"",
                        S32X_ID => ", \"sh2m\" and \"sh2s\"",
                        _ => "",
                    }
                ))
            }
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata(
            &record.machine,
            record.machine_id,
        ))),
        _ => Err(
            "unsupported: this debug command is not implemented for the genesis yet".to_string(),
        ),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(record.machine.clock_hz())),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(record.machine.frame_hz())),
        MachineCommand::RequestInterrupt => Ok(MachineResponse::Ack),
        MachineCommand::Step => {
            let cycles = record.machine.step();
            record.after_step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: record.machine.pc(),
                halted: record.machine.halted(),
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.halted())),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(record.machine.pc())),
        MachineCommand::Reset => {
            record.machine.reset();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.read_memory(address.wrapping_add(i)))
                .collect(),
        )),
        MachineCommand::WriteMemory { space: Some(_), .. } => {
            Err("unsupported: banked memory writes on the genesis".to_string())
        }
        MachineCommand::WriteMemory {
            address,
            bytes,
            space: None,
        }
        | MachineCommand::LoadBytes { address, bytes } => Ok(MachineResponse::BytesWritten(
            record.machine.load(address, &bytes) as u32,
        )),
        MachineCommand::SetPc { address } => {
            record.machine.set_pc(address);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Freeze => match record.machine.flip_cheat_switch() {
            Some(_) => Ok(MachineResponse::Ack),
            None => Err("no Action Replay is plugged in (option cheat_cart)".to_string()),
        },
        MachineCommand::MouseMotion { dx, dy } => {
            record
                .machine
                .bus_mut()
                .io
                .mouse_motion(i32::from(dx), i32::from(dy));
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            let index = match button {
                HostMouseButton::Left => 0,
                HostMouseButton::Right => 1,
                HostMouseButton::Middle => 2,
                HostMouseButton::Other(_) => return Ok(MachineResponse::Ack),
            };
            record.machine.bus_mut().io.mouse_button(index, pressed);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::KeyEvent { key, pressed } => {
            let (port, button) =
                pad_key(&key).ok_or_else(|| format!("unknown key \"{key}\" (try --list-keys)"))?;
            record.machine.set_pad_button(port, button, pressed)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.machine.save_state())),
        MachineCommand::LoadState { bytes } => {
            record.machine.load_state(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record
                .machine
                .render_frame()
                .ok_or_else(|| "render_frame unavailable".to_string())?;
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::DrainAudio => {
            let format = record.machine.audio_format();
            Ok(MachineResponse::AudioPcm {
                channels: format.channels,
                sample_rate: format.sample_rate,
                samples: record.machine.drain_audio(),
            })
        }
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => Ok(MachineResponse::Debug(handle_debug_command(
            record, command,
        )?)),
        _ => Err("unsupported: this command is not implemented for the genesis yet".to_string()),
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
            profiles: vec![machine_profile(), segacd_profile(), s32x_profile()],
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

fn adapter_step_v1(instance: MachineInstanceHandle) -> u32 {
    if adapter_api::guard::has_crashed() {
        return 4;
    }
    adapter_api::guard::guarded("step", 4, || adapter_step_inner(instance))
}

fn adapter_step_inner(instance: MachineInstanceHandle) -> u32 {
    let Ok(mut state) = state().lock() else {
        return 0;
    };
    match state.instances.get_mut(&instance) {
        Some(record) => {
            let cycles = record.machine.step();
            record.after_step();
            cycles
        }
        None => 0,
    }
}

fn adapter_halted_v1(instance: MachineInstanceHandle) -> u8 {
    if adapter_api::guard::has_crashed() {
        return 1;
    }
    adapter_api::guard::guarded("halted", 1, || {
        let Ok(state) = state().lock() else {
            return 1;
        };
        state
            .instances
            .get(&instance)
            .map_or(1, |r| u8::from(r.machine.halted()))
    })
}

fn adapter_pc_wide_v1(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || adapter_pc_inner(instance))
}

fn adapter_pc_inner(instance: MachineInstanceHandle) -> u64 {
    let Ok(state) = state().lock() else {
        return 0;
    };
    state.instances.get(&instance).map_or(0, |r| r.machine.pc())
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_halted_v1(instance) != 0
}

/// A copy for run-ahead. It owns no file: battery RAM, backup RAM and the diagnostic report stay with the original.
fn adapter_clone_instance(
    instance: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut state = state().lock().ok()?;
    let record = state.instances.get(&instance)?;
    let mut machine = record.machine.try_clone()?;
    // without a file of its own the copy's battery RAM must not look unsaved to `drop`
    machine.mark_sram_saved();
    let copy = InstanceRecord {
        machine,
        machine_id: record.machine_id,
        breakpoints: record.breakpoints.clone(),
        diag_file: None,
        sram_path: None,
        backup: None,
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
    step: adapter_step_v1,
    halted: adapter_halted,
    pc: adapter_pc_wide_v1,
    step_frame: None,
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

    #[test]
    fn adapter_lists_the_genesis_profile() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "sega-genesis");
        assert_eq!(p.cpus.len(), 2);
        assert_eq!(p.cpus[0].id, "main");
        assert_eq!(p.cpus[1].id, "z80");
    }

    /// A minimal ROM: vectors, then `MOVE.W #$BEEF,$FF0000 ; BRA.S *` at $200.
    fn rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x200u32.to_be_bytes());
        let program: [u16; 5] = [0x33FC, 0xBEEF, 0x00FF, 0x0000, 0x60FE];
        for (i, w) in program.iter().enumerate() {
            rom[0x200 + 2 * i..0x202 + 2 * i].copy_from_slice(&w.to_be_bytes());
        }
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        rom[0x1F0..0x1F3].copy_from_slice(b"E  ");
        rom
    }

    fn request(options: Vec<adapter_api::NamedValue>) -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: None,
            roms: vec![adapter_api::BinaryBlob {
                key: "rom".to_string(),
                bytes: rom(),
            }],
            options,
        }
    }

    #[test]
    fn a_rom_given_as_a_blob_boots_the_machine_and_the_header_picks_the_region() {
        let created = create_machine(request(Vec::new())).unwrap();
        assert_eq!(created.metadata.region.as_deref(), Some("europe"));
        assert_eq!(created.metadata.frame_rate, (53_203_424, 1_070_460));
        for _ in 0..5 {
            assert!(adapter_step_inner(created.instance) > 0);
        }
        assert_eq!(adapter_halted_v1(created.instance), 0);
        adapter_destroy_instance(created.instance).unwrap();
        assert_eq!(adapter_step_inner(created.instance), 0);
    }

    #[test]
    fn a_copied_instance_runs_as_the_original_does() {
        let created = create_machine(request(Vec::new())).unwrap();
        let run = |i| {
            for _ in 0..2_000 {
                adapter_step_inner(i);
            }
        };
        let state = |i| match adapter_instance_call(
            i,
            MachineInstanceCallRequest {
                command: MachineCommand::SaveState,
            },
        ) {
            Ok(r) => match r.response {
                MachineResponse::StateBlob(blob) => blob,
                other => panic!("{other:?}"),
            },
            Err(e) => panic!("{e}"),
        };
        run(created.instance);
        let copy = ADAPTER
            .clone_instance(created.instance)
            .expect("the adapter copies")
            .expect("copy");
        run(created.instance);
        run(copy);
        assert_eq!(state(copy), state(created.instance));
        adapter_destroy_instance(copy).unwrap();
        adapter_destroy_instance(created.instance).unwrap();
    }

    #[test]
    fn the_console_region_option_overrides_the_header() {
        let created = create_machine(request(vec![adapter_api::NamedValue {
            key: "console_region".to_string(),
            value: DebugValue::Text("japan".to_string()),
        }]))
        .unwrap();
        assert_eq!(created.metadata.region.as_deref(), Some("japan"));
        assert_eq!(created.metadata.frame_rate, (53_693_175, 896_040));
    }

    #[test]
    fn a_missing_or_empty_rom_and_unknown_options_are_refused() {
        let mut none = request(Vec::new());
        none.roms.clear();
        assert!(create_machine(none).is_err());
        let mut empty = request(Vec::new());
        empty.roms[0].bytes.clear();
        assert!(create_machine(empty).is_err());
        let bogus = request(vec![adapter_api::NamedValue {
            key: "bogus".to_string(),
            value: DebugValue::Bool(true),
        }]);
        assert!(create_machine(bogus).is_err());
        let bad_region = request(vec![adapter_api::NamedValue {
            key: "console_region".to_string(),
            value: DebugValue::Text("mars".to_string()),
        }]);
        assert!(create_machine(bad_region).is_err());
    }

    #[test]
    fn the_key_list_and_the_key_handler_agree() {
        let keys = key_names();
        assert!(keys.len() >= 30);
        for k in &keys {
            assert!(pad_key(&k.name).is_some(), "{}", k.name);
        }
        assert_eq!(pad_key("Joy2Start"), Some((1, "Start")));
        assert_eq!(pad_key("Joy1Fire1"), Some((0, "B")));
        assert_eq!(pad_key("joy1up"), Some((0, "Up")));
        assert_eq!(pad_key("Joy3Up"), Some((2, "Up")));
        assert!(pad_key("Joy5Up").is_none());
        assert!(pad_key("Space").is_none());
    }

    #[test]
    fn a_pressed_key_reaches_the_pad() {
        let created = create_machine(request(Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let result = handle_machine_command(
            record,
            MachineCommand::KeyEvent {
                key: "Joy1Up".to_string(),
                pressed: true,
            },
        );
        assert!(matches!(result, Ok(MachineResponse::Ack)));
        let bad = handle_machine_command(
            record,
            MachineCommand::KeyEvent {
                key: "Nope".to_string(),
                pressed: true,
            },
        );
        assert!(bad.is_err());
    }

    /// A ROM with battery RAM at $200001 whose program unlocks the RAM, stores $42, and locks it again.
    fn sram_rom() -> Vec<u8> {
        let mut rom = rom();
        let program: [u16; 14] = [
            0x13FC, 0x0001, 0x00A1, 0x30F1, 0x13FC, 0x0042, 0x0020, 0x0001, 0x13FC, 0x0000, 0x00A1,
            0x30F1, 0x60FE, 0x4E71,
        ];
        for (i, w) in program.iter().enumerate() {
            rom[0x200 + 2 * i..0x202 + 2 * i].copy_from_slice(&w.to_be_bytes());
        }
        rom[0x1B0..0x1B4].copy_from_slice(&[b'R', b'A', 0xF8, 0x20]);
        rom[0x1B4..0x1B8].copy_from_slice(&0x20_0001u32.to_be_bytes());
        rom[0x1B8..0x1BC].copy_from_slice(&0x20_0FFFu32.to_be_bytes());
        rom
    }

    #[test]
    fn battery_ram_is_saved_when_the_game_locks_it_and_loaded_at_the_next_start() {
        let dir = std::env::temp_dir().join(format!("sega-sram-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("game.srm");
        let options = || {
            vec![adapter_api::NamedValue {
                key: "sram_file".to_string(),
                value: DebugValue::Text(file.to_string_lossy().into_owned()),
            }]
        };
        let mut req = request(options());
        req.roms[0].bytes = sram_rom();
        let created = create_machine(req).unwrap();
        for _ in 0..30 {
            adapter_step_inner(created.instance);
        }
        let saved = std::fs::read(&file).expect("saved when the game locked the RAM");
        assert_eq!(saved[0], 0x42);
        assert_eq!(saved[1], 0xFF);
        // a second start reads it back
        let mut again = request(options());
        again.roms[0].bytes = sram_rom();
        let second = create_machine(again).unwrap();
        {
            let mut state = state().lock().unwrap();
            let record = state.record_mut(second.instance).unwrap();
            assert_eq!(record.machine.read_memory(0x20_0001), 0x42);
        }
        // an absurdly big file is refused
        std::fs::write(&file, vec![0u8; (MAX_SRAM_FILE + 1) as usize]).unwrap();
        let mut big = request(options());
        big.roms[0].bytes = sram_rom();
        assert!(create_machine(big).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_boot_rom_of_the_wrong_size_is_refused_and_tmss_can_be_chosen() {
        let mut req = request(Vec::new());
        req.roms.push(adapter_api::BinaryBlob {
            key: "rom_tmss".to_string(),
            bytes: vec![0; 100],
        });
        assert!(create_machine(req).unwrap_err().contains("2048"));
        let on = request(vec![adapter_api::NamedValue {
            key: "tmss".to_string(),
            value: DebugValue::Text("on".to_string()),
        }]);
        let created = create_machine(on).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        assert!(record.machine.bus().tmss.vdp_locked());
        let bad = request(vec![adapter_api::NamedValue {
            key: "tmss".to_string(),
            value: DebugValue::Text("maybe".to_string()),
        }]);
        assert!(create_machine(bad).is_err());
    }

    #[test]
    fn a_state_saved_through_the_adapter_loads_again() {
        let created = create_machine(request(Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        for _ in 0..50 {
            record.machine.step();
        }
        let Ok(MachineResponse::StateBlob(blob)) =
            handle_machine_command(record, MachineCommand::SaveState)
        else {
            panic!("no state");
        };
        assert!(blob.starts_with(b"RCST"));
        assert!(matches!(
            handle_machine_command(record, MachineCommand::LoadState { bytes: blob }),
            Ok(MachineResponse::Ack)
        ));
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
    fn both_cpus_answer_the_debugger() {
        let created = create_machine(request(Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let Ok(DebugResponse::Disassembly(lines)) = handle_debug_command(
            record,
            DebugCommand::GetDisassembly {
                start: Some(0x200),
                lines: 2,
            },
        ) else {
            panic!("no 68000 disassembly");
        };
        assert_eq!(lines[0].address, 0x200);
        assert!(
            lines[0].text.to_ascii_uppercase().contains("MOVE"),
            "{}",
            lines[0].text
        );
        let z80 = |c| DebugCommand::OnCpu {
            cpu: "z80".to_string(),
            command: Box::new(c),
        };
        let Ok(DebugResponse::Registers(regs)) =
            handle_debug_command(record, z80(DebugCommand::GetRegisters))
        else {
            panic!("no Z80 registers");
        };
        assert_eq!(regs.cpu_family, CpuFamily::Z80);
        assert!(regs.registers.iter().any(|r| r.name == "PC"));
        let Ok(DebugResponse::Disassembly(zl)) = handle_debug_command(
            record,
            z80(DebugCommand::GetDisassembly {
                start: Some(0),
                lines: 1,
            }),
        ) else {
            panic!("no Z80 disassembly");
        };
        assert_eq!(zl.len(), 1);
        assert!(
            handle_debug_command(
                record,
                DebugCommand::OnCpu {
                    cpu: "nope".to_string(),
                    command: Box::new(DebugCommand::GetRegisters)
                }
            )
            .is_err()
        );
    }

    /// A BIOS whose reset vectors start `MOVE.W #$BEEF,$FF0000 ; BRA.S *` at $200.
    fn bios() -> Vec<u8> {
        let mut b = vec![0u8; 0x2_0000];
        b[0..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
        b[4..8].copy_from_slice(&0x200u32.to_be_bytes());
        for (i, w) in [0x33FCu16, 0xBEEF, 0x00FF, 0x0000, 0x60FE]
            .iter()
            .enumerate()
        {
            b[0x200 + 2 * i..0x202 + 2 * i].copy_from_slice(&w.to_be_bytes());
        }
        b
    }

    fn cd_request(options: Vec<adapter_api::NamedValue>) -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: SEGACD_ID.to_string(),
            region: None,
            roms: vec![adapter_api::BinaryBlob {
                key: "rom_bios".to_string(),
                bytes: bios(),
            }],
            options,
        }
    }

    #[test]
    fn the_adapter_lists_both_profiles_and_the_cd_has_three_cpus_and_its_own_options() {
        let p = segacd_profile();
        assert_eq!(p.machine_id, "sega-cd");
        let cpus: Vec<&str> = p.cpus.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(cpus, ["main", "sub", "z80"]);
        let keys: Vec<&str> = p.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys[..2], ["rom_bios", "disc"]);
        assert!(p.options[0].required);
        assert!(
            !keys.contains(&"rom") && !keys.contains(&"cheats"),
            "no cartridge options: {keys:?}"
        );
        assert!(keys.contains(&"port1") && keys.contains(&"execution_mode"));
        assert_eq!(
            p.media_kinds,
            vec![MediaKind::Other("disc-path".to_string())]
        );
    }

    #[test]
    fn a_sega_cd_boots_from_its_bios_and_a_wrong_sized_bios_or_unknown_option_is_refused() {
        let created = create_machine(cd_request(Vec::new())).unwrap();
        assert_eq!(created.metadata.machine_id, "sega-cd");
        assert_eq!(created.metadata.region.as_deref(), Some("usa"));
        for _ in 0..5 {
            assert!(adapter_step_inner(created.instance) > 0);
        }
        assert_eq!(adapter_halted_v1(created.instance), 0);
        let mut bad = cd_request(Vec::new());
        bad.roms[0].bytes.truncate(1000);
        assert!(create_machine(bad).unwrap_err().contains("131072"));
        let mut none = cd_request(Vec::new());
        none.roms.clear();
        assert!(create_machine(none).unwrap_err().contains("rom_bios"));
        let err = create_machine(cd_request(vec![adapter_api::NamedValue {
            key: "lock_on".to_string(),
            value: DebugValue::Text("x".to_string()),
        }]))
        .unwrap_err();
        assert!(err.contains("lock_on"), "{err}");
    }

    #[test]
    fn the_backup_ram_is_read_at_start_and_written_at_exit_only_when_it_changed() {
        let dir = std::env::temp_dir().join(format!("sega-adapter-brm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nested").join("backup.brm");
        let option = |p: &std::path::Path| {
            vec![adapter_api::NamedValue {
                key: "backup_ram".to_string(),
                value: DebugValue::Text(p.display().to_string()),
            }]
        };
        // no file yet: the RAM starts empty and nothing is written when the machine goes away unchanged
        let created = create_machine(cd_request(option(&path))).unwrap();
        adapter_destroy_instance(created.instance).unwrap();
        assert!(!path.exists());
        // the game changes it: the file appears (with its folder) when the machine is destroyed
        let created = create_machine(cd_request(option(&path))).unwrap();
        {
            let mut state = state().lock().unwrap();
            let record = state.instances.get_mut(&created.instance).unwrap();
            let exp = record
                .machine
                .bus_mut()
                .expansion_mut()
                .unwrap()
                .as_any_mut()
                .downcast_mut::<segacd::SegaCdExp>()
                .unwrap();
            exp.load_backup_ram(&[0xAB; 100]);
        }
        adapter_destroy_instance(created.instance).unwrap();
        let saved = std::fs::read(&path).unwrap();
        assert_eq!(saved.len(), 0x2000);
        assert_eq!((saved[0], saved[99], saved[100]), (0xAB, 0xAB, 0));
        // the next start reads it back
        let created = create_machine(cd_request(option(&path))).unwrap();
        {
            let state = state().lock().unwrap();
            let exp = sub_side(&state.instances[&created.instance].machine).unwrap();
            assert_eq!(exp.backup_ram()[..101], saved[..101]);
        }
        adapter_destroy_instance(created.instance).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_disc_option_is_checked_at_start_up() {
        let err = create_machine(cd_request(vec![adapter_api::NamedValue {
            key: "disc".to_string(),
            value: DebugValue::Text("no/such/disc.cue".to_string()),
        }]))
        .unwrap_err();
        assert!(err.contains("disc") && err.contains("disc.cue"), "{err}");
        let dir = std::env::temp_dir().join(format!("sega-adapter-disc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cue = disc::builder::write_disc(
            &dir,
            "d",
            &[disc::builder::BuildTrack {
                kind: disc::cue::TrackKind::Mode1Raw,
                sectors: 4,
                fill: disc::builder::Fill::Pattern,
            }],
        )
        .unwrap();
        assert!(
            create_machine(cd_request(vec![adapter_api::NamedValue {
                key: "disc".to_string(),
                value: DebugValue::Text(cue.to_string_lossy().to_string()),
            }]))
            .is_ok()
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_sub_cpu_answers_the_debugger() {
        let created = create_machine(cd_request(Vec::new())).unwrap();
        let plain = create_machine(request(Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let sub = |c| DebugCommand::OnCpu {
            cpu: "sub".to_string(),
            command: Box::new(c),
        };
        let Ok(DebugResponse::Registers(regs)) =
            handle_debug_command(record, sub(DebugCommand::GetRegisters))
        else {
            panic!("no sub-CPU registers");
        };
        assert!(regs.registers.iter().all(|r| r.bank == "sub"));
        assert!(regs.registers.iter().any(|r| r.name == "PC"));
        let Ok(DebugResponse::Memory(bytes)) = handle_debug_command(
            record,
            sub(DebugCommand::ReadMemory {
                address: 0,
                len: 4,
                space: None,
            }),
        ) else {
            panic!("no sub memory");
        };
        assert_eq!(bytes.len(), 4);
        // a plain Genesis has no sub-CPU
        let record = state.record_mut(plain.instance).unwrap();
        assert!(handle_debug_command(record, sub(DebugCommand::GetRegisters)).is_err());
    }

    #[test]
    fn the_rom_option_is_required_and_a_file() {
        let p = machine_profile();
        let rom = p.options.iter().find(|o| o.key == "rom").unwrap();
        assert!(rom.required);
        assert_eq!(rom.kind, MachineOptionKind::File);
    }

    fn s32x_request(options: Vec<adapter_api::NamedValue>) -> MachineCreateRequest {
        let blob = |key: &str, bytes: Vec<u8>| adapter_api::BinaryBlob {
            key: key.to_string(),
            bytes,
        };
        let mut request = request(options);
        request.machine_id = S32X_ID.to_string();
        // both SH-2s: PC $200, SP $6000400, then `bra self; nop`
        let sh2 = |size: usize| {
            let mut b = vec![0u8; size];
            b[..8].copy_from_slice(&[0, 0, 2, 0, 6, 0, 4, 0]);
            b[0x200..0x204].copy_from_slice(&[0xAF, 0xFE, 0, 9]);
            b
        };
        request.roms.extend([
            blob("rom_bios_68k", vec![0; 256]),
            blob("rom_bios_master", sh2(2048)),
            blob("rom_bios_slave", sh2(1024)),
        ]);
        request
    }

    #[test]
    fn the_32x_asks_for_a_game_and_its_three_boot_programs() {
        let p = s32x_profile();
        assert_eq!(p.machine_id, "sega-32x");
        let cpus: Vec<&str> = p.cpus.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(cpus, ["main", "sh2m", "sh2s", "z80"]);
        let required: Vec<&str> = p
            .options
            .iter()
            .filter(|o| o.required)
            .map(|o| o.key.as_str())
            .collect();
        assert_eq!(
            required,
            ["rom", "rom_bios_68k", "rom_bios_master", "rom_bios_slave"]
        );
        assert!(p.options.iter().all(|o| !o.key.contains("tmss")));
    }

    #[test]
    fn a_32x_runs_saves_and_loads_and_refuses_wrong_boot_programs() {
        let created = create_machine(s32x_request(Vec::new())).unwrap();
        assert_eq!(created.metadata.machine_id, "sega-32x");
        for _ in 0..50 {
            assert!(adapter_step_inner(created.instance) > 0);
        }
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        let Ok(MachineResponse::StateBlob(bytes)) =
            handle_machine_command(record, MachineCommand::SaveState)
        else {
            panic!("no state");
        };
        handle_machine_command(record, MachineCommand::LoadState { bytes }).unwrap();
        drop(state);
        for key in ["rom_bios_68k", "rom_bios_master", "rom_bios_slave"] {
            let mut bad = s32x_request(Vec::new());
            bad.roms
                .iter_mut()
                .find(|b| b.key == key)
                .unwrap()
                .bytes
                .truncate(100);
            assert!(create_machine(bad).unwrap_err().contains(key));
        }
        let err = create_machine(s32x_request(vec![adapter_api::NamedValue {
            key: "tmss".to_string(),
            value: DebugValue::Text("on".to_string()),
        }]))
        .unwrap_err();
        assert!(err.contains("tmss"), "{err}");
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_sh2s_answer_the_debugger() {
        let created = create_machine(s32x_request(Vec::new())).unwrap();
        let mut state = state().lock().unwrap();
        let record = state.record_mut(created.instance).unwrap();
        for cpu in ["sh2m", "sh2s"] {
            let mut ask = |c| {
                handle_debug_command(
                    record,
                    DebugCommand::OnCpu {
                        cpu: cpu.to_string(),
                        command: Box::new(c),
                    },
                )
            };
            let Ok(DebugResponse::Registers(regs)) = ask(DebugCommand::GetRegisters) else {
                panic!("no registers");
            };
            assert_eq!((regs.registers.len(), &*regs.registers[0].bank), (23, cpu));
            let Ok(DebugResponse::Disassembly(lines)) = ask(DebugCommand::GetDisassembly {
                start: Some(0x200),
                lines: 2,
            }) else {
                panic!("no disassembly");
            };
            assert_eq!(lines[0].text, "bra $00000200");
            ask(DebugCommand::WriteMemory {
                address: 0x2600_0010,
                bytes: vec![0x5A],
                space: None,
            })
            .unwrap();
            let read = ask(DebugCommand::ReadMemory {
                address: 0x0600_0010,
                len: 1,
                space: None,
            });
            assert!(matches!(read, Ok(DebugResponse::Memory(b)) if b == [0x5A]));
        }
        let sdram = handle_debug_command(
            record,
            DebugCommand::ReadMemory {
                address: 0x10,
                len: 1,
                space: Some("sdram".to_string()),
            },
        );
        assert!(matches!(sdram, Ok(DebugResponse::Memory(b)) if b == [0x5A]));
        let Ok(DebugResponse::ChipSnapshots(chips)) =
            handle_debug_command(record, DebugCommand::GetChipSnapshots)
        else {
            panic!("no chips");
        };
        assert!(chips.iter().any(|c| c.chip_id == "pwm"));
    }
}
