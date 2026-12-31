//! The `pcengine` machine adapter: profile, options and commands over the `pcengine` machine crate. It is linked
//! into the program and answers the host through `adapter_api::MachineAdapter`: an instance registry behind a mutex,
//! every entry point wrapped by `adapter_api::guard`, and the plain fast path for `step`/`halted`/`pc`. The machine
//! crate forbids `unsafe`.

use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse};
use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, FnAdapter, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
#[cfg(feature = "debug")]
use adapter_api::{DisassemblyLine, NamedValue, RegisterField, RegisterSnapshot};
use pcengine::{CANVAS_W, Console, FRAME_CLOCKS, MASTER_HZ, PcEngine, SAMPLE_RATE, SystemCard};

const MACHINE_ID: &str = "nec-pc-engine";
/// The console with the CD-ROM² unit and a System Card (facts D1-D9).
const CD_MACHINE_ID: &str = "nec-pc-engine-cd";
/// A System Card dump: 256 KB.
const SYSCARD_SIZE: usize = 0x4_0000;
/// The System Cards `--firmware auto` knows (`machines/nec/firmware.toml`), by SHA-1.
const KNOWN_SYSCARDS: [(&str, &str); 5] = [
    ("syscard1", "a39a66da7de6ba94ab84d04eef7afeec7d4ee66a"),
    ("syscard2", "88da02e2503f7c32810f5d93a34849d470742b6d"),
    ("syscard2u", "2bea3dac98f84b2f2f469fa77ea720b8770d598d"),
    ("syscard3", "79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c"),
    ("syscard3u", "d02611d99921986147c753df14c7349b31d71950"),
];
const ADAPTER_ID: &str = "retroclawd.pcengine.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: PcEngine,
    breakpoints: Vec<u64>,
    /// The backup RAM's file and the contents read from it (written back at exit when they changed).
    backup: Option<(std::path::PathBuf, Vec<u8>)>,
    /// The discs of a playlist (one without) and which is in the drive.
    discs: Vec<std::path::PathBuf>,
    disc_index: usize,
    /// The machine's stop report has been printed.
    stop_reported: bool,
}

/// Where the backup unit's RAM is kept when the `backup_ram` option names no file: one file, as one backup unit
/// serves every card.
const DEFAULT_BACKUP: &str = "saves/pcengine-backup.bin";
/// The CD unit's backup RAM, kept apart from the HuCard console's (owner decision 2026-11-28).
const DEFAULT_CD_BACKUP: &str = "saves/pcengine-cd-backup.bin";

