//! The `arcade` machine adapter: one machine for every arcade board. The game is found from the zip's checksums
//! (`arcade-set`) and names its board.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, RegisterField, RegisterSnapshot,
};
use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, FnAdapter, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use arcade_set::Game;
use capcom_1942::{Capcom1942, FRAME_CLOCKS, MASTER_HZ};

const MACHINE_ID: &str = "arcade";
const ADAPTER_ID: &str = "retroclawd.arcade.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();
/// The most a game's zip may be.
const MAX_ZIP: u64 = 64 << 20;

type Regions = BTreeMap<String, Vec<u8>>;

/// The DIP switches by name: bank (0 is A), mask, and the values with the bits they set (fact A13).
type Dip = (&'static str, usize, u8, &'static [(&'static str, u8)]);

const COINS: &[(&str, u8)] = &[
    ("4c1c", 1),
    ("3c1c", 2),
    ("2c1c", 4),
    ("1c1c", 7),
    ("2c3c", 3),
    ("1c2c", 6),
    ("1c4c", 5),
    ("free", 0),
];
const DIPS: &[Dip] = &[
    ("coin_a", 0, 0x07, COINS),
    ("cabinet", 0, 0x08, &[("upright", 0), ("cocktail", 0x08)]),
    (
        "bonus",
        0,
        0x30,
        &[
            ("20-80", 0x30),
            ("20-100", 0x20),
            ("30-80", 0x10),
            ("30-100", 0),
        ],
    ),
    (
        "lives",
        0,
        0xC0,
        &[("1", 0x80), ("2", 0x40), ("3", 0xC0), ("5", 0)],
    ),
    ("coin_b", 1, 0x07, COINS),
    ("service", 1, 0x08, &[("off", 0x08), ("on", 0)]),
    ("flip", 1, 0x10, &[("off", 0x10), ("on", 0)]),
    (
        "difficulty",
        1,
        0x60,
        &[
            ("easy", 0x40),
            ("normal", 0x60),
            ("hard", 0x20),
            ("hardest", 0),
        ],
    ),
    ("screen_stop", 1, 0x80, &[("off", 0x80), ("on", 0)]),
];

/// The two switch banks for a `name=value,name=value` text.
fn parse_dips(text: &str) -> Result<[u8; 2], String> {
    let mut banks = [0xF7, 0xFF];
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let Some(&(name, bank, mask, values)) = DIPS.iter().find(|d| d.0 == name.trim()) else {
            let names: Vec<&str> = DIPS.iter().map(|d| d.0).collect();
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

struct InstanceRecord {
    machine: Capcom1942,
    game: &'static Game,
    /// The ROMs, to build the board again on a reset.
    regions: std::sync::Arc<Regions>,
    dips: [u8; 2],
    breakpoints: Vec<u64>,
}

/// What a state starts with: it goes back only into the game it was saved from.
const STATE_MAGIC: &[u8] = b"ARCS\x01";

impl InstanceRecord {
    fn new(game: &'static Game, regions: Regions, dips: [u8; 2]) -> Result<Self, String> {
        if game.board != "capcom-1942" {
            return Err(format!(
                "{} needs the board \"{}\", which this program does not have",
                game.name, game.board
            ));
        }
        let mut machine = Capcom1942::new(&regions)?;
        machine.set_dips(dips[0], dips[1]);
        Ok(InstanceRecord {
            machine,
            game,
            regions: std::sync::Arc::new(regions),
            dips,
            breakpoints: Vec::new(),
        })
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
                "the state is of {name} and the game is {} , or their ROMs differ",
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
const KEYS: [(&str, &[&str]); 17] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["z", "keyz"]),
    ("Joy1B", &["x", "keyx"]),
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
    ("Start2", &["2", "digit2"]),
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
    let cpu = |id: &str| CpuInfo {
        id: id.to_string(),
        name: "Z80".to_string(),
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
                "DIP switches as name=value,... (lives, difficulty, bonus, coin_a, coin_b, cabinet, service, flip, screen_stop)",
            ),
        ],
        key_names: key_names(),
        cpus: vec![cpu("main"), cpu("sound")],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

fn metadata(game: &Game) -> MachineMetadata {
    MachineMetadata {
        machine_id: MACHINE_ID.to_string(),
        model: Some(game.title.clone()),
        frame_rate: (MASTER_HZ as u32, FRAME_CLOCKS as u32),
        // a 4:3 monitor on its side, showing 224 x 256
        pixel_aspect: (6, 7),
        audio_channels: 1,
        audio_sample_rate: capcom_1942::RATE,
        ..MachineMetadata::default()
    }
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    if req.machine_id != MACHINE_ID {
        return Err(format!("unsupported machine id \"{}\"", req.machine_id));
    }
    let mut path = None;
    let mut dips = parse_dips("")?;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("rom", DebugValue::Text(v)) => path = Some(v.clone()),
            ("dips", DebugValue::Text(v)) => dips = parse_dips(v)?,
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
    let record = InstanceRecord::new(set.game, set.regions, dips)?;
    let metadata = metadata(record.game);
    Ok(MachineCreateResponse {
        instance: lock()?.insert(record),
        metadata,
    })
}

#[cfg(feature = "debug")]
fn register_snapshot(cpu: &capcom_1942::Z80) -> RegisterSnapshot {
    let registers = cpu
        .registers()
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "main".to_string(),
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

#[cfg(feature = "debug")]
fn read_space(record: &InstanceRecord, space: &str, address: u64) -> Result<u8, String> {
    match space {
        "main" => Ok(record.machine.peek(address as u16)),
        "sound" => Ok(record.machine.audio_peek(address as u16)),
        _ => Err(format!("unknown memory space \"{space}\" (main, sound)")),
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
            &record.machine.cpu,
        ))),
        DebugCommand::OnCpu { cpu, command } => match (cpu.as_str(), *command) {
            ("main", command) => handle_debug_command(record, command),
            ("sound", DebugCommand::GetRegisters) => Ok(DebugResponse::Registers(
                register_snapshot(&record.machine.audio_cpu),
            )),
            ("sound", _) => Err("the sound CPU answers only for its registers".to_string()),
            (other, _) => Err(format!(
                "unknown cpu \"{other}\" (this machine has \"main\" and \"sound\")"
            )),
        },
        DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(
            ["ay1", "ay2"]
                .iter()
                .zip(&record.machine.sound.ay)
                .map(|(id, ay)| {
                    ChipSnapshot::new(id, Vec::new()).with_blob(
                        "registers",
                        (0..16).map(|r| ay.read_register(r)).collect::<Vec<_>>(),
                    )
                })
                .collect(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            ["main", "sound"]
                .iter()
                .map(|name| AddressSpaceInfo {
                    name: name.to_string(),
                    addr_width_bits: 16,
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
        DebugCommand::GetMachineMetadata => {
            Ok(DebugResponse::MachineMetadata(metadata(record.game)))
        }
        _ => Err("unsupported: this debug command is not implemented for arcade yet".to_string()),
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
            let mut fresh = Capcom1942::new(&record.regions)?;
            fresh.set_dips(record.dips[0], record.dips[1]);
            record.machine = fresh;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let (cycles, _) = record.machine.step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: u64::from(record.machine.cpu.pc),
                halted: false,
            }))
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.save())),
        MachineCommand::LoadState { bytes } => {
            record.load(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(false)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc))),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.peek(address.wrapping_add(i) as u16))
                .collect(),
        )),
        MachineCommand::KeyEvent { key, pressed } => {
            // an unbound host key arrives under its own name ("5", "z", "up")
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
            channels: 1,
            sample_rate: capcom_1942::RATE,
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
            state
                .instances
                .get(&instance)
                .map_or(0, |r| u64::from(r.machine.cpu.pc))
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
        machine: r.machine.clone(),
        game: r.game,
        regions: r.regions.clone(),
        dips: r.dips,
        breakpoints: r.breakpoints.clone(),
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
        InstanceRecord::new(game(name), regions(), [0xF7, 0xFF]).unwrap()
    }

    #[test]
    fn the_profile_names_two_z80s() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "arcade");
        assert_eq!(
            p.cpus.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["main", "sound"]
        );
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
    }

    #[test]
    fn dips_text_sets_the_switches() {
        assert_eq!(parse_dips("").unwrap(), [0xF7, 0xFF]);
        assert_eq!(parse_dips("lives=5,difficulty=easy").unwrap(), [0x37, 0xDF]);
        assert_eq!(
            parse_dips("coin_a=free, cabinet=cocktail,flip=on").unwrap(),
            [0xF8, 0xEF]
        );
    }

    #[test]
    fn a_bad_dip_lists_the_valid_ones() {
        let name = parse_dips("lifes=5").unwrap_err();
        assert!(
            name.contains("lives") && name.contains("difficulty"),
            "{name}"
        );
        let value = parse_dips("lives=4").unwrap_err();
        assert!(value.contains("1, 2, 3, 5"), "{value}");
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
        let err = InstanceRecord::new(Box::leak(Box::new(other)), regions(), [0, 0])
            .err()
            .unwrap();
        assert!(err.contains("pac-man"), "{err}");
    }
}
