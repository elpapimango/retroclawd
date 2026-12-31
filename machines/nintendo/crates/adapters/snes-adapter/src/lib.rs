//! The `snes` machine adapter: profile, options and commands over the `snes` machine crate (Super Nintendo / Super Famicom,
//! NTSC; LoROM and HiROM cartridges without coprocessors). It is linked into the program and answers the host through `adapter_api::MachineAdapter`: an instance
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
use snes::{MASTER_HZ, SAMPLE_RATE, Snes};

const MACHINE_ID: &str = "nintendo-snes";
const ADAPTER_ID: &str = "retroclawd.snes.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: Snes,
    breakpoints: Vec<u64>,
    /// The battery RAM's file and the contents read from it (written back at exit when they changed).
    sram: Option<(std::path::PathBuf, Vec<u8>)>,
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        let Some((path, loaded)) = &self.sram else {
            return;
        };
        let now = self.machine.battery_ram();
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
        display_name: "Super Nintendo Entertainment System / Super Famicom (NTSC)".to_string(),
        cpu_family: CpuFamily::Other("65c816".to_string()),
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
                description: "ROM image (.sfc, .smc): LoROM or HiROM, with or without a DSP-1, Super FX or SA-1 chip; a 512-byte copier header is skipped".to_string(),
            },
            MachineOptionInfo {
                key: "rom_dsp".to_string(),
                flag: "rom-dsp".to_string(),
                short: None,
                kind: MachineOptionKind::File,
                default: None,
                required: false,
                description: "The DSP-1 math chip's firmware (dsp1b.rom, 8192 bytes), needed only by games that have the chip; --firmware auto finds it".to_string(),
            },
            MachineOptionInfo {
                key: "sram".to_string(),
                flag: "sram".to_string(),
                short: None,
                kind: MachineOptionKind::Text,
                default: None,
                required: false,
                description: "The battery-backed RAM's file for a cartridge with a battery (default saves/snes-<hash>.sav; a missing file is empty RAM), read at start and written at exit when it changed; none: keep it in memory only".to_string(),
            },
        ],
        key_names: key_names(),
        cpus: vec![
            CpuInfo {
                id: "main".to_string(),
                name: "Ricoh 5A22 (65C816)".to_string(),
                family: CpuFamily::Other("65c816".to_string()),
                address_space: "main".to_string(),
            },
            CpuInfo {
                id: "spc".to_string(),
                name: "Sony SPC700 (S-SMP)".to_string(),
                family: CpuFamily::Other("spc700".to_string()),
                address_space: "apuram".to_string(),
            },
        ],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The inputs and their default host keys: arrows, X (A), Z (B), S (X), A (Y), Q (L), W (R), Right Shift (Select), Enter (Start).
const KEYS: [(&str, &[&str]); 24] = [
    ("Joy1Up", &["up", "arrowup"]),
    ("Joy1Down", &["down", "arrowdown"]),
    ("Joy1Left", &["left", "arrowleft"]),
    ("Joy1Right", &["right", "arrowright"]),
    ("Joy1A", &["x", "keyx"]),
    ("Joy1B", &["z", "keyz"]),
    ("Joy1X", &["s", "keys"]),
    ("Joy1Y", &["a", "keya"]),
    ("Joy1L", &["q", "keyq"]),
    ("Joy1R", &["w", "keyw"]),
    ("Joy1Select", &["shift_right", "shiftright"]),
    ("Joy1Start", &["enter", "return"]),
    ("Joy2Up", &[]),
    ("Joy2Down", &[]),
    ("Joy2Left", &[]),
    ("Joy2Right", &[]),
    ("Joy2A", &[]),
    ("Joy2B", &[]),
    ("Joy2X", &[]),
    ("Joy2Y", &[]),
    ("Joy2L", &[]),
    ("Joy2R", &[]),
    ("Joy2Select", &[]),
    ("Joy2Start", &[]),
];

fn key_names() -> Vec<MachineKeyInfo> {
    KEYS.iter()
        .map(|(name, aliases)| MachineKeyInfo::with_aliases(name, aliases))
        .collect()
}

