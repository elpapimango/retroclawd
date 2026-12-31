//! The `nes` machine adapter: profile, options and commands over the `nes` machine crate (Nintendo Entertainment System /
//! Famicom, NTSC). It is linked into the program and answers the host through `adapter_api::MachineAdapter`: an instance
//! registry behind a mutex, every entry point wrapped by `adapter_api::guard`, and the plain fast path for
//! `step`/`halted`/`pc`.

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
use nes::{Nes, SAMPLE_RATE, Tv};

const MACHINE_ID: &str = "nintendo-nes";
const ADAPTER_ID: &str = "retroclawd.nes.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: Nes,
    breakpoints: Vec<u64>,
    /// The battery RAM's file and the contents read from it (written back at exit when they changed).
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

fn machine_profile() -> MachineProfile {
    MachineProfile {
        machine_id: MACHINE_ID.to_string(),
        display_name: "Nintendo Entertainment System / Famicom".to_string(),
        cpu_family: CpuFamily::Other("2a03".to_string()),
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
                description: "ROM image (.nes): iNES or NES 2.0, mappers 0-4 (NROM, MMC1, UxROM, CNROM, MMC3), 5 (MMC5), 7, 9, 10, 11, 34, 66, 69, 71, 79 and 87".to_string(),
            },
            MachineOptionInfo {
                key: "tv".to_string(),
                flag: "tv".to_string(),
                short: None,
                kind: MachineOptionKind::Enum {
                    choices: ["auto", "ntsc", "pal"].map(str::to_string).to_vec(),
                },
                default: Some(DebugValue::Text("auto".to_string())),
                required: false,
                description: "The TV system: NTSC (60 Hz) or PAL (50 Hz); auto reads the NES 2.0 header and takes NTSC when it does not say".to_string(),
            },
            MachineOptionInfo {
                key: "sram".to_string(),
                flag: "sram".to_string(),
                short: None,
                kind: MachineOptionKind::Text,
                default: None,
                required: false,
                description: "The battery-backed RAM's file for a cartridge with a battery (default saves/nes-<hash>.sav; a missing file is empty RAM), read at start and written at exit when it changed; none: keep it in memory only".to_string(),
            },
        ],
        key_names: key_names(),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "Ricoh 2A03".to_string(),
            family: CpuFamily::Other("2a03".to_string()),
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The inputs and their default host keys: arrows, X (A), Z (B), Right Shift (Select), Enter (Start).
const KEYS: [(&str, &[&str]); 16] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["x", "keyx"]),
    ("Joy1B", &["z", "keyz"]),
    ("Joy1Select", &["shift_right", "shiftright"]),
    ("Joy1Start", &["enter", "return"]),
    ("Joy2Up", &[]),
    ("Joy2Down", &[]),
    ("Joy2Left", &[]),
    ("Joy2Right", &[]),
    ("Joy2A", &[]),
    ("Joy2B", &[]),
    ("Joy2Select", &[]),
    ("Joy2Start", &[]),
];

fn key_names() -> Vec<MachineKeyInfo> {
    KEYS.iter()
        .map(|(name, aliases)| MachineKeyInfo::with_aliases(name, aliases))
        .collect()
}

/// CPU cycles in a frame, to the nearest whole one: 29780.5 (NTSC: 262 lines of 341 dots at 3 dots a cycle) or 33247.5
/// (PAL: 312 lines at 3.2).
fn cycles_per_frame(tv: Tv) -> u32 {
    match tv {
        Tv::Ntsc => 29_781,
        Tv::Pal => 33_248,
    }
}

