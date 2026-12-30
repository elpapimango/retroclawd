//! The `neogeo` machine adapter: profile, options and commands over the `neogeo` machine crate. It is linked into the program and answers the host through `adapter_api::MachineAdapter`: an instance registry
//! behind a mutex, every entry point wrapped by `adapter_api::guard`, and the plain fast path for `step`/`halted`/`pc`.
//! The machine crate forbids `unsafe`.

#![cfg_attr(not(feature = "debug"), allow(unused_mut))]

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
use adapter_api::{RegisterField, RegisterSnapshot};
use neogeo::system::{FRAME_CLOCKS, NeoGeo};

/// The console (AES) and the arcade board (MVS), `(id, display name)`. The console has its own BIOS and no coin inputs, calendar chip
/// or backup RAM (fact N60).
const CONSOLE: &str = "snk-neo-geo";
const MACHINES: [(&str, &str); 2] = [
    (CONSOLE, "SNK Neo Geo"),
    ("snk-neo-geo-mvs", "SNK Neo Geo MVS (arcade)"),
];
const ADAPTER_ID: &str = "retroclawd.neogeo.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();
/// The master clock in Hz (fact N4).
const MASTER_HZ: u64 = 24_000_000;
/// The sound chip's sample rate (fact Y1).
const AUDIO_RATE: u32 = ym2610::SAMPLE_RATE;

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine_id: &'static str,
    machine: NeoGeo,
    /// The BIOS set and the cartridge set the machine was built from, to build it again on a reset.
    sets: std::sync::Arc<(Vec<u8>, Vec<u8>)>,
    breakpoints: Vec<u64>,
    diag_file: Option<std::path::PathBuf>,
    reported: bool,
    /// The backup RAM's file and what was read from it (written back at exit when the machine changed it).
    backup: Option<(std::path::PathBuf, Vec<u8>)>,
    /// The memory card's file and what was read from it, the same way.
    card: Option<(std::path::PathBuf, Vec<u8>)>,
}

/// The card sizes the BIOS handles: 2 to 16 KiB in steps of 2 KiB (NeoGeo dev wiki, Memory card). A new card is 2 KiB, SNK's own.
const CARD_SIZES: std::ops::RangeInclusive<usize> = 0x800..=0x4000;
const NEW_CARD: usize = 0x800;

/// Writes `data` to `path` when it differs from `loaded` (a temporary file, then renamed).
fn write_back(path: &std::path::Path, loaded: &[u8], data: &[u8], what: &str) {
    if data == loaded {
        return;
    }
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, data)?;
        std::fs::rename(&temp, path)
    };
    if let Err(e) = write() {
        eprintln!("neogeo: cannot save the {what} to {}: {e}", path.display());
    }
}

/// Where the backup RAM is kept when the `backup_ram` option names no file: one file, as one MVS board keeps one RAM for
/// all its games.
const DEFAULT_BACKUP: &str = "saves/neogeo-backup.bin";

impl InstanceRecord {
    /// Writes the backup RAM to its file when the machine changed it (to a temporary file, then renamed).
    fn save_backup(&self) {
        if let Some((path, loaded)) = &self.backup {
            write_back(path, loaded, &self.machine.bus.backup, "backup RAM");
        }
        if let (Some((path, loaded)), Some(card)) = (&self.card, &self.machine.bus.card) {
            write_back(path, loaded, card, "memory card");
        }
    }