fn metadata() -> MachineMetadata {
    MachineMetadata {
        machine_id: MACHINE_ID.to_string(),
        region: Some("ntsc".to_string()),
        // 262 lines of 1364 master clocks
        frame_rate: (MASTER_HZ as u32, 357_368),
        // 8:7 pixel aspect of the NTSC picture
        pixel_aspect: (8, 7),
        audio_channels: 2,
        audio_sample_rate: SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

/// A frame hi-res in one direction only (512 x 224, or 256 x 448) is doubled in the other: the picture's shape on screen
/// is worked out from its size.
fn keep_shape(width: usize, height: usize, rgb: Vec<u8>) -> (usize, usize, Vec<u8>) {
    let (wide, tall) = (width > 256, height > 239);
    if wide == tall {
        (width, height, rgb)
    } else if wide {
        let rows = rgb.chunks(width * 3).flat_map(|row| [row, row]);
        (width, height * 2, rows.flatten().copied().collect())
    } else {
        let pixels = rgb.chunks(3).flat_map(|p| [p, p]);
        (width * 2, height, pixels.flatten().copied().collect())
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
            Some(format!("saves/snes-{h:016x}.sav").into())
        }
    }
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    if req.machine_id != MACHINE_ID {
        return Err(format!(
            "unsupported machine id \"{}\" (adapter supports snes)",
            req.machine_id
        ));
    }
    let mut sram_option = None;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("sram", DebugValue::Text(v)) => sram_option = Some(v.clone()),
            ("execution_mode", _) => {}
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for snes"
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
    let image = sfc::Sfc::parse(&rom).map_err(|e| format!("option \"rom\": {e:?}"))?;
    let mut machine = Snes::from_sfc(&image);
    if machine.needs_dsp_firmware() {
        let firmware = req
            .roms
            .iter()
            .find(|blob| blob.key.eq_ignore_ascii_case("rom_dsp"))
            .ok_or_else(|| {
                "this game has a DSP-1 math chip: give its firmware with --rom-dsp dsp1b.rom or --firmware auto"
                    .to_string()
            })?;
        machine
            .set_dsp_firmware(&firmware.bytes)
            .map_err(|e| format!("option \"rom_dsp\": {e}"))?;
    }
    let sram = if !machine.battery_ram().is_empty() {
        save_path(sram_option.as_deref(), &rom).map(|path| {
            if let Ok(bytes) = std::fs::read(&path) {
                machine.set_battery_ram(&bytes);
            }
            let loaded = machine.battery_ram().to_vec();
            (path, loaded)
        })
    } else {
        None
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
            sram,
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata(),
    })
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &Snes) -> RegisterSnapshot {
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
        cpu_family: CpuFamily::Other("65c816".to_string()),
        registers: vec![
            field("A", u64::from(c.a), 16),
            field("X", u64::from(c.x), 16),
            field("Y", u64::from(c.y), 16),
            field("S", u64::from(c.s), 16),
            field("D", u64::from(c.d), 16),
            field("DB", u64::from(c.db), 8),
            field("PB", u64::from(c.pb), 8),
            field("PC", u64::from(c.pc), 16),
            field("P", u64::from(c.p), 8),
            field("E", u64::from(c.e), 1),
        ],
        flags: vec![
            flag("N", 0x80),
            flag("V", 0x40),
            flag("M", 0x20),
            flag("X", 0x10),
            flag("D", 0x08),
            flag("I", 0x04),
            flag("Z", 0x02),
            flag("C", 0x01),
        ],
    }
}

#[cfg(feature = "debug")]
fn disassemble(machine: &mut Snes, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut out = Vec::new();
    let mut pc = start as u32 & 0xFF_FFFF;
    let (m16, x16) = (
        !machine.cpu.e && machine.cpu.p & 0x20 == 0,
        !machine.cpu.e && machine.cpu.p & 0x10 == 0,
    );
    for _ in 0..lines {
        let bytes: Vec<u8> = (0..4)
            .map(|i| machine.peek(pc.wrapping_add(i) & 0xFF_FFFF))
            .collect();
        let (text, len) = w65c816::disassemble::disassemble(&bytes, pc, m16, x16);
        out.push(DisassemblyLine {
            address: u64::from(pc),
            bytes: bytes[..len].to_vec(),
            text,
        });
        // the program counter wraps inside its bank
        pc = (pc & 0xFF_0000) | (pc.wrapping_add(len as u32) & 0xFFFF);
    }
    out
}

