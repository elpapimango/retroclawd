//! The `arcade` machine adapter: one machine for every arcade board. The game is found from the zip's checksums
//! (`arcade-set`) and names its board.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, DebugCommand, DebugResponse};
use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, FnAdapter, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use arcade_set::{Game, MAX_ZIP};

mod boards;
mod cave_dips;
mod cps1_dips;
mod m72_dips;
use boards::{Banks, Board, Dip, Regions};

const MACHINE_ID: &str = "arcade";
const ADAPTER_ID: &str = "retroclawd.arcade.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();

/// The switch banks for a `name=value,name=value` text, on top of the board's factory settings.
fn parse_dips(dips: &[Dip], mut banks: Banks, text: &str) -> Result<Banks, String> {
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let Some(&(name, bank, mask, values)) = dips.iter().find(|d| d.0 == name.trim()) else {
            let names: Vec<&str> = dips.iter().map(|d| d.0).collect();
            return Err(format!(
                "option \"dips\": no switch \"{name}\" (there are {})",
                names.join(", ")
            ));
        };
        let Some((_, bits)) = values.iter().find(|v| v.0 == value.trim()) else {
            let all: Vec<&str> = values.iter().map(|v| v.0).collect();
            return Err(format!(
                "option \"dips\": {name} is one of {}, not \"{value}\"",
                all.join(", ")
            ));
        };
        banks[bank] = (banks[bank] & !mask) | bits;
    }
    Ok(banks)
}

/// Reads `YYYY-MM-DD HH:MM:SS`, 2000 to 2099, as `Board::set_clock` takes it.
fn parse_time(text: &str) -> Option<[u8; 7]> {
    let (date, time) = text.trim().split_once(' ')?;
    let fields: Vec<u16> = date
        .split('-')
        .chain(time.split(':'))
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let &[
        year @ 2000..=2099,
        month @ 1..=12,
        day,
        hour @ 0..24,
        minute @ 0..60,
        second @ 0..60,
    ] = fields.as_slice()
    else {
        return None;
    };
    let leap = u16::from(year % 4 == 0);
    let days = [31, 28 + leap, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let month_days = &days[..usize::from(month)];
    if day == 0 || day > *month_days.last()? {
        return None;
    }
    // 1 January 2000 was a Saturday
    let past = month_days.iter().sum::<u16>() - month_days.last()? + day - 1;
    let years = year - 2000;
    let week_day = (6 + years * 365 + years.div_ceil(4) + past) % 7 + 1;
    let bcd = |n: u16| (((n / 10) << 4) | (n % 10)) as u8;
    Some([second, minute, hour, week_day, day, month, years].map(bcd))
}

struct InstanceRecord {
    machine: Box<dyn Board>,
    game: &'static Game,
    /// The ROMs, to build the board again on a reset.
    regions: std::sync::Arc<Regions>,
    dips: Banks,
    breakpoints: Vec<u64>,
    /// The chips whose writes are logged, for the board a reset builds.
    #[cfg(feature = "debug")]
    logged: Vec<String>,
    /// What a board's clock starts at.
    clock: Option<[u8; 7]>,
    /// Where the board's settings memory is kept, and what the file holds.
    nvram: Option<(PathBuf, Vec<u8>)>,
}

impl Drop for InstanceRecord {
    /// Writes the settings memory to its file when the game changed it (to a temporary file, then renamed).
    fn drop(&mut self) {
        let (Some((path, saved)), Some(now)) = (&self.nvram, self.machine.nvram()) else {
            return;
        };
        if now == *saved {
            return;
        }
        let part = path.with_extension("nv.part");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&part, now))
            .and_then(|()| std::fs::rename(&part, path));
        if let Err(e) = written {
            eprintln!("arcade: could not save {}: {e}", path.display());
        }
    }
}

/// What a state starts with: it goes back only into the game it was saved from.
const STATE_MAGIC: &[u8] = b"ARCS\x01";

impl InstanceRecord {
    fn new(game: &'static Game, regions: Regions, dips: &str) -> Result<Self, String> {
        let mut machine = boards::build(game, &regions)?;
        let info = machine.info();
        let dips = parse_dips(info.dips, info.default_dips, dips)?;
        machine.set_dips(dips);
        Ok(InstanceRecord {
            machine,
            game,
            regions: std::sync::Arc::new(regions),
            dips,
            breakpoints: Vec::new(),
            #[cfg(feature = "debug")]
            logged: Vec::new(),
            clock: None,
            nvram: None,
        })
    }