    /// Writes the stop report once, to the diagnostic file or stderr.
    fn after_step(&mut self) {
        if self.reported {
            return;
        }
        if let Some(report) = &self.machine.bus.stop {
            self.reported = true;
            match &self.diag_file {
                Some(path) => {
                    if let Err(e) = std::fs::write(path, report) {
                        eprintln!("neogeo: cannot write {}: {e}", path.display());
                    }
                }
                None => eprintln!("neogeo: {report}"),
            }
        }
    }
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        self.save_backup();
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

fn machine_profile(machine_id: &str, display_name: &str) -> MachineProfile {
    let console = machine_id == CONSOLE;
    // still taken on the console, where settings files have them from when it was the arcade board
    let describe = |text: &str| {
        if console {
            format!("Not used: the console has none (snk-neo-geo-mvs has). {text}")
        } else {
            text.to_string()
        }
    };
    MachineProfile {
        machine_id: machine_id.to_string(),
        display_name: display_name.to_string(),
        cpu_family: CpuFamily::M68k,
        default_region: Some("ntsc".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::Debug,
            MachineCapability::SaveState,
        ],
        media_kinds: vec![MediaKind::Cartridge],
        options: vec![
            MachineOptionInfo {
                required: true,
                ..option(
                    "rom",
                    MachineOptionKind::Text,
                    None,
                    "ROM image: the game's zip set (P, S, C, M and V files, as FBNeo and MAME sets are), a path or romm:<id>",
                )
            },
            MachineOptionInfo {
                required: true,
                ..option(
                    "rom_bios",
                    MachineOptionKind::File,
                    None,
                    if console {
                        "The system ROM set: neogeo.zip as a whole (write neogeo.zip#* for a file; --firmware auto finds it on RomM). The console runs neo-epo.bin or neo-po.bin, else the Universe BIOS (uni-bios_4_0.rom), and needs sm1.sm1, sfix.sfix and 000-lo.lo"
                    } else {
                        "The system ROM set: neogeo.zip as a whole (write neogeo.zip#* for a file; --firmware auto finds it on RomM): the 68000 BIOS files, sm1.sm1, sfix.sfix and 000-lo.lo"
                    },
                )
            },
            option(
                "backup_ram",
                MachineOptionKind::Text,
                Some(DebugValue::Text(DEFAULT_BACKUP.to_string())),
                &describe(
                    "Where the board's 64 KB backup RAM (settings, bookkeeping, game saves) is kept between sessions (default saves/neogeo-backup.bin; none: no file, the RAM starts empty each time); read at start, written at exit when it changed",
                ),
            ),
            option(
                "rtc_time",
                MachineOptionKind::Text,
                Some(DebugValue::Text("2000-01-01 00:00:00".to_string())),
                &describe(
                    "The calendar chip's date and time at power-on, YYYY-MM-DD HH:MM:SS (2000 to 2099; default 2000-01-01 00:00:00); it counts machine time from there, and the BIOS can set it",
                ),
            ),
            option(
                "memory_card",
                MachineOptionKind::Text,
                None,
                "A memory card in the slot: its file (an 8-bit card of 2 to 16 KiB; a missing file is a new, unformatted 2 KiB card the BIOS offers to format). Written at exit when it changed. Without it the slot is empty",
            ),
            option(
                "memory_card_protect",
                MachineOptionKind::Bool,
                Some(DebugValue::Bool(false)),
                "The memory card's write-protect switch",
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

/// The names and default host keys of the machine's inputs: player 1 arrows, Z X C V, Enter (Start) and Right Shift (Select); player 2 W A S D, F G H J,
/// 2 (Start) and 3 (Select); 5 and 6 are the coins and 9 the service key. The host sends a key's
/// own name (`Digit5`, `KeyZ`, `ArrowUp`, `ShiftRight`) when nothing is bound, so those are aliases too.
const KEYS: [(&str, &[&str]); 23] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["z", "keyz"]),
    ("Joy1B", &["x", "keyx"]),
    ("Joy1C", &["c", "keyc"]),
    ("Joy1D", &["v", "keyv"]),
    ("Start1", &["enter", "return"]),
    ("Select1", &["shift_right", "shiftright"]),
    ("Coin1", &["5", "digit5"]),
    ("Coin2", &["6", "digit6"]),
    ("Service", &["9", "digit9"]),
    ("Joy2Up", &["w", "keyw"]),
    ("Joy2Down", &["s", "keys"]),
    ("Joy2Left", &["a", "keya"]),
    ("Joy2Right", &["d", "keyd"]),
    ("Joy2A", &["f", "keyf"]),
    ("Joy2B", &["g", "keyg"]),
    ("Joy2C", &["h", "keyh"]),
    ("Joy2D", &["j", "keyj"]),
    ("Start2", &["2", "digit2"]),
    ("Select2", &["3", "digit3"]),
];

/// The console has the coin and service names too, so that settings made for both still load; there they press nothing.
fn key_names() -> Vec<MachineKeyInfo> {
    KEYS.iter()
        .map(|(name, aliases)| MachineKeyInfo::with_aliases(name, aliases))
        .collect()
}

fn metadata(machine_id: &str) -> MachineMetadata {
    MachineMetadata {
        machine_id: machine_id.to_string(),
        region: Some("ntsc".to_string()),
        frame_rate: (MASTER_HZ as u32, FRAME_CLOCKS as u32),
        audio_channels: 2,
        audio_sample_rate: AUDIO_RATE,
        ..MachineMetadata::default()
    }
}

/// The most a game set or the system set may be when read.
const MAX_GAME: u64 = 256 << 20;
const MAX_BIOS: u64 = 16 << 20;

fn read_set(option: &str, path: &str, limit: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("option \"{option}\": {path}: {e}"))?;
    if meta.len() > limit {
        return Err(format!(
            "option \"{option}\": {path} is {} bytes; at most {limit} are read",
            meta.len()
        ));
    }
    std::fs::read(path).map_err(|e| format!("option \"{option}\": {path}: {e}"))
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let Some(&(machine_id, _)) = MACHINES.iter().find(|(id, _)| *id == req.machine_id) else {
        return Err(format!(
            "unsupported machine id \"{}\" (adapter supports the Neo Geo)",
            req.machine_id
        ));
    };
    #[allow(unused_mut)]
    let mut diag_file: Option<std::path::PathBuf> = None;
    let mut game = None;
    let mut backup_file = None;
    let mut card_file: Option<std::path::PathBuf> = None;
    let mut card_protect = false;
    let mut rtc_time = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            #[cfg(feature = "debug")]
            ("diag_file", DebugValue::Text(v)) => diag_file = Some(std::path::PathBuf::from(v)),
            ("rom", DebugValue::Text(v)) => game = Some(read_set("rom", v, MAX_GAME)?),
            ("backup_ram", DebugValue::Text(v)) => backup_file = Some(std::path::PathBuf::from(v)),
            ("memory_card", DebugValue::Text(v)) => card_file = Some(std::path::PathBuf::from(v)),
            ("memory_card_protect", DebugValue::Bool(v)) => card_protect = *v,
            ("rtc_time", DebugValue::Text(v)) => {
                rtc_time = Some(
                    neogeo::rtc::parse_time(v).map_err(|e| format!("option \"rtc_time\": {e}"))?,
                );
            }
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {machine_id}"
                ));
            }
        }
    }
    let game = game.ok_or_else(|| "missing required option: rom".to_string())?;
    let bios = req
        .roms
        .iter()
        .find(|blob| blob.key.eq_ignore_ascii_case("rom_bios"))
        .map(|blob| blob.bytes.as_slice())
        .ok_or_else(|| "missing required binary blob: rom_bios".to_string())?;
    if bios.len() as u64 > MAX_BIOS {
        return Err(format!(
            "option \"rom_bios\": {} bytes is more than the {MAX_BIOS} read",
            bios.len()
        ));
    }
    let console = machine_id == CONSOLE;
    let mut machine = NeoGeo::from_sets(bios, &game, console)?;
    if let Some(t) = rtc_time {
        machine.bus.rtc_start = t;
    }
    let backup_path = backup_file.unwrap_or_else(|| std::path::PathBuf::from(DEFAULT_BACKUP));
    let no_file = console || backup_path.as_os_str() == "none";
    match std::fs::read(&backup_path) {
        _ if no_file => {}
        Ok(bytes) if bytes.len() == machine.bus.backup.len() => machine.bus.backup = bytes,
        Ok(bytes) => {
            return Err(format!(
                "option \"backup_ram\": {} is {} bytes, the backup RAM is {}",
                backup_path.display(),
                bytes.len(),
                machine.bus.backup.len()
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(format!(
                "option \"backup_ram\": {}: {e}",
                backup_path.display()
            ));
        }
    }
    let backup = (!no_file).then(|| (backup_path, machine.bus.backup.clone()));
    let card = match card_file {
        None => None,
        Some(path) => {
            let data = match std::fs::read(&path) {
                Ok(bytes) if CARD_SIZES.contains(&bytes.len()) && bytes.len() % 0x800 == 0 => bytes,
                Ok(bytes) => {
                    return Err(format!(
                        "option \"memory_card\": {} is {} bytes; a card is 2 to 16 KiB in steps of 2 KiB",
                        path.display(),
                        bytes.len()
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![0; NEW_CARD],
                Err(e) => {
                    return Err(format!("option \"memory_card\": {}: {e}", path.display()));
                }
            };
            // a new card is written at exit even when nothing changed it, so the file exists from then on
            let loaded = if path.exists() {
                data.clone()
            } else {
                Vec::new()
            };
            machine.bus.card = Some(data);
            machine.bus.card_protect = card_protect;
            Some((path, loaded))
        }
    };
    let sets = (bios.to_vec(), game);
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine_id,
            machine,
            sets: sets.into(),
            breakpoints: Vec::new(),
            diag_file,
            reported: false,
            backup,
            card,
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata(machine_id),
    })
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &NeoGeo) -> RegisterSnapshot {
    const D: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
    const A: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6"];
    let c = &machine.cpu;
    let field = |name: &str, value: u64, bits: u16| RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value,
        width_bits: bits,
    };
    let mut registers: Vec<RegisterField> = D
        .iter()
        .zip(c.d)
        .map(|(n, v)| field(n, u64::from(v), 32))
        .collect();
    registers.extend(A.iter().zip(c.a).map(|(n, v)| field(n, u64::from(v), 32)));
    registers.push(field("A7", u64::from(c.a7()), 32));
    registers.push(field("PC", u64::from(c.pc), 24));
    registers.push(field("SR", u64::from(c.sr()), 16));
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers,
        flags: Vec::new(),
    }
}