/// A debug command addressed to the sound CPU (`OnCpu { cpu: "spc", .. }`): its registers, its 64 KB and its disassembly.
#[cfg(feature = "debug")]
fn handle_spc_debug(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        DebugCommand::GetRegisters => {
            let c = &record.machine.spc;
            let field = |name: &str, value: u64, bits: u16| RegisterField {
                bank: "spc".to_string(),
                name: name.to_string(),
                value,
                width_bits: bits,
            };
            let flag = |name: &str, bit: u8| NamedValue {
                key: name.to_string(),
                value: DebugValue::Bool(c.psw & bit != 0),
            };
            Ok(DebugResponse::Registers(RegisterSnapshot {
                cpu_family: CpuFamily::Other("spc700".to_string()),
                registers: vec![
                    field("A", u64::from(c.a), 8),
                    field("X", u64::from(c.x), 8),
                    field("Y", u64::from(c.y), 8),
                    field("SP", u64::from(c.sp), 8),
                    field("PC", u64::from(c.pc), 16),
                    field("PSW", u64::from(c.psw), 8),
                ],
                flags: vec![
                    flag("N", 0x80),
                    flag("V", 0x40),
                    flag("P", 0x20),
                    flag("B", 0x10),
                    flag("H", 0x08),
                    flag("I", 0x04),
                    flag("Z", 0x02),
                    flag("C", 0x01),
                ],
            }))
        }
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(
            (0..u64::from(len))
                .map(|i| record.machine.sys.apu.ram[(address.wrapping_add(i) & 0xFFFF) as usize])
                .collect(),
        )),
        DebugCommand::GetDisassembly { start, lines } => {
            let mut pc = start.unwrap_or_else(|| u64::from(record.machine.spc.pc)) as u16;
            let mut out = Vec::new();
            for _ in 0..lines {
                let bytes: Vec<u8> = (0..3)
                    .map(|i| record.machine.sys.apu.ram[pc.wrapping_add(i) as usize])
                    .collect();
                let (text, len) = spc700::disassemble::disassemble(&bytes, pc);
                out.push(DisassemblyLine {
                    address: u64::from(pc),
                    bytes: bytes[..len].to_vec(),
                    text,
                });
                pc = pc.wrapping_add(len as u16);
            }
            Ok(DebugResponse::Disassembly(out))
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "apuram".to_string(),
                addr_width_bits: 16,
                bank_context: Vec::new(),
            }]))
        }
        _ => {
            Err("unsupported: this debug command is not implemented for the spc700 yet".to_string())
        }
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
            snes::LAYERS.iter().map(ToString::to_string).collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::HideLayers { hidden } => {
            record
                .machine
                .hide_layers(adapter_api::layer_bits(&snes::LAYERS, &hidden)?);
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .write_log_mut()
                .enable(&snes::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            snes::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        DebugCommand::GetAddressSpaces => Ok(DebugResponse::AddressSpaces(
            [
                ("main", 24),
                ("wram", 17),
                ("vram", 16),
                ("cgram", 9),
                ("oam", 10),
                ("apuram", 16),
            ]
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
                    record.machine.peek_space(space, address.wrapping_add(i)).ok_or_else(|| {
                        format!("unknown memory space \"{space}\" (main, wram, vram, cgram, oam, apuram)")
                    })
                })
                .collect::<Result<Vec<u8>, String>>()
                .map(DebugResponse::Memory)
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let start = start.unwrap_or_else(|| u64::from(record.machine.cpu.pc24()));
            Ok(DebugResponse::Disassembly(disassemble(
                &mut record.machine,
                start,
                lines,
            )))
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata())),
        DebugCommand::OnCpu { cpu, command } => match cpu.as_str() {
            "main" => handle_debug_command(record, *command),
            "spc" => handle_spc_debug(record, *command),
            other => Err(format!("unknown cpu \"{other}\" (main, spc)")),
        },
        _ => Err("unsupported: this debug command is not implemented for the snes yet".to_string()),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(MASTER_HZ as u64)),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(60)),
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => Ok(MachineResponse::FrameRate(MASTER_HZ as u32, 357_368)),
        MachineCommand::RequestInterrupt => Ok(MachineResponse::Ack),
        MachineCommand::Reset => {
            record.machine.reset();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let (cycles, _) = record.machine.step();
            Ok(MachineResponse::Step(adapter_api::StepResult {
                cycles,
                pc: u64::from(record.machine.cpu.pc24()),
                halted: record.machine.cpu.stopped,
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(record.machine.cpu.stopped)),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(record.machine.cpu.pc24()))),
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| {
                    record
                        .machine
                        .peek(address.wrapping_add(i) as u32 & 0xFF_FFFF)
                })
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
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = keep_shape(
                record.machine.sys.ppu.frame_width(),
                record.machine.sys.ppu.frame_height,
                record.machine.render_rgb(),
            );
            Ok(MachineResponse::Frame {
                width: width as u32,
                height: height as u32,
                rgb,
            })
        }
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
        _ => Err("unsupported: this command is not implemented for the snes yet".to_string()),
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
            Some(record) => record.machine.step().0,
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
            Some(record) => record.machine.step(),
            None => (0, false),
        }
    })
}