impl Drop for InstanceRecord {
    /// Writes the backup RAM to its file when the machine changed it (to a temporary file, then renamed).
    fn drop(&mut self) {
        let (Some((path, loaded)), Some(now)) = (&self.backup, self.machine.backup_ram()) else {
            return;
        };
        if now == &loaded[..] {
            return;
        }
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            let temp = path.with_extension("tmp");
            std::fs::write(&temp, now)?;
            std::fs::rename(&temp, path)
        };
        if let Err(e) = write() {
            eprintln!(
                "pcengine: could not write the backup RAM to {}: {e}",
                path.display()
            );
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

fn machine_profile() -> MachineProfile {
    MachineProfile {
        machine_id: MACHINE_ID.to_string(),
        display_name: "NEC PC Engine / TurboGrafx-16 (HuCard)".to_string(),
        cpu_family: CpuFamily::Other("huc6280".to_string()),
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
                key: "rom".to_string(),
                flag: "rom".to_string(),
                short: None,
                kind: MachineOptionKind::File,
                default: None,
                required: true,
                description: "ROM image (.pce, .tg16, .bin); a 512-byte copier header and bit-reversed US dumps are put right".to_string(),
            },
            MachineOptionInfo {
                key: "console".to_string(),
                flag: "console".to_string(),
                short: None,
                kind: MachineOptionKind::Enum {
                    choices: vec!["pce".to_string(), "tg16".to_string()],
                },
                default: Some(DebugValue::Text("tg16".to_string())),
                required: false,
                description: "Which console to be: the I/O port's bit 6 tells the game (tg16 = American TurboGrafx-16, bit clear, which US and Japanese games both accept; pce = Japanese PC Engine, bit set, which US games refuse)".to_string(),
            },
            MachineOptionInfo {
                key: "multitap".to_string(),
                flag: "multitap".to_string(),
                short: None,
                kind: MachineOptionKind::Bool,
                default: Some(DebugValue::Bool(false)),
                required: false,
                description: "Plug in the five-player multitap so the second pad's keys (Joy2*) and pads 3-5 are read".to_string(),
            },
            MachineOptionInfo {
                key: "supergrafx".to_string(),
                flag: "supergrafx".to_string(),
                short: None,
                kind: MachineOptionKind::Bool,
                default: Some(DebugValue::Bool(false)),
                required: false,
                description: "Be a SuperGrafx: a second video controller, the video priority controller and 32 KB of RAM (for .sgx cards)".to_string(),
            },
            MachineOptionInfo {
                key: "backup_ram".to_string(),
                flag: "backup-ram".to_string(),
                short: None,
                kind: MachineOptionKind::Text,
                default: Some(DebugValue::Text(DEFAULT_BACKUP.to_string())),
                required: false,
                description: "The backup unit's 2 KB RAM (game saves): its file (default saves/pcengine-backup.bin; a missing file is a newly formatted RAM), read at start and written at exit when it changed; none: the unit with no file; off: no backup unit".to_string(),
            },
        ],
        key_names: key_names(),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "HuC6280".to_string(),
            family: CpuFamily::Other("huc6280".to_string()),
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The `pcengine-cd` profile: the HuCard console's, with the disc and the System Card instead of a card.
fn cd_profile() -> MachineProfile {
    let mut p = machine_profile();
    p.machine_id = CD_MACHINE_ID.to_string();
    p.display_name = "NEC PC Engine CD-ROM² / Super CD-ROM² (TurboGrafx-CD)".to_string();
    p.media_kinds = vec![MediaKind::Other("disc-path".to_string())];
    p.options
        .retain(|o| matches!(o.key.as_str(), "console" | "multitap" | "backup_ram"));
    for o in &mut p.options {
        if o.key == "backup_ram" {
            o.default = Some(DebugValue::Text(DEFAULT_CD_BACKUP.to_string()));
            o.description = "The CD unit's 2 KB backup RAM (game saves): its file (default saves/pcengine-cd-backup.bin; a missing file is a newly formatted RAM), read at start and written at exit when it changed; none: no file".to_string();
        }
    }
    p.options.insert(
        0,
        MachineOptionInfo {
            key: "disc".to_string(),
            flag: "disc".to_string(),
            short: None,
            kind: MachineOptionKind::Text,
            default: None,
            required: true,
            description: "The CD: a .chd, a .cue sheet (with its .bin files beside it) or an .iso; a .zip or romm:<id> holding one is unpacked first; an .m3u lists the discs of a game with several (the next_disk and prev_disk keys change them)".to_string(),
        },
    );
    p.options.push(MachineOptionInfo {
        key: "arcade_card".to_string(),
        flag: "arcade-card".to_string(),
        short: None,
        kind: MachineOptionKind::Bool,
        default: Some(DebugValue::Bool(false)),
        required: false,
        description: "The Arcade Card with its 2 MB of RAM, for the games that ask for it (needs system_card 3)".to_string(),
    });
    p.options.insert(
        1,
        MachineOptionInfo {
            key: "rom_syscard".to_string(),
            flag: "rom-syscard".to_string(),
            short: None,
            kind: MachineOptionKind::File,
            default: None,
            required: true,
            description: "The System Card (262144 bytes), the HuCard that starts CD games; --firmware auto picks the one system_card and console ask for".to_string(),
        },
    );
    p.options.insert(
        2,
        MachineOptionInfo {
            key: "system_card".to_string(),
            flag: "system-card".to_string(),
            short: None,
            kind: MachineOptionKind::Enum {
                choices: vec!["1".to_string(), "2".to_string(), "3".to_string()],
            },
            default: Some(DebugValue::Text("3".to_string())),
            required: false,
            description: "Which System Card: 1 or 2 (CD-ROM², 64 KB of RAM) or 3 (Super CD-ROM², 192 KB more, for Super CD games); there is no American card 1".to_string(),
        },
    );
    p
}

/// A warning for a System Card that is none of the known dumps (it is used anyway).
fn syscard_warning(bytes: &[u8]) -> Option<String> {
    use sha1::{Digest, Sha1};
    let hash: String = Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if KNOWN_SYSCARDS.iter().any(|(_, h)| *h == hash) {
        return None;
    }
    let known: Vec<String> = KNOWN_SYSCARDS
        .iter()
        .map(|(n, h)| format!("{n} {h}"))
        .collect();
    Some(format!(
        "pcengine-cd: the System Card (SHA-1 {hash}) is none of the known ones ({}); using it anyway",
        known.join(", ")
    ))
}

/// The inputs and their default host keys: arrows, Z (I), X (II), Right Shift (Select), Enter (Run).
const KEYS: [(&str, &[&str]); 16] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1I", &["x", "keyx"]),
    ("Joy1II", &["z", "keyz"]),
    ("Joy1Select", &["shift_right", "shiftright"]),
    ("Joy1Run", &["enter", "return"]),
    ("Joy2Up", &[]),
    ("Joy2Down", &[]),
    ("Joy2Left", &[]),
    ("Joy2Right", &[]),
    ("Joy2I", &[]),
    ("Joy2II", &[]),
    ("Joy2Select", &[]),
    ("Joy2Run", &[]),
];

fn key_names() -> Vec<MachineKeyInfo> {
    KEYS.iter()
        .map(|(name, aliases)| MachineKeyInfo::with_aliases(name, aliases))
        .collect()
}

fn metadata(machine_id: &str) -> MachineMetadata {
    MachineMetadata {
        machine_id: machine_id.to_string(),
        region: Some("ntsc".to_string()),
        frame_rate: (MASTER_HZ as u32, FRAME_CLOCKS),
        // 512 dots across a 4:3 picture of about 240 lines
        pixel_aspect: (5, 8),
        audio_channels: 2,
        audio_sample_rate: SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

const MAX_CARD: usize = 0x28_0200;

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let cd = match req.machine_id.as_str() {
        MACHINE_ID => false,
        CD_MACHINE_ID => true,
        other => {
            return Err(format!(
                "unsupported machine id \"{other}\" (adapter supports pcengine and pcengine-cd)"
            ));
        }
    };
    let id = req.machine_id.clone();
    let mut console = Console::TurboGrafx16;
    let mut multitap = false;
    let mut backup_option: Option<String> = None;
    let mut supergrafx = false;
    let mut disc_path: Option<String> = None;
    let mut system_card = SystemCard::Three;
    let mut arcade_card = false;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("multitap", DebugValue::Bool(v)) => multitap = *v,
            ("supergrafx", DebugValue::Bool(v)) if !cd => supergrafx = *v,
            ("disc", DebugValue::Text(v)) if cd => disc_path = Some(v.clone()),
            ("arcade_card", DebugValue::Bool(v)) if cd => arcade_card = *v,
            ("system_card", DebugValue::Text(v)) if cd => {
                system_card = SystemCard::from_option(v)?;
            }
            ("backup_ram", DebugValue::Text(v)) => backup_option = Some(v.clone()),
            ("console", DebugValue::Text(v)) => {
                console = match v.as_str() {
                    "pce" => Console::PcEngine,
                    "tg16" => Console::TurboGrafx16,
                    other => {
                        return Err(format!(
                            "option \"console\": \"{other}\" is not pce or tg16"
                        ));
                    }
                };
            }
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {id}"
                ));
            }
        }
    }
    let mut discs = Vec::new();
    let mut machine = if cd {
        let path = disc_path.ok_or_else(|| "missing required option: disc".to_string())?;
        discs = disc::discs_of(std::path::Path::new(&path))
            .map_err(|e| format!("option \"disc\": {path}: {e}"))?;
        if arcade_card && system_card != SystemCard::Three {
            return Err("option \"arcade_card\" needs system_card 3".to_string());
        }
        let mut machine = cd_machine(&req, &discs[0], system_card, console)?;
        if let Some(cd) = machine.cd_mut() {
            cd.set_arcade_card(arcade_card);
        }
        machine
    } else {
        card_machine(&req, console)?
    };
    machine.set_multitap(multitap);
    if !cd {
        machine.set_supergrafx(supergrafx);
    }
    if cd && backup_option.as_deref() == Some("off") {
        return Err("option \"backup_ram\": off is for the HuCard console; the CD unit always has its backup RAM (use none to keep no file)".to_string());
    }
    let default_backup = if cd {
        DEFAULT_CD_BACKUP
    } else {
        DEFAULT_BACKUP
    };
    let backup = match backup_option.as_deref() {
        Some("off") if !cd => {
            machine.set_backup_ram(None)?;
            None
        }
        Some("none") => None,
        other => {
            let path = std::path::PathBuf::from(other.unwrap_or(default_backup));
            match std::fs::read(&path) {
                Ok(bytes) => machine
                    .set_backup_ram(Some(bytes))
                    .map_err(|e| format!("option \"backup_ram\": {}: {e}", path.display()))?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("option \"backup_ram\": {}: {e}", path.display())),
            }
            let loaded = machine.backup_ram().map(<[u8]>::to_vec).unwrap_or_default();
            Some((path, loaded))
        }
    };
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            breakpoints: Vec::new(),
            backup,
            discs,
            disc_index: 0,
            stop_reported: false,
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata(&id),
    })
}