#[cfg(feature = "debug")]
fn z80_register_snapshot(machine: &NeoGeo) -> RegisterSnapshot {
    let registers = machine
        .z80
        .registers()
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

fn read_memory(machine: &NeoGeo, address: u64) -> u8 {
    machine.bus.peek(address as u32)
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
        #[cfg(feature = "debug")]
        DebugCommand::OnCpu { cpu, command } => match (cpu.as_str(), *command) {
            ("main", command) => handle_debug_command(record, command),
            ("z80", DebugCommand::GetRegisters) => Ok(DebugResponse::Registers(
                z80_register_snapshot(&record.machine),
            )),
            ("z80", _) => Err("the Z80 answers only for its registers".to_string()),
            (other, _) => Err(format!(
                "unknown cpu \"{other}\" (this machine has \"main\" and \"z80\")"
            )),
        },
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
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .write_log_mut()
                .enable(&neogeo::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            neogeo::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(vec![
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
                addr_width_bits: 18,
                bank_context: Vec::new(),
            },
            #[cfg(feature = "debug")]
            AddressSpaceInfo {
                name: "palette".to_string(),
                addr_width_bits: 14,
                bank_context: Vec::new(),
            },
        ])),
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
                        return Ok(read_memory(&record.machine, at));
                    }
                    (cfg!(feature = "debug") || space == "z80")
                        .then(|| record.machine.debug_space(space, at))
                        .flatten()
                        .ok_or_else(|| {
                            format!("unknown memory space \"{space}\" (main, z80, vram, palette)")
                        })
                })
                .collect::<Result<Vec<u8>, String>>()
                .map(DebugResponse::Memory)
        }
        DebugCommand::GetMachineMetadata => {
            Ok(DebugResponse::MachineMetadata(metadata(record.machine_id)))
        }
        _ => {
            Err("unsupported: this debug command is not implemented for the neogeo yet".to_string())
        }
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(MASTER_HZ)),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(60)),
        MachineCommand::RequestInterrupt => Ok(MachineResponse::Ack),
        MachineCommand::Reset => {
            // the reset button: the machine starts again from its BIOS; the battery-backed RAM keeps what it held
            let console = record.machine.bus.console;
            let mut fresh = NeoGeo::from_sets(&record.sets.0, &record.sets.1, console)?;
            fresh.bus.backup = std::mem::take(&mut record.machine.bus.backup);
            fresh.bus.card = record.machine.bus.card.take();
            fresh.bus.card_protect = record.machine.bus.card_protect;
            record.machine = fresh;
            record.reported = false;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let cycles = record.machine.step() as u32;
            record.after_step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: u64::from(record.machine.cpu.pc),
                halted: record.machine.bus.stop.is_some(),
            }))
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(neogeo::state::save(
            &record.machine,
        ))),
        MachineCommand::LoadState { bytes } => {
            neogeo::state::load(&mut record.machine, &bytes)?;
            record.reported = record.machine.bus.stop.is_some();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.bus.stop.is_some())),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc))),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| read_memory(&record.machine, address.wrapping_add(i)))
                .collect(),
        )),
        MachineCommand::KeyEvent { key, pressed } => {
            // the host sends a host key's own name ("5", "z", "up") when nothing is bound: turn an alias into the key's name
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
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record.machine.render_rgb();
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 2,
            sample_rate: AUDIO_RATE,
            samples: record.machine.drain_audio(),
        }),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => Ok(MachineResponse::Debug(handle_debug_command(
            record, command,
        )?)),
        _ => Err("unsupported: this command is not implemented for the neogeo yet".to_string()),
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
            profiles: MACHINES
                .iter()
                .map(|(id, name)| machine_profile(id, name))
                .collect(),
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
            let cycles = record.machine.step() as u32;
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
            .map_or(1, |r| u8::from(r.machine.bus.stop.is_some()))
    })
}