fn metadata(tv: Tv) -> MachineMetadata {
    MachineMetadata {
        machine_id: MACHINE_ID.to_string(),
        region: Some(match tv {
            Tv::Ntsc => "ntsc".to_string(),
            Tv::Pal => "pal".to_string(),
        }),
        frame_rate: (tv.cpu_hz() as u32, cycles_per_frame(tv)),
        // the pixel aspect: 8:7 on NTSC, about 11:8 on PAL
        pixel_aspect: match tv {
            Tv::Ntsc => (8, 7),
            Tv::Pal => (11, 8),
        },
        audio_channels: 2,
        audio_sample_rate: SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

fn save_path(option: Option<&str>, rom: &[u8]) -> Option<std::path::PathBuf> {
    match option {
        Some("none") => None,
        Some(p) => Some(p.into()),
        None => {
            // FNV-1a of the ROM names the file
            let mut h: u64 = 0xcbf29ce484222325;
            for b in rom {
                h = (h ^ u64::from(*b)).wrapping_mul(0x100000001b3);
            }
            Some(format!("saves/nes-{h:016x}.sav").into())
        }
    }
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    if req.machine_id != MACHINE_ID {
        return Err(format!(
            "unsupported machine id \"{}\" (adapter supports nes)",
            req.machine_id
        ));
    }
    let mut sram_option = None;
    let mut tv = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("sram", DebugValue::Text(v)) => sram_option = Some(v.clone()),
            ("tv", DebugValue::Text(v)) if v == "auto" => tv = None,
            ("tv", DebugValue::Text(v)) if v == "ntsc" => tv = Some(Tv::Ntsc),
            ("tv", DebugValue::Text(v)) if v == "pal" => tv = Some(Tv::Pal),
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for nes"
                ));
            }
        }
    }
    let rom = req
        .roms
        .iter()
        .find(|blob| blob.key.eq_ignore_ascii_case("rom"))
        .map(|blob| blob.bytes.clone())
        .ok_or_else(|| "missing required binary blob: rom".to_string())?;
    let mut machine = Nes::from_ines_tv(&rom, tv).map_err(|e| format!("option \"rom\": {e}"))?;
    let sram = if machine.battery_ram().is_some() {
        save_path(sram_option.as_deref(), &rom).map(|path| {
            if let Ok(bytes) = std::fs::read(&path) {
                machine.set_battery_ram(&bytes);
            }
            let loaded = machine
                .battery_ram()
                .map(<[u8]>::to_vec)
                .unwrap_or_default();
            (path, loaded)
        })
    } else {
        None
    };
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    let tv = machine.tv();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            breakpoints: Vec::new(),
            sram,
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata(tv),
    })
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &Nes) -> RegisterSnapshot {
    let c = &machine.cpu;
    let field = |name: &str, value: u64, bits: u16| RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value,
        width_bits: bits,
    };
    let flag = |name: &str, bit: u8| NamedValue {
        key: name.to_string(),
        value: DebugValue::Bool(c.p & bit != 0),
    };
    RegisterSnapshot {
        cpu_family: CpuFamily::Other("2a03".to_string()),
        registers: vec![
            field("A", u64::from(c.a), 8),
            field("X", u64::from(c.x), 8),
            field("Y", u64::from(c.y), 8),
            field("S", u64::from(c.sp), 8),
            field("PC", u64::from(c.pc), 16),
            field("P", u64::from(c.p), 8),
        ],
        flags: vec![
            flag("N", 0x80),
            flag("V", 0x40),
            flag("B", 0x10),
            flag("D", 0x08),
            flag("I", 0x04),
            flag("Z", 0x02),
            flag("C", 0x01),
        ],
    }
}