/// The CD-ROM² console: the System Card in the slot and the disc in the drive.
fn cd_machine(
    req: &MachineCreateRequest,
    disc: &std::path::Path,
    card: SystemCard,
    console: Console,
) -> Result<PcEngine, String> {
    let syscard = req
        .roms
        .iter()
        .find(|blob| blob.key.eq_ignore_ascii_case("rom_syscard"))
        .map(|blob| blob.bytes.clone())
        .ok_or_else(|| {
            "missing required binary blob: rom_syscard (the System Card; --firmware auto finds it)"
                .to_string()
        })?;
    if syscard.len() != SYSCARD_SIZE {
        return Err(format!(
            "option \"rom_syscard\": {} bytes is not a System Card ({SYSCARD_SIZE} bytes)",
            syscard.len()
        ));
    }
    if let Some(w) = syscard_warning(&syscard) {
        eprintln!("{w}");
    }
    let disc =
        disc::Disc::open(disc).map_err(|e| format!("option \"disc\": {}: {e}", disc.display()))?;
    PcEngine::from_cd(syscard, disc, console, card)
}

/// The HuCard console.
fn card_machine(req: &MachineCreateRequest, console: Console) -> Result<PcEngine, String> {
    let rom = req
        .roms
        .iter()
        .find(|blob| blob.key.eq_ignore_ascii_case("rom"))
        .map(|blob| blob.bytes.clone())
        .ok_or_else(|| "missing required binary blob: rom".to_string())?;
    if rom.len() > MAX_CARD {
        return Err(format!(
            "option \"rom\": {} bytes is more than a HuCard's {MAX_CARD}",
            rom.len()
        ));
    }
    PcEngine::from_card(rom, console)
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &PcEngine) -> RegisterSnapshot {
    let c = &machine.cpu;
    let field = |name: &str, value: u64, bits: u16| RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value,
        width_bits: bits,
    };
    let mut registers = vec![
        field("A", u64::from(c.a), 8),
        field("X", u64::from(c.x), 8),
        field("Y", u64::from(c.y), 8),
        field("S", u64::from(c.s), 8),
        field("PC", u64::from(c.pc), 16),
        field("P", u64::from(c.p), 8),
    ];
    for (i, m) in c.mpr.iter().enumerate() {
        registers.push(field(&format!("MPR{i}"), u64::from(*m), 8));
    }
    let flag = |name: &str, bit: u8| NamedValue {
        key: name.to_string(),
        value: DebugValue::Bool(c.p & bit != 0),
    };
    RegisterSnapshot {
        cpu_family: CpuFamily::Other("huc6280".to_string()),
        registers,
        flags: vec![
            flag("N", huc6280::FLAG_N),
            flag("V", huc6280::FLAG_V),
            flag("T", huc6280::FLAG_T),
            flag("B", huc6280::FLAG_B),
            flag("D", huc6280::FLAG_D),
            flag("I", huc6280::FLAG_I),
            flag("Z", huc6280::FLAG_Z),
            flag("C", huc6280::FLAG_C),
        ],
    }
}