    /// Reads the settings memory from the file `option` names and keeps it there from now on; "none" keeps it in memory
    /// only. A board without such a memory takes no notice.
    fn keep_nvram(&mut self, option: Option<String>) -> Result<(), String> {
        let path = option.unwrap_or_else(|| format!("saves/arcade-{}.nv", self.game.name));
        let Some(blank) = self.machine.nvram().filter(|_| path != "none") else {
            return Ok(());
        };
        let path = PathBuf::from(path);
        let fail = |e: &dyn std::fmt::Display| format!("option \"nvram\": {}: {e}", path.display());
        let saved = match std::fs::read(&path) {
            Ok(bytes) if self.machine.set_nvram(&bytes) => bytes,
            Ok(bytes) => {
                return Err(fail(&format!(
                    "{} bytes, the board keeps {}",
                    bytes.len(),
                    blank.len()
                )));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => blank,
            Err(e) => return Err(fail(&e)),
        };
        self.nvram = Some((path, saved));
        Ok(())
    }

    fn set_clock(&mut self) {
        if let Some(time) = self.clock {
            self.machine.set_clock(time);
        }
    }

    /// The game's name and the checksums of its files.
    fn identity(&self) -> Vec<u8> {
        let mut id = STATE_MAGIC.to_vec();
        id.push(self.game.name.len() as u8);
        id.extend(self.game.name.as_bytes());
        for f in &self.game.files {
            id.extend(f.crc.to_le_bytes());
        }
        id
    }

    fn save(&self) -> Vec<u8> {
        let mut out = self.identity();
        out.extend(self.machine.save_state());
        out
    }

    fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        let identity = self.identity();
        if let Some(state) = bytes.strip_prefix(identity.as_slice()) {
            return self.machine.load_state(state);
        }
        let saved = bytes
            .strip_prefix(STATE_MAGIC)
            .and_then(|rest| rest.split_first())
            .and_then(|(&len, rest)| rest.get(..usize::from(len)))
            .map(String::from_utf8_lossy);
        Err(match saved {
            Some(name) => format!(
                "the state is of {name} and the game is {}, or their ROMs differ",
                self.game.name
            ),
            None => "not an arcade state".to_string(),
        })
    }
}

#[derive(Default)]
struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

impl AdapterState {
    fn insert(&mut self, record: InstanceRecord) -> MachineInstanceHandle {
        self.next_instance = self.next_instance.wrapping_add(1).max(1);
        self.instances.insert(self.next_instance, record);
        self.next_instance
    }
}

fn state() -> &'static Mutex<AdapterState> {
    static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

fn lock() -> Result<std::sync::MutexGuard<'static, AdapterState>, String> {
    state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())
}

/// The cabinet's controls and the host keys that press them unbound: the same as the Neo Geo's.
const KEYS: [(&str, &[&str]); 47] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["z", "keyz"]),
    ("Joy1B", &["x", "keyx"]),
    ("Joy1C", &["c", "keyc"]),
    ("Joy1D", &["v", "keyv"]),
    ("Joy1E", &["b", "keyb"]),
    ("Joy1F", &["n", "keyn"]),
    ("Start1", &["enter", "return"]),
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
    ("Joy2E", &["k", "keyk"]),
    ("Joy2F", &["l", "keyl"]),
    ("Start2", &["2", "digit2"]),
    // a third player has a pad: the keyboard is used up
    ("Joy3Up", &[]),
    ("Joy3Down", &[]),
    ("Joy3Left", &[]),
    ("Joy3Right", &[]),
    ("Joy3A", &[]),
    ("Joy3B", &[]),
    ("Joy3C", &[]),
    ("Start3", &["3", "digit3"]),
    ("Coin3", &["7", "digit7"]),
    ("Joy4Up", &[]),
    ("Joy4Down", &[]),
    ("Joy4Left", &[]),
    ("Joy4Right", &[]),
    ("Joy4A", &[]),
    ("Joy4B", &[]),
    ("Joy4C", &[]),
    ("Start4", &["4", "digit4"]),
    ("Coin4", &["8", "digit8"]),
    // the dials of Forgotten Worlds, which aim
    ("Dial1Left", &["q", "keyq"]),
    ("Dial1Right", &["e", "keye"]),
    ("Dial2Left", &["r", "keyr"]),
    ("Dial2Right", &["t", "keyt"]),
];

fn key_names() -> Vec<MachineKeyInfo> {
    KEYS.iter()
        .map(|(name, aliases)| MachineKeyInfo::with_aliases(name, aliases))
        .collect()
}

fn option(key: &str, required: bool, description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.to_string(),
        short: None,
        kind: MachineOptionKind::Text,
        default: None,
        required,
        description: description.to_string(),
    }
}