#[cfg(feature = "debug")]
fn disassemble(machine: &Nes, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut out = Vec::new();
    let mut pc = start as u16;
    for _ in 0..lines {
        let bytes: Vec<u8> = (0..3).map(|i| machine.peek(pc.wrapping_add(i))).collect();
        let (text, len) = mos6502::disassemble::disassemble(&bytes, pc);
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
                .map(|(id, fields)| ChipSnapshot::new(id, fields))
                .collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::Layers => Ok(DebugResponse::Names(
            nes::LAYERS.iter().map(ToString::to_string).collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::HideLayers { hidden } => {
            record
                .machine
                .hide_layers(adapter_api::layer_bits(&nes::LAYERS, &hidden)?);
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .write_log_mut()
                .enable(&nes::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            nes::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            [("main", 16), ("ppu", 14), ("oam", 8), ("palette", 5)]
                .into_iter()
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
                    record
                        .machine
                        .peek_space(space, address.wrapping_add(i))
                        .ok_or_else(|| {
                            format!("unknown memory space \"{space}\" (main, ppu, oam, palette)")
                        })
                })
                .collect::<Result<Vec<u8>, String>>()
                .map(DebugResponse::Memory)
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
            record.machine.tv(),
        ))),
        DebugCommand::OnCpu { command, .. } => handle_debug_command(record, *command),
        _ => Err("unsupported: this debug command is not implemented for the nes yet".to_string()),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => {
            Ok(MachineResponse::ClockHz(record.machine.tv().cpu_hz() as u64))
        }
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(match record.machine.tv() {
            Tv::Ntsc => 60,
            Tv::Pal => 50,
        })),
        // the frame now running ends where the PPU's vertical blank starts
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => Ok(MachineResponse::FrameRate(
            record.machine.tv().cpu_hz() as u32,
            record.machine.cycles_to_frame_end(),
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
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.cpu.halted)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc))),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.peek(address.wrapping_add(i) as u16))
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
        MachineCommand::RenderFrame => Ok(MachineResponse::Frame {
            width: nes::WIDTH as u32,
            height: nes::HEIGHT as u32,
            rgb: record.machine.render_rgb(),
        }),
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            samples: record
                .machine
                .take_audio()
                .into_iter()
                .map(|s| f32::from(s) / 32768.0)
                .collect(),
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
        _ => Err("unsupported: this command is not implemented for the nes yet".to_string()),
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
            profiles: vec![machine_profile()],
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

/// One instruction and whether a frame ended in it: frames end where the PPU's vertical blank starts.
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

    #[test]
    fn the_profile_names_the_machine() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "nintendo-nes");
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
    }

    #[test]
    fn save_states_go_through_the_save_and_load_commands() {
        assert!(
            machine_profile()
                .capabilities
                .contains(&MachineCapability::SaveState)
        );
        let mut rom = vec![b'N', b'E', b'S', 0x1A, 1, 0, 0, 0];
        rom.resize(16, 0);
        let mut prg = vec![0xEAu8; 16384];
        prg[0x3FFC..0x3FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom.extend_from_slice(&prg);
        let mut record = InstanceRecord {
            machine: Nes::from_ines(&rom).unwrap(),
            breakpoints: Vec::new(),
            sram: None,
        };
        for _ in 0..1000 {
            record.machine.step();
        }
        let Ok(MachineResponse::StateBlob(blob)) =
            handle_machine_command(&mut record, MachineCommand::SaveState)
        else {
            panic!("SaveState gave no blob");
        };
        let pc = record.machine.cpu.pc;
        for _ in 0..500 {
            record.machine.step();
        }
        assert_ne!(record.machine.cpu.pc, pc);
        handle_machine_command(&mut record, MachineCommand::LoadState { bytes: blob }).unwrap();
        assert_eq!(record.machine.cpu.pc, pc);
        let bad = handle_machine_command(
            &mut record,
            MachineCommand::LoadState {
                bytes: vec![1, 2, 3],
            },
        );
        assert!(bad.is_err());
    }

    #[test]
    fn host_key_names_resolve_to_machine_keys() {
        let keys = key_names();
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
    }

    #[test]
    fn a_copy_has_the_same_state_and_owns_no_file() {
        let mut rom = vec![b'N', b'E', b'S', 0x1A, 1, 0, 0x02, 0];
        rom.resize(16, 0);
        let mut prg = vec![0xEAu8; 16384];
        prg[0x3FFC..0x3FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom.extend_from_slice(&prg);
        let machine = Nes::from_ines(&rom).unwrap();
        let handle = {
            let mut state = state().lock().unwrap();
            let handle = state.allocate_instance();
            let record = InstanceRecord {
                machine,
                breakpoints: Vec::new(),
                sram: Some((std::path::PathBuf::from("unused"), Vec::new())),
            };
            state.instances.insert(handle, record);
            handle
        };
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
}