fn adapter_pc_wide_v1(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || adapter_pc_inner(instance))
}

fn adapter_pc_inner(instance: MachineInstanceHandle) -> u64 {
    let Ok(state) = state().lock() else {
        return 0;
    };
    state
        .instances
        .get(&instance)
        .map_or(0, |r| u64::from(r.machine.cpu.pc))
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_halted_v1(instance) != 0
}

/// A copy for run-ahead. It owns no file: the backup RAM, the memory card and the report stay with the original.
fn adapter_clone_instance(
    instance: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut state = state().lock().ok()?;
    let record = state.instances.get(&instance)?;
    let copy = InstanceRecord {
        machine_id: record.machine_id,
        machine: record.machine.clone(),
        sets: record.sets.clone(),
        breakpoints: record.breakpoints.clone(),
        diag_file: None,
        reported: record.reported,
        backup: None,
        card: None,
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
    fn the_profile_names_the_machine_and_two_cpus() {
        let machines = adapter_list_profiles(ListProfilesRequest {
            include_experimental: false,
        })
        .unwrap()
        .profiles;
        let ids: Vec<&str> = machines.iter().map(|p| p.machine_id.as_str()).collect();
        assert_eq!(ids, ["snk-neo-geo", "snk-neo-geo-mvs"]);
        for p in &machines {
            assert_eq!(p.cpus.len(), 2);
            assert!(p.options.iter().any(|o| o.key == "rom_bios" && o.required));
        }
    }

    #[test]
    fn the_host_key_names_resolve_to_machine_keys() {
        // with no binding the host sends a key's own name; every default alias must find its key
        let names = key_names();
        for (host, key) in [
            ("5", "Coin1"),
            ("z", "Joy1A"),
            ("up", "Joy1Up"),
            ("enter", "Start1"),
            ("shift_right", "Select1"),
            ("Digit5", "Coin1"),
            ("Digit6", "Coin2"),
            ("Digit9", "Service"),
            ("KeyZ", "Joy1A"),
            ("KeyV", "Joy1D"),
            ("ArrowUp", "Joy1Up"),
            ("ArrowRight", "Joy1Right"),
            ("Enter", "Start1"),
            ("ShiftRight", "Select1"),
            ("KeyW", "Joy2Up"),
            ("KeyJ", "Joy2D"),
            ("Digit2", "Start2"),
            ("Digit3", "Select2"),
        ] {
            let found = names
                .iter()
                .find(|i| i.matches(host))
                .map(|i| i.name.as_str());
            assert_eq!(found, Some(key), "{host}");
        }
    }

    /// A machine with a made-up BIOS that counts in work RAM.
    fn record() -> InstanceRecord {
        use neogeo::Bus;
        let mut bios = vec![0u8; neogeo::BIOS_SIZE];
        bios[0..8].copy_from_slice(&[0x00, 0x10, 0xF3, 0x00, 0x00, 0xC0, 0x04, 0x02]);
        let prog = [0x52, 0x79, 0x00, 0x10, 0x00, 0x00, 0x60, 0xF8];
        bios[0x402..0x402 + prog.len()].copy_from_slice(&prog);
        for w in bios.as_chunks_mut::<2>().0 {
            w.swap(0, 1);
        }
        let bus = Bus::new(
            bios,
            vec![0; 0x10_0000],
            vec![0; 0x2_0000],
            vec![0; 0x2_0000],
        );
        let graphics = neogeo::system::Graphics {
            sfix: vec![0; 0x2_0000].into(),
            lo: vec![0; 0x1_0000].into(),
            s: vec![0; 0x2_0000].into(),
            c: Default::default(),
        };
        InstanceRecord {
            machine_id: MACHINES[0].0,
            machine: NeoGeo::new(bus, graphics),
            sets: Default::default(),
            breakpoints: Vec::new(),
            diag_file: None,
            reported: false,
            backup: Some((std::path::PathBuf::from("unused"), Vec::new())),
            card: None,
        }
    }

    #[test]
    fn a_copy_runs_as_the_original_does_and_owns_no_file() {
        let handle = {
            let mut state = state().lock().unwrap();
            let handle = state.allocate_instance();
            state.instances.insert(handle, record());
            handle
        };
        let run = |h| {
            for _ in 0..3_000 {
                adapter_step_v1(h);
            }
        };
        let state_of = |h| {
            let state = state().lock().unwrap();
            neogeo::state::save(&state.instances.get(&h).unwrap().machine)
        };
        run(handle);
        let copy = ADAPTER
            .clone_instance(handle)
            .expect("the adapter copies")
            .expect("copy");
        {
            let state = state().lock().unwrap();
            let record = state.instances.get(&copy).unwrap();
            assert!(record.backup.is_none() && record.card.is_none());
        }
        run(handle);
        run(copy);
        assert_eq!(state_of(copy), state_of(handle));
        state()
            .lock()
            .unwrap()
            .instances
            .get_mut(&handle)
            .unwrap()
            .backup = None;
        adapter_destroy_instance(copy).unwrap();
        adapter_destroy_instance(handle).unwrap();
    }

    #[test]
    fn a_missing_set_or_bios_is_refused() {
        let request = MachineCreateRequest {
            machine_id: MACHINES[0].0.to_string(),
            region: None,
            roms: Vec::new(),
            options: Vec::new(),
        };
        assert!(create_machine(request).is_err());
    }
}