fn machine_profile() -> MachineProfile {
    let cpu = |id: &str, name: &str| CpuInfo {
        id: id.to_string(),
        name: name.to_string(),
        family: CpuFamily::Z80,
        address_space: id.to_string(),
    };
    MachineProfile {
        machine_id: MACHINE_ID.to_string(),
        display_name: "Arcade".to_string(),
        cpu_family: CpuFamily::Z80,
        default_region: None,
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
            option(
                "rom",
                true,
                "ROM image: the game's zip set (a full MAME set), a path or romm:<id>; the game is found from it",
            ),
            option(
                "dips",
                false,
                "DIP switches as name=value,... (lives, difficulty, coin_a, ...; a wrong name lists the game's switches)",
            ),
            option(
                "rtc_time",
                false,
                "The date and time at power-on of a board with a clock (Ganbare! Marine Kun), YYYY-MM-DD HH:MM:SS (2000 to 2099; default 2000-01-01 00:00:00); it counts machine time from there",
            ),
            option(
                "nvram",
                false,
                "File for the settings and scores a board keeps with the power off (default saves/arcade-<game>.nv; none: keep them in memory only)",
            ),
        ],
        key_names: key_names(),
        cpus: vec![cpu("main", "Z80, 68000 or V30"), cpu("sound", "Z80")],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

fn metadata(record: &InstanceRecord) -> MachineMetadata {
    let info = record.machine.info();
    MachineMetadata {
        machine_id: MACHINE_ID.to_string(),
        model: Some(record.game.title.clone()),
        frame_rate: info.frame_rate,
        pixel_aspect: info.pixel_aspect,
        audio_channels: info.audio_channels,
        audio_sample_rate: info.audio_rate,
        ..MachineMetadata::default()
    }
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    if req.machine_id != MACHINE_ID {
        return Err(format!("unsupported machine id \"{}\"", req.machine_id));
    }
    let mut path = None;
    let mut dips = String::new();
    let mut nvram = None;
    let mut clock = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("rom", DebugValue::Text(v)) => path = Some(v.clone()),
            ("dips", DebugValue::Text(v)) => dips.clone_from(v),
            ("nvram", DebugValue::Text(v)) => nvram = Some(v.clone()),
            ("rtc_time", DebugValue::Text(v)) => {
                let time = parse_time(v).ok_or_else(|| {
                    format!(
                        "option \"rtc_time\": {v:?} is not YYYY-MM-DD HH:MM:SS from 2000 to 2099"
                    )
                })?;
                clock = Some(time);
            }
            ("execution_mode", _) => {}
            (key, _) => return Err(format!("unsupported machine-create option \"{key}\"")),
        }
    }
    let path = path.ok_or_else(|| "missing required option: rom".to_string())?;
    let fail = |e: &dyn std::fmt::Display| format!("option \"rom\": {path}: {e}");
    if std::fs::metadata(&path).map_err(|e| fail(&e))?.len() > MAX_ZIP {
        return Err(fail(&"too large for a game set"));
    }
    let bytes = std::fs::read(&path).map_err(|e| fail(&e))?;
    let set = arcade_set::load(&bytes).map_err(|e| fail(&e))?;
    let mut record = InstanceRecord::new(set.game, set.regions, &dips)?;
    record.keep_nvram(nvram)?;
    record.clock = clock;
    record.set_clock();
    let metadata = metadata(&record);
    Ok(MachineCreateResponse {
        instance: lock()?.insert(record),
        metadata,
    })
}

/// Writes `bytes` into the main CPU's RAM from `address` and counts those that had RAM to go to.
#[cfg(feature = "debug")]
fn poke(record: &mut InstanceRecord, address: u64, bytes: &[u8]) -> usize {
    bytes
        .iter()
        .enumerate()
        .filter(|&(i, &byte)| record.machine.poke(address.wrapping_add(i as u64), byte))
        .count()
}

#[cfg(feature = "debug")]
const NO_SOUND_CPU: &str = "this game's board has no sound CPU";

#[cfg(feature = "debug")]
fn read_space(record: &InstanceRecord, space: &str, address: u64) -> Result<u8, String> {
    match space {
        "main" => Ok(record.machine.peek(address)),
        "sound" if record.machine.has_sound_cpu() => Ok(record.machine.audio_peek(address)),
        "sound" => Err(NO_SOUND_CPU.to_string()),
        _ => Err(format!("unknown memory space \"{space}\" (main, sound)")),
    }
}

/// `lines` instructions from `start`, each decoded by `one`; the next starts where the last one ends.
#[cfg(feature = "debug")]
fn disassembly(
    start: u64,
    lines: u32,
    one: impl Fn(u64) -> adapter_api::DisassemblyLine,
) -> DebugResponse {
    let mut address = start;
    DebugResponse::Disassembly(
        (0..lines)
            .map(|_| {
                let line = one(address);
                address = line.address + line.bytes.len() as u64;
                line
            })
            .collect(),
    )
}