fn adapter_halted(instance: MachineInstanceHandle) -> bool {
    adapter_api::guard::has_crashed()
        || !state().lock().is_ok_and(|s| {
            s.instances
                .get(&instance)
                .is_some_and(|r| !r.machine.cpu.stopped)
        })
}

fn adapter_pc(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || {
        let Ok(state) = state().lock() else { return 0 };
        state
            .instances
            .get(&instance)
            .map_or(0, |r| u64::from(r.machine.cpu.pc24()))
    })
}

/// A copy for run-ahead. It owns no file: the battery RAM's file stays with the original.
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
    fn a_half_hi_res_frame_keeps_its_shape() {
        let (w, h, rgb) = keep_shape(512, 1, vec![7; 512 * 3]);
        assert_eq!((w, h, rgb.len()), (512, 2, 512 * 2 * 3));
        let (w, h, rgb) = keep_shape(256, 448, vec![7; 256 * 448 * 3]);
        assert_eq!((w, h, rgb.len()), (512, 448, 512 * 448 * 3));
        assert_eq!(keep_shape(256, 224, vec![]).0, 256);
    }

    #[test]
    fn the_profile_names_the_machine() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "nintendo-snes");
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
    }

    #[test]
    fn save_states_go_through_the_save_and_load_commands() {
        assert!(
            machine_profile()
                .capabilities
                .contains(&MachineCapability::SaveState)
        );
        let mut rom = vec![0u8; 0x8000];
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        let mut sfc = sfc::Sfc::build(rom, &sfc::BuildOptions::default()).unwrap();
        sfc.fix_checksum();
        let mut record = InstanceRecord {
            machine: Snes::from_sfc(&sfc),
            breakpoints: Vec::new(),
            sram: None,
        };
        for _ in 0..3 {
            record.machine.run_frame();
        }
        let Ok(MachineResponse::StateBlob(blob)) =
            handle_machine_command(&mut record, MachineCommand::SaveState)
        else {
            panic!("SaveState gave no blob");
        };
        let frames = record.machine.sys.frames;
        for _ in 0..3 {
            record.machine.run_frame();
        }
        assert_ne!(record.machine.sys.frames, frames);
        handle_machine_command(&mut record, MachineCommand::LoadState { bytes: blob }).unwrap();
        assert_eq!(record.machine.sys.frames, frames);
        let bad = handle_machine_command(
            &mut record,
            MachineCommand::LoadState {
                bytes: vec![1, 2, 3],
            },
        );
        assert!(bad.is_err());
    }

    #[test]
    fn a_copy_has_the_same_state_and_writes_no_battery_file() {
        let mut rom = vec![0u8; 0x8000];
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        let options = sfc::BuildOptions {
            ram_size: 1,
            ..Default::default()
        };
        let mut sfc = sfc::Sfc::build(rom, &options).unwrap();
        sfc.fix_checksum();
        let file = std::env::temp_dir().join(format!("rc-snes-copy-{}.srm", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let machine = Snes::from_sfc(&sfc);
        // contents unlike the machine's: a drop that owns the file writes it
        let loaded = vec![0xA5u8; machine.battery_ram().len()];
        assert!(!loaded.is_empty(), "the cartridge has battery RAM");
        let lock = || state().lock().unwrap();
        let handle = {
            let mut state = lock();
            let handle = state.allocate_instance();
            let record = InstanceRecord {
                machine,
                breakpoints: Vec::new(),
                sram: Some((file.clone(), loaded)),
            };
            state.instances.insert(handle, record);
            handle
        };
        {
            let mut state = lock();
            state.record_mut(handle).unwrap().machine.run_frame();
        }
        let copy = ADAPTER
            .clone_instance(handle)
            .expect("the adapter copies")
            .expect("copy");
        let state_of = |h| {
            let mut state = lock();
            let record = state.record_mut(h).unwrap();
            match handle_machine_command(record, MachineCommand::SaveState) {
                Ok(MachineResponse::StateBlob(blob)) => blob,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(state_of(copy), state_of(handle));
        adapter_destroy_instance(copy).unwrap();
        assert!(!file.exists(), "the copy wrote the battery file");
        adapter_destroy_instance(handle).unwrap();
        assert!(file.exists(), "the original saves as before");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn host_key_names_resolve_to_machine_keys() {
        let keys = key_names();
        for (host, want) in [
            ("x", "Joy1A"),
            ("s", "Joy1X"),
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
}