fn read_memory(machine: &PcEngine, space: Option<&str>, address: u64) -> u8 {
    match space {
        Some("physical") => machine.peek(address as u32 & 0x1F_FFFF),
        _ => machine.peek_logical(address as u16),
    }
}

#[cfg(feature = "debug")]
fn disassemble(machine: &PcEngine, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut out = Vec::new();
    let mut pc = start as u16;
    for _ in 0..lines {
        let bytes: Vec<u8> = (0..7)
            .map(|i| machine.peek_logical(pc.wrapping_add(i)))
            .collect();
        let (text, len) = huc6280::disassemble::disassemble(&bytes, pc);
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
            record
                .machine
                .write_log_mut()
                .enable(&pcengine::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            pcengine::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(vec![
            AddressSpaceInfo {
                name: "main".to_string(),
                addr_width_bits: 16,
                bank_context: Vec::new(),
            },
            AddressSpaceInfo {
                name: "physical".to_string(),
                addr_width_bits: 21,
                bank_context: Vec::new(),
            },
        ])),
        DebugCommand::ReadMemory {
            address,
            len,
            space,
        } => Ok(DebugResponse::Memory(
            (0..u64::from(len))
                .map(|i| read_memory(&record.machine, space.as_deref(), address.wrapping_add(i)))
                .collect(),
        )),
        DebugCommand::GetDisassembly { start, lines } => {
            let start = start.unwrap_or_else(|| u64::from(record.machine.cpu.pc));
            Ok(DebugResponse::Disassembly(disassemble(
                &record.machine,
                start,
                lines,
            )))
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata(
            if record.machine.cd().is_some() {
                CD_MACHINE_ID
            } else {
                MACHINE_ID
            },
        ))),
        DebugCommand::OnCpu { command, .. } => handle_debug_command(record, *command),
        _ => Err(
            "unsupported: this debug command is not implemented for the pcengine yet".to_string(),
        ),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(MASTER_HZ)),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(60)),
        // the frame now running ends just before the vertical blank starts, as the reference's do (fact M15: a press set between
        // frames reaches the System Card's blank-time pad read); asked at each frame's start it is the colour encoder's 262 or
        // 263 lines (facts V16, V17), less what the last instruction ran past
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::GetFrameRate => Ok(MachineResponse::FrameRate(
            MASTER_HZ as u32,
            record.machine.clocks_to_frame_end(),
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
                halted: false,
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(false)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc))),
        MachineCommand::ReadMemory {
            address,
            len,
            space,
        } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| read_memory(&record.machine, space.as_deref(), address.wrapping_add(i)))
                .collect(),
        )),
        MachineCommand::KeyEvent { key, pressed } => {
            let canonical = key_names()
                .into_iter()
                .find(|info| info.matches(&key))
                .map_or(key.clone(), |info| info.name);
            if record.machine.set_key(&canonical, pressed) {
                Ok(MachineResponse::Ack)
            } else {
                Err(format!("unknown key \"{key}\" (try --list-keys)"))
            }
        }
        MachineCommand::StepDisc { forward } => {
            let count = record.discs.len();
            let Some(cd) = record.machine.cd_mut().filter(|_| count > 1) else {
                return Err(
                    "there is no other disc: start with --disc list.m3u, a list of the game's discs"
                        .to_string(),
                );
            };
            let next = (record.disc_index + if forward { 1 } else { count - 1 }) % count;
            let path = &record.discs[next];
            let disc = disc::Disc::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            cd.change_disc(disc);
            record.disc_index = next;
            Ok(MachineResponse::DiscChanged {
                number: next as u32 + 1,
                count: count as u32,
            })
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.machine.save_state())),
        MachineCommand::LoadState { bytes } => {
            record.machine.load_state(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record.machine.render_rgb();
            debug_assert_eq!(width as usize, CANVAS_W);
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            samples: record.machine.drain_audio(),
        }),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => Ok(MachineResponse::Debug(handle_debug_command(
            record, command,
        )?)),
        _ => Err("unsupported: this command is not implemented for the pcengine yet".to_string()),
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
            profiles: vec![machine_profile(), cd_profile()],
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
    adapter_api::guard::guarded("step", 4, || {
        let Ok(mut state) = state().lock() else {
            return 0;
        };
        match state.instances.get_mut(&instance) {
            Some(record) => {
                let clocks = record.machine.step();
                if !record.stop_reported
                    && let Some(why) = record.machine.stopped()
                {
                    eprintln!("pcengine-cd stopped: {why}");
                    record.stop_reported = true;
                }
                clocks
            }
            None => 0,
        }
    })
}