#[cfg(feature = "debug")]
fn handle_debug_command(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        DebugCommand::Layers => Ok(DebugResponse::Names(
            record
                .machine
                .layers()
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        DebugCommand::HideLayers { hidden } => {
            record
                .machine
                .hide_layers(adapter_api::layer_bits(record.machine.layers(), &hidden)?);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            record
                .machine
                .log_chips()
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        DebugCommand::SetWriteLog { chips } => {
            record.machine.set_write_log(&chips)?;
            record.logged = chips;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(record.machine.take_write_log())),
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
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(record.machine.main_registers())),
        DebugCommand::SetRegister { name, value } => {
            record.machine.set_register(&name, value)?;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::WriteMemory {
            address,
            bytes,
            space,
        } => match space.as_deref() {
            None | Some("main") => {
                let written = poke(record, address, &bytes);
                if written < bytes.len() {
                    Err(format!(
                        "only {written} of {} bytes are in RAM",
                        bytes.len()
                    ))
                } else {
                    Ok(DebugResponse::Ack)
                }
            }
            Some(other) => Err(format!("memory space \"{other}\" cannot be written")),
        },
        DebugCommand::GetDisassembly { start, lines } => Ok(disassembly(
            start.unwrap_or_else(|| record.machine.pc()),
            lines,
            |a| record.machine.main_instruction(a),
        )),
        DebugCommand::OnCpu { cpu, command } => match (cpu.as_str(), *command) {
            ("main", command) => handle_debug_command(record, command),
            ("sound", _) if !record.machine.has_sound_cpu() => Err(NO_SOUND_CPU.to_string()),
            ("sound", DebugCommand::GetRegisters) => {
                Ok(DebugResponse::Registers(record.machine.sound_registers()))
            }
            // without a start there is no program counter to take: the sound CPU's is in its registers
            (
                "sound",
                DebugCommand::GetDisassembly {
                    start: Some(start),
                    lines,
                },
            ) => Ok(disassembly(start, lines, |a| {
                boards::z80_instruction(|a| record.machine.audio_peek(a), a)
            })),
            ("sound", _) => Err(
                "the sound CPU answers only for its registers and for disassembly from an address"
                    .to_string(),
            ),
            (other, _) => Err(format!(
                "unknown cpu \"{other}\" (this machine has \"main\" and \"sound\")"
            )),
        },
        DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(record.machine.chips())),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            [("main", record.machine.info().main_bits), ("sound", 16)]
                .iter()
                .filter(|space| space.0 != "sound" || record.machine.has_sound_cpu())
                .map(|&(name, bits)| AddressSpaceInfo {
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
        } => (0..u64::from(len))
            .map(|i| {
                read_space(
                    record,
                    space.as_deref().unwrap_or("main"),
                    address.wrapping_add(i),
                )
            })
            .collect::<Result<Vec<u8>, String>>()
            .map(DebugResponse::Memory),
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata(record))),
        _ => Err("unsupported: this debug command is not implemented for arcade yet".to_string()),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(record.machine.info().clock_hz)),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(60)),
        MachineCommand::RequestInterrupt => Ok(MachineResponse::Ack),
        MachineCommand::Reset => {
            let mut fresh = boards::build(record.game, &record.regions)?;
            fresh.set_dips(record.dips);
            #[cfg(feature = "debug")]
            fresh.set_write_log(&record.logged)?;
            if let Some(kept) = record.machine.nvram() {
                fresh.set_nvram(&kept);
            }
            record.machine = fresh;
            record.set_clock();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let (cycles, _) = record.machine.step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: record.machine.pc(),
                halted: false,
            }))
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.save())),
        MachineCommand::LoadState { bytes } => {
            record.load(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(false)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(record.machine.pc())),
        #[cfg(feature = "debug")]
        MachineCommand::SetPc { address } => {
            record.machine.set_register("PC", address)?;
            Ok(MachineResponse::Ack)
        }
        #[cfg(feature = "debug")]
        MachineCommand::LoadBytes { address, bytes } => Ok(MachineResponse::BytesWritten(poke(
            record, address, &bytes,
        )
            as u32)),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.peek(address.wrapping_add(i)))
                .collect(),
        )),
        MachineCommand::KeyEvent { key, pressed } => {
            // an unbound host key arrives under its own name ("5", "z", "up")
            let known = key_names().into_iter().find(|info| info.matches(&key));
            // a control this cabinet lacks (a third button) is taken and does nothing
            if let Some(info) = known {
                record.machine.set_key(&info.name, pressed);
                Ok(MachineResponse::Ack)
            } else if record.machine.set_key(&key, pressed) {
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
            channels: record.machine.info().audio_channels,
            sample_rate: record.machine.info().audio_rate,
            samples: record.machine.drain_audio(),
        }),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => Ok(MachineResponse::Debug(handle_debug_command(
            record, command,
        )?)),
        _ => Err("unsupported: this command is not implemented for arcade yet".to_string()),
    }
}

fn list_profiles(_request: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: vec![machine_profile()],
        })
    })
}

fn create_instance(request: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || create_machine(request))
}

fn destroy_instance(instance: MachineInstanceHandle) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        match lock()?.instances.remove(&instance) {
            Some(_) => Ok(()),
            None => Err(format!("unknown machine instance handle {instance}")),
        }
    })
}

fn instance_call(
    instance: MachineInstanceHandle,
    request: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || {
        let mut state = lock()?;
        let record = state
            .instances
            .get_mut(&instance)
            .ok_or_else(|| format!("unknown machine instance handle {instance}"))?;
        let response = handle_machine_command(record, request.command)?;
        Ok(MachineInstanceCallResponse { response })
    })
}

fn step_frame(instance: MachineInstanceHandle) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || match lock() {
        Ok(mut state) => state
            .instances
            .get_mut(&instance)
            .map_or((0, false), |r| r.machine.step()),
        Err(_) => (0, false),
    })
}

fn step(instance: MachineInstanceHandle) -> u32 {
    step_frame(instance).0
}

fn halted(_instance: MachineInstanceHandle) -> bool {
    adapter_api::guard::has_crashed()
}

fn pc(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc", 0, || {
        lock().ok().map_or(0, |state| {
            state.instances.get(&instance).map_or(0, |r| r.machine.pc())
        })
    })
}

/// A copy for run-ahead.
fn clone_instance(
    instance: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut state = lock().ok()?;
    let r = state.instances.get(&instance)?;
    let copy = InstanceRecord {
        machine: r.machine.clone_board(),
        game: r.game,
        regions: r.regions.clone(),
        dips: r.dips,
        breakpoints: r.breakpoints.clone(),
        #[cfg(feature = "debug")]
        logged: r.logged.clone(),
        clock: r.clock,
        // the copy must not write the file
        nvram: None,
    };
    Some(Ok(state.insert(copy)))
}

static ADAPTER: FnAdapter = FnAdapter {
    id: ADAPTER_ID,
    version: ADAPTER_VERSION,
    list_profiles,
    create_instance,
    destroy_instance,
    instance_call,
    step,
    halted,
    pc,
    step_frame: Some(step_frame),
    clone_instance: Some(clone_instance),
};