/// One instruction and whether a frame ended in it: frames end where the video does (fact M15).
fn adapter_step_frame(instance: MachineInstanceHandle) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || {
        let Ok(mut state) = state().lock() else {
            return (0, false);
        };
        match state.instances.get_mut(&instance) {
            Some(record) => {
                let (clocks, end) = record.machine.step_frame();
                if !record.stop_reported
                    && let Some(why) = record.machine.stopped()
                {
                    eprintln!("pcengine-cd stopped: {why}");
                    record.stop_reported = true;
                }
                (clocks, end)
            }
            None => (0, false),
        }
    })
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_api::guard::has_crashed()
        || !state().lock().is_ok_and(|s| {
            s.instances
                .get(&instance)
                .is_some_and(|r| r.machine.stopped().is_none())
        })
}

fn adapter_pc_wide_v1(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || {
        let Ok(state) = state().lock() else {
            return 0;
        };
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
        machine: record.machine.clone(),
        breakpoints: record.breakpoints.clone(),
        backup: None,
        discs: record.discs.clone(),
        disc_index: record.disc_index,
        stop_reported: record.stop_reported,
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

    #[test]
    fn the_profile_names_the_machine() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "nec-pc-engine");
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
    }

    #[test]
    fn the_host_key_names_resolve_to_machine_keys() {
        let names = key_names();
        for (host, key) in [
            ("z", "Joy1II"),
            ("KeyX", "Joy1I"),
            ("up", "Joy1Up"),
            ("Enter", "Joy1Run"),
            ("ShiftRight", "Joy1Select"),
            ("ArrowLeft", "Joy1Left"),
        ] {
            let found = names
                .iter()
                .find(|i| i.matches(host))
                .map(|i| i.name.as_str());
            assert_eq!(found, Some(key), "{host}");
        }
    }

    #[cfg(feature = "debug")]
    fn cd_request(options: Vec<(&str, DebugValue)>, syscard: Vec<u8>) -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: CD_MACHINE_ID.to_string(),
            region: None,
            roms: vec![adapter_api::BinaryBlob {
                key: "rom_syscard".to_string(),
                bytes: syscard,
            }],
            options: options
                .into_iter()
                .map(|(k, v)| NamedValue {
                    key: k.to_string(),
                    value: v,
                })
                .collect(),
        }
    }

    #[cfg(feature = "debug")]
    /// A blank 256 KB "card" whose reset vector points at a spin loop.
    fn blank_syscard() -> Vec<u8> {
        let mut rom = vec![0xEAu8; SYSCARD_SIZE];
        rom[0] = 0x80; // BRA -2
        rom[1] = 0xFE;
        rom[0x1FFE] = 0x00;
        rom[0x1FFF] = 0xE0;
        rom
    }

    #[cfg(feature = "debug")]
    /// A folder of its own for a test's files (tests run at once, so one shared folder raced):
    /// `<temp>/retroclawd-pce-adapter-tests/<process>-<tag>-<n>`; the first call of a process removes what earlier
    /// processes left there.
    fn scratch_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join("retroclawd-pce-adapter-tests");
        let pid = std::process::id();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        if n == 0
            && let Ok(entries) = std::fs::read_dir(&root)
        {
            let mine = format!("{pid}-");
            for entry in entries.flatten() {
                if !entry.file_name().to_string_lossy().starts_with(&mine) {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let dir = root.join(format!("{pid}-{tag}-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(feature = "debug")]
    fn a_cue() -> String {
        let cue = disc::builder::write_disc(
            &scratch_dir("cue"),
            "t",
            &[disc::builder::BuildTrack {
                kind: disc::cue::TrackKind::Mode1Raw,
                sectors: 4,
                fill: disc::builder::Fill::Pattern,
            }],
        )
        .unwrap();
        cue.display().to_string()
    }

    #[test]
    fn the_cd_profile_names_its_options() {
        let p = cd_profile();
        assert_eq!(p.machine_id, "nec-pc-engine-cd");
        let keys: Vec<&str> = p.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "disc",
                "rom_syscard",
                "system_card",
                "console",
                "multitap",
                "backup_ram",
                "arcade_card"
            ]
        );
        assert!(p.options[0].required && p.options[1].required);
        assert_eq!(
            p.options[2].default,
            Some(DebugValue::Text("3".to_string()))
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn card_1_on_a_turbografx_is_accepted() {
        // a Japanese System Card 1 in a TurboGrafx-16 (through an adapter): the I/O port's bit 6 reads clear, as Beetle
        // PCE Fast shows for every card
        let made = create_machine(cd_request(
            vec![
                ("disc", DebugValue::Text(a_cue())),
                ("system_card", DebugValue::Text("1".to_string())),
                ("console", DebugValue::Text("tg16".to_string())),
            ],
            blank_syscard(),
        ));
        assert!(made.is_ok(), "{:?}", made.err());
    }

    #[test]
    fn the_console_defaults_to_the_turbografx() {
        // owner decision 2026-11-29: bit 6 clear unless console pce is chosen, so US and Japanese cards both run
        for profile in [machine_profile(), cd_profile()] {
            let console = profile.options.iter().find(|o| o.key == "console").unwrap();
            assert_eq!(console.default, Some(DebugValue::Text("tg16".to_string())));
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_missing_disc_is_named_in_the_error() {
        let err = create_machine(cd_request(
            vec![("disc", DebugValue::Text("no/such/game.cue".to_string()))],
            blank_syscard(),
        ))
        .unwrap_err();
        assert!(err.contains("no/such/game.cue"), "{err}");
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_file_that_is_not_a_cd_image_is_refused() {
        let dir = scratch_dir("bad");
        let iso = dir.join("bad.iso");
        std::fs::write(&iso, [0u8; 100]).unwrap();
        let err = create_machine(cd_request(
            vec![("disc", DebugValue::Text(iso.display().to_string()))],
            blank_syscard(),
        ))
        .unwrap_err();
        assert!(err.contains("bad.iso"), "{err}");
    }

    #[cfg(feature = "debug")]
    #[test]
    fn an_unknown_system_card_is_accepted_with_a_warning() {
        let warning = syscard_warning(&blank_syscard()).unwrap();
        assert!(
            warning.contains("79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c"),
            "{warning}"
        );
        let made = create_machine(cd_request(
            vec![
                ("disc", DebugValue::Text(a_cue())),
                ("backup_ram", DebugValue::Text("none".to_string())),
            ],
            blank_syscard(),
        ));
        assert!(made.is_ok(), "{:?}", made.err());
    }

    #[cfg(feature = "debug")]
    #[test]
    fn backup_ram_off_is_refused_on_the_cd_console() {
        let err = create_machine(cd_request(
            vec![
                ("disc", DebugValue::Text(a_cue())),
                ("backup_ram", DebugValue::Text("off".to_string())),
            ],
            blank_syscard(),
        ))
        .unwrap_err();
        assert!(err.contains("backup_ram") && err.contains("none"), "{err}");
        assert!(!std::path::Path::new("off").exists());
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_card_of_the_wrong_size_is_refused() {
        let err = create_machine(cd_request(
            vec![("disc", DebugValue::Text(a_cue()))],
            vec![0; 1000],
        ))
        .unwrap_err();
        assert!(err.contains("rom_syscard"), "{err}");
    }

    #[test]
    fn a_missing_card_is_refused() {
        let request = MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: None,
            roms: Vec::new(),
            options: Vec::new(),
        };
        assert!(create_machine(request).is_err());
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_copy_has_the_same_state_and_owns_no_file() {
        let mut card = vec![0u8; 0x8000];
        card[0x1FFE..0x2000].copy_from_slice(&0xE000u16.to_le_bytes());
        let request = MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: None,
            roms: vec![adapter_api::BinaryBlob {
                key: "rom".to_string(),
                bytes: card,
            }],
            options: vec![NamedValue {
                key: "backup_ram".to_string(),
                value: DebugValue::Text("none".to_string()),
            }],
        };
        let handle = create_machine(request).unwrap().instance;
        state().lock().unwrap().record_mut(handle).unwrap().backup =
            Some((std::path::PathBuf::from("unused"), Vec::new()));
        let run = |h| {
            for _ in 0..2_000 {
                adapter_step_v1(h);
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
                .backup
                .is_none()
        );
        run(handle);
        run(copy);
        assert_eq!(state_of(copy), state_of(handle));
        state().lock().unwrap().record_mut(handle).unwrap().backup = None;
        adapter_destroy_instance(copy).unwrap();
        adapter_destroy_instance(handle).unwrap();
    }
}