/// The adapter of the arcade machine, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regions() -> Regions {
        [
            ("maincpu", 0x20000),
            ("audiocpu", 0x4000),
            ("gfx1", 0x2000),
            ("gfx2", 0xC000),
            ("gfx3", 0x10000),
            ("palproms", 0x300),
            ("charprom", 0x100),
            ("tileprom", 0x100),
            ("sprprom", 0x100),
            ("irqprom", 0x100),
        ]
        .into_iter()
        .map(|(n, len)| (n.to_string(), vec![0u8; len]))
        .collect()
    }

    fn game(name: &str) -> &'static Game {
        arcade_set::games().iter().find(|g| g.name == name).unwrap()
    }

    fn record(name: &str) -> InstanceRecord {
        InstanceRecord::new(game(name), regions(), "").unwrap()
    }

    fn cps1_regions() -> Regions {
        [
            ("maincpu", 0x100000),
            ("audiocpu", 0x18000),
            ("gfx", 0x300000),
            ("oki", 0x40000),
            ("dsp", 0x2000),
            ("qsound", 2),
        ]
        .into_iter()
        .map(|(n, len)| (n.to_string(), vec![0u8; len]))
        .collect()
    }

    /// Blank ROMs and the key of a board without encryption.
    fn cps2(name: &str) -> InstanceRecord {
        let regions = [
            ("maincpu", 0x400000, 0),
            ("audiocpu", 0x50000, 0),
            ("gfx", 0x200000, 0),
            ("qsound", 0x10000, 0),
            ("key", 0x14, 0xFF),
            ("dsp", 0x6000, 0),
        ];
        let regions = regions.map(|(n, len, fill)| (n.to_string(), vec![fill; len]));
        InstanceRecord::new(game(name), regions.into_iter().collect(), "").unwrap()
    }

    /// Blank ROMs and a program: NOP, then an endless loop.
    fn m72(name: &str) -> InstanceRecord {
        InstanceRecord::new(game(name), m72_regions(), "").unwrap()
    }

    fn m72_regions() -> Regions {
        let mut regions: Regions = [
            ("maincpu", 0x10_0000),
            ("soundcpu", 0x1_0000),
            ("mcu", 0x1000),
            ("samples", 0x2_0000),
            ("sprites", 0x8_0000),
            ("sprites2", 0x8_0000),
            ("tiles0", 0x8_0000),
            ("tiles1", 0x8_0000),
        ]
        .map(|(n, len)| (n.to_string(), vec![0; len]))
        .into();
        for end in [0x4_0000, 0x8_0000] {
            let program = &mut regions.get_mut("maincpu").unwrap()[end - 16..];
            program[..3].copy_from_slice(&[0x90, 0xEB, 0xFD]);
        }
        regions
    }

    /// Blank ROMs for each game of the Cave board; the 68000 starts at 0 with its stack there.
    fn cave_regions() -> Regions {
        let mut regions: Regions = [
            ("maincpu", 0x10_0000),
            ("audiocpu", 0x8_0000),
            ("sprites0", 0x1_0000),
            ("layer0", 0x10_0000 + 0x1_0000),
            ("layer1", 0x1_0000),
            ("layer2", 0x1_0000),
            ("ymz", 0x1_0000),
            ("oki1", 0x4_0000),
            ("oki2", 0x4_0000),
            ("eeprom", 0x80),
        ]
        .map(|(n, len)| (n.to_string(), vec![0; len]))
        .into();
        // the program from $100 on: ORI.B #0,D0 all the way, then a loop
        let program = regions.get_mut("maincpu").unwrap();
        program[4..8].copy_from_slice(&[0, 0, 1, 0]);
        program[0x1000..0x1002].copy_from_slice(&[0x60, 0xFE]);
        regions
    }

    fn cave(name: &str) -> InstanceRecord {
        InstanceRecord::new(game(name), cave_regions(), "").unwrap()
    }

    fn dips_1942(text: &str) -> Result<Banks, String> {
        let info = record("1942").machine.info();
        parse_dips(info.dips, info.default_dips, text)
    }

    #[test]
    fn the_profile_names_two_cpus() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "arcade");
        assert_eq!(
            p.cpus.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["main", "sound"]
        );
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn register_writes_are_logged_and_go_on_after_a_reset() {
        let mut regions = regions();
        // LD A,$42; LD ($C804),A; JR to the write
        regions.get_mut("maincpu").unwrap()[..7]
            .copy_from_slice(&[0x3E, 0x42, 0x32, 0x04, 0xC8, 0x18, 0xFB]);
        let mut r = InstanceRecord::new(game("1942"), regions, "").unwrap();
        let logged = |r: &mut InstanceRecord| {
            for _ in 0..20 {
                handle_machine_command(r, MachineCommand::Step).unwrap();
            }
            match handle_debug_command(r, DebugCommand::TakeWriteLog).unwrap() {
                DebugResponse::WriteLog(entries) => entries,
                other => panic!("{other:?}"),
            }
        };
        assert!(logged(&mut r).is_empty());
        let chips = vec!["video".to_string()];
        handle_debug_command(&mut r, DebugCommand::SetWriteLog { chips }).unwrap();
        for _ in 0..2 {
            let entries = logged(&mut r);
            assert!(entries.len() > 5, "{entries:?}");
            assert!(
                entries
                    .iter()
                    .all(|e| (e.address, e.value) == (0xC804, 0x42))
            );
            assert!(entries.is_sorted_by_key(|e| (e.line, e.cycle)));
            handle_machine_command(&mut r, MachineCommand::Reset).unwrap();
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn every_chip_that_is_logged_has_a_dump_on_every_board() {
        let boards = [
            record("1942"),
            InstanceRecord::new(game("willow"), cps1_regions(), "").unwrap(),
            cps2("sfa3"),
            m72("rtype"),
            cave("ddonpach"),
            cave("agallet"),
            cave("hotdogst"),
        ];
        for mut r in boards {
            let name = r.game.name.clone();
            let DebugResponse::Names(logged) =
                handle_debug_command(&mut r, DebugCommand::WriteLogChips).unwrap()
            else {
                panic!()
            };
            let chips = r.machine.chips();
            // ports and the object bank are memory or wires, not chips
            // and only some of CPS1's cartridges have an EEPROM
            let wires = ["io", "sound-io", "objects", "eeprom"];
            for chip in logged.iter().filter(|c| !wires.contains(&c.as_str())) {
                assert!(chips.iter().any(|c| &c.chip_id == chip), "{name}: {chip}");
            }
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn each_cpu_is_disassembled_as_what_it_is() {
        let first = |name, regions, cpu: &str| {
            let mut r = InstanceRecord::new(game(name), regions, "").unwrap();
            let command = DebugCommand::OnCpu {
                cpu: cpu.to_string(),
                command: Box::new(DebugCommand::GetDisassembly {
                    start: Some(0),
                    lines: 2,
                }),
            };
            match handle_debug_command(&mut r, command).unwrap() {
                DebugResponse::Disassembly(l) => (l[0].text.clone(), l[1].address),
                other => panic!("{other:?}"),
            }
        };
        // zeros are NOP to a Z80 and the four bytes of ORI.B #0,D0 to a 68000
        assert_eq!(first("1942", regions(), "main"), ("NOP".to_string(), 1));
        assert_eq!(
            first("willow", cps1_regions(), "sound"),
            ("NOP".to_string(), 1)
        );
        let (text, next) = first("willow", cps1_regions(), "main");
        assert!(text.to_ascii_lowercase().starts_with("ori.b"), "{text}");
        assert_eq!(next, 4);
        // and ADD [BW+IX],AL to a V30, whose words are NEC's
        let (text, next) = first("rtype", m72_regions(), "main");
        assert!(text.to_ascii_lowercase().starts_with("add"), "{text}");
        assert!(text.to_ascii_lowercase().contains("bw+ix"), "{text}");
        assert_eq!(next, 2);
    }

    #[test]
    fn dips_text_sets_the_switches() {
        assert_eq!(dips_1942("").unwrap(), [0xF7, 0xFF, 0, 0]);
        assert_eq!(
            dips_1942("lives=5,difficulty=easy").unwrap(),
            [0x37, 0xDF, 0, 0]
        );
        assert_eq!(
            dips_1942("coin_a=free, cabinet=cocktail,flip=on").unwrap(),
            [0xF8, 0xEF, 0, 0]
        );
    }

    #[test]
    fn the_clock_text_is_checked() {
        let read = |text| parse_time(text);
        assert_eq!(read("2000-01-01 00:00:00"), Some([0, 0, 0, 7, 1, 1, 0]));
        // a Monday
        let day = Some([0x59, 0x34, 0x12, 2, 0x28, 0x12, 0x26]);
        assert_eq!(read("2026-12-28 12:34:59"), day);
        assert!(read("2024-02-29 00:00:00").is_some());
        for bad in [
            "",
            "2023-02-29 00:00:00",
            "2000-13-01 00:00:00",
            "2000-01-01 24:00:00",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_dip_lists_the_valid_ones() {
        let name = dips_1942("lifes=5").unwrap_err();
        assert!(
            name.contains("lives") && name.contains("difficulty"),
            "{name}"
        );
        let value = dips_1942("lives=4").unwrap_err();
        assert!(value.contains("1, 2, 3, 5"), "{value}");
    }

    #[test]
    fn every_switch_value_stays_in_its_mask_and_the_factory_settings_are_among_them() {
        let (cps1, m72, cave) = (cps1_regions(), m72_regions(), cave_regions());
        for game in arcade_set::games() {
            let regions = match game.board.as_str() {
                "capcom-cps1" => &cps1,
                "irem-m72" => &m72,
                "cave-68000" => &cave,
                _ => continue,
            };
            let name = &game.name;
            let record = InstanceRecord::new(game, regions.clone(), "");
            let info = record
                .unwrap_or_else(|e| panic!("{name}: {e}"))
                .machine
                .info();
            for &(dip, bank, mask, values) in info.dips {
                let name = format!("{name} {dip}");
                assert!(values.iter().all(|v| v.1 & !mask == 0), "{name}");
                let twice = |v: &&(&str, u8)| values.iter().filter(|w| w.0 == v.0).count() > 1;
                assert!(values.iter().find(twice).is_none(), "{name}");
                let factory = info.default_dips[bank] & mask;
                assert!(values.iter().any(|v| v.1 == factory), "{name}");
            }
        }
    }

    #[test]
    fn a_loaded_state_keeps_the_cabinet_of_its_game() {
        for (name, regions) in [
            ("1941", cps1_regions()),
            ("sf2ce", cps1_regions()),
            ("imgfight", m72_regions()),
            ("theroes", cave_regions()),
        ] {
            let fresh = || InstanceRecord::new(game(name), regions.clone(), "").unwrap();
            let mut record = fresh();
            let before = record.machine.info();
            let state = record.save();
            record.load(&state).unwrap();
            let after = record.machine.info();
            assert_eq!(after.pixel_aspect, before.pixel_aspect, "{name}");
            assert_eq!(after.frame_rate, before.frame_rate, "{name}");
            assert!(std::ptr::eq(after.dips, before.dips), "{name}");
        }
    }

    #[test]
    fn a_cps1_state_round_trip_continues_identically_and_stays_with_its_game() {
        let willow = |name| InstanceRecord::new(game(name), cps1_regions(), "").unwrap();
        let mut a = willow("willow");
        for _ in 0..50_000 {
            a.machine.step();
        }
        let state = a.save();
        let mut b = willow("willow");
        b.load(&state).unwrap();
        for _ in 0..50_000 {
            a.machine.step();
            b.machine.step();
        }
        assert_eq!(a.save(), b.save());
        assert!(willow("willowj").load(&state).is_err());
        assert!(willow("willow").load(&state[..state.len() - 1]).is_err());
    }

    #[test]
    fn a_cps2_state_round_trip_continues_identically_and_stays_with_its_game() {
        let mut a = cps2("sfa3");
        for _ in 0..50_000 {
            a.machine.step();
        }
        let state = a.save();
        let mut b = cps2("sfa3");
        b.load(&state).unwrap();
        for _ in 0..50_000 {
            a.machine.step();
            b.machine.step();
        }
        assert_eq!(a.save(), b.save());
        assert!(cps2("sfa2").load(&state).is_err());
        assert!(cps2("sfa3").load(&state[..state.len() - 1]).is_err());
    }

    #[test]
    fn an_m72_state_round_trip_continues_identically_and_stays_with_its_game() {
        // the 8751, the V35 and the board with neither
        for name in ["nspirit", "ltswords", "rtype2"] {
            let mut a = m72(name);
            for _ in 0..50_000 {
                a.machine.step();
            }
            let state = a.save();
            let mut b = m72(name);
            b.load(&state).unwrap();
            for _ in 0..50_000 {
                a.machine.step();
                b.machine.step();
            }
            assert_eq!(a.save(), b.save(), "{name}");
            assert!(m72("hharry").load(&state).is_err(), "{name}");
            assert!(m72(name).load(&state[..state.len() - 1]).is_err());
        }
    }

    #[test]
    fn a_cave_state_round_trip_continues_identically_and_stays_with_its_game() {
        // each sound side, and the board that is reset a second time
        for name in ["ddonpach", "theroes", "hotdogst", "agallet"] {
            let mut a = cave(name);
            for _ in 0..30_000 {
                a.machine.step();
            }
            let state = a.save();
            let mut b = cave(name);
            b.load(&state).unwrap_or_else(|e| panic!("{name}: {e}"));
            // a step may be many rounds of a loop, so the two are compared where a frame ends
            for board in [&mut a, &mut b] {
                for _ in 0..3 {
                    while !board.machine.step().1 {}
                }
            }
            assert_eq!(a.save(), b.save(), "{name}");
            assert!(cave("ddonpachj").load(&state).is_err(), "{name}");
            assert!(cave(name).load(&state[..state.len() - 1]).is_err());
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_board_without_a_sound_cpu_says_so() {
        let spaces =
            |r: &mut InstanceRecord| match handle_debug_command(r, DebugCommand::GetAddressSpaces)
                .unwrap()
            {
                DebugResponse::AddressSpaces(spaces) => spaces.len(),
                other => panic!("{other:?}"),
            };
        assert_eq!(spaces(&mut cave("agallet")), 2);
        let mut without = cave("ddonpach");
        assert_eq!(spaces(&mut without), 1);
        let command = DebugCommand::OnCpu {
            cpu: "sound".to_string(),
            command: Box::new(DebugCommand::GetRegisters),
        };
        assert!(handle_debug_command(&mut without, command).is_err());
        assert!(read_space(&without, "sound", 0).is_err());
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_cave_board_logs_its_chips_and_goes_on_after_a_reset() {
        let mut regions = cave_regions();
        // move.w #$1234,$900000; move.b #5,$300001; bra to the first
        regions.get_mut("maincpu").unwrap()[0x100..0x112].copy_from_slice(&[
            0x33, 0xFC, 0x12, 0x34, 0x00, 0x90, 0x00, 0x00, 0x13, 0xFC, 0x00, 0x05, 0x00, 0x30,
            0x00, 0x01, 0x60, 0xEE,
        ]);
        let mut r = InstanceRecord::new(game("ddonpach"), regions, "").unwrap();
        let chips = vec!["layer0".to_string(), "ymz280b".to_string()];
        handle_debug_command(&mut r, DebugCommand::SetWriteLog { chips }).unwrap();
        for _ in 0..2 {
            for _ in 0..9 {
                r.machine.step();
            }
            let entries = r.machine.take_write_log();
            assert!(entries.len() >= 4, "{entries:?}");
            for pair in entries.as_chunks::<2>().0 {
                assert_eq!((pair[0].address, pair[0].value), (0x90_0000, 0x1234));
                assert_eq!((pair[1].address, pair[1].value), (0x30_0001, 5));
            }
            handle_machine_command(&mut r, MachineCommand::Reset).unwrap();
        }
    }

    #[test]
    fn the_settings_memory_is_kept_in_its_file() {
        let folder = std::env::temp_dir().join(format!("arcade-nvram-{}", std::process::id()));
        let path = folder.join("game.nv");
        let option = || Some(path.to_str().unwrap().to_string());
        let mut game = cps2("19xx");
        game.keep_nvram(option()).unwrap();
        drop(game);
        assert!(!path.exists(), "nothing changed, nothing to write");

        let mut game = cps2("19xx");
        game.keep_nvram(option()).unwrap();
        let mut settings = game.machine.nvram().unwrap();
        settings[3] ^= 0x5A;
        assert!(game.machine.set_nvram(&settings));
        handle_machine_command(&mut game, MachineCommand::Reset).unwrap();
        drop(game);
        assert_eq!(std::fs::read(&path).unwrap(), settings);

        let mut again = cps2("19xx");
        again.keep_nvram(option()).unwrap();
        assert_eq!(again.machine.nvram().unwrap(), settings);
        std::fs::write(&path, [1, 2, 3]).unwrap();
        assert!(cps2("19xx").keep_nvram(option()).is_err());
        drop(again);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_state_round_trip_continues_identically() {
        let mut a = record("1942");
        for _ in 0..5000 {
            a.machine.step();
        }
        let state = a.save();
        let mut b = record("1942");
        b.load(&state).unwrap();
        for _ in 0..5000 {
            a.machine.step();
            b.machine.step();
        }
        assert_eq!(a.save(), b.save());
    }

    #[test]
    fn a_state_of_another_game_or_a_damaged_one_is_refused() {
        let state = record("1942").save();
        let err = record("1942a").load(&state).unwrap_err();
        assert!(err.contains("1942a") && err.contains("1942 "), "{err}");
        assert!(record("1942").load(&state[..state.len() - 1]).is_err());
        assert!(record("1942").load(b"junk").is_err());
    }

    #[test]
    fn a_board_without_code_is_refused() {
        let other = Game {
            board: "pac-man".into(),
            ..game("1942").clone()
        };
        let err = InstanceRecord::new(Box::leak(Box::new(other)), regions(), "")
            .err()
            .unwrap();
        assert!(err.contains("pac-man"), "{err}");
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_debugger_writes_registers_and_memory_on_every_board() {
        let value = |r: &mut InstanceRecord, name: &str| {
            let registers = r.machine.main_registers().registers;
            registers.iter().find(|f| f.name == name).unwrap().value
        };
        let set = |r: &mut InstanceRecord, name: &str, value| {
            handle_debug_command(
                r,
                DebugCommand::SetRegister {
                    name: name.to_string(),
                    value,
                },
            )
        };
        let poke = |r: &mut InstanceRecord, address, bytes: &[u8]| {
            handle_machine_command(
                r,
                MachineCommand::LoadBytes {
                    address,
                    bytes: bytes.to_vec(),
                },
            )
        };
        let willow = InstanceRecord::new(game("willow"), cps1_regions(), "").unwrap();
        for (mut r, ram, register, byte) in [
            (record("1942"), 0xE000, "HL", 0x34),
            (willow, 0xFF_0001, "d3", 0x34),
            (cps2("avsp"), 0xFF_0001, "d3", 0x34),
            (m72("rtype"), 0x4_0001, "bw", 0x34),
            (cave("ddonpach"), 0x10_0001, "d3", 0x34),
        ] {
            handle_machine_command(&mut r, MachineCommand::SetPc { address: 0x100 }).unwrap();
            assert_eq!(r.machine.pc(), 0x100);
            set(&mut r, register, 0x34).unwrap();
            assert_eq!(value(&mut r, &register.to_ascii_uppercase()), 0x34);
            assert!(set(&mut r, "nonsense", 1).is_err());
            assert!(matches!(
                poke(&mut r, ram, &[byte, byte]),
                Ok(MachineResponse::BytesWritten(2))
            ));
            assert_eq!(r.machine.peek(ram + 1), byte);
            // the program ROM stays as it is
            assert!(matches!(
                poke(&mut r, 0, &[byte]),
                Ok(MachineResponse::BytesWritten(0))
            ));
            assert_eq!(r.machine.peek(0), 0);
        }
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_68000_continues_from_the_program_counter_a_debugger_sets() {
        let mut regions = cps1_regions();
        // moveq #5,d1 at $100
        let rom = &mut regions.get_mut("maincpu").unwrap();
        rom[0x100..0x102].copy_from_slice(&[0x72, 0x05]);
        let mut r = InstanceRecord::new(game("willow"), regions, "").unwrap();
        assert!(handle_machine_command(&mut r, MachineCommand::SetPc { address: 0x101 }).is_err());
        handle_machine_command(&mut r, MachineCommand::SetPc { address: 0x100 }).unwrap();
        r.machine.step();
        let registers = r.machine.main_registers().registers;
        assert_eq!(registers.iter().find(|f| f.name == "D1").unwrap().value, 5);
    }
}
