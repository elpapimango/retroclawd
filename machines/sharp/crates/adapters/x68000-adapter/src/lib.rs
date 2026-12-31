//! The Sharp X68000 machine adapter: profiles, options and commands over the `x68000` crate. Linked into the program and
//! answering the host through `adapter_api::MachineAdapter`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, DisassemblyLine, RegisterField,
    RegisterSnapshot,
};
use adapter_api::{
    CpuFamily, DebugValue, DiskStatus, FnAdapter, HostMouseButton, ListProfilesRequest,
    ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCommand, MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSlot,
    MediaSnapshot, NamedValue, REQUIRED_MACHINE_DEBUG_CAPABILITIES, StepResult,
};
use x68000::keyboard;
use x68000::machine::Joystick;
use x68000::{Config, Execution, Model, X68000};

const ADAPTER_ID: &str = "retroclawd.sharp.x68000";
const ADAPTER_VERSION: &str = build_info::version_tag!();
pub const SHARP_X68000: &str = "sharp-x68000";
pub const SHARP_X68030: &str = "sharp-x68030";

/// The computer has two built-in floppy drives.
const DRIVES: u8 = 2;
/// Unix time of the clock chip's epoch, 1980-01-01.
const RTC_EPOCH: u64 = 315_532_800;
/// 2000-01-01, the clock's default: a run repeats exactly.
const RTC_DEFAULT: u64 = 946_684_800;
/// The front panel's interrupt switch.
const INTERRUPT: &str = "InterruptSwitch";

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct InstanceRecord {
    machine: X68000,
    /// The file the battery-backed memory is kept in, and what it held at the start.
    sram: Option<(PathBuf, Vec<u8>)>,
    write_protect: bool,
    /// Which keys hold SHIFT down: bit 0 the real one, the others the shifted characters by their place in the table.
    shift: u32,
    breakpoints: Vec<u64>,
}

impl InstanceRecord {
    /// Writes the battery-backed memory to its file when it changed (through a temporary file, so a crash never leaves half of one).
    fn save_sram(&mut self) {
        let Some((path, last)) = &mut self.sram else {
            return;
        };
        let now = self.machine.sram();
        if now == last.as_slice() {
            return;
        }
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            let temp = path.with_extension("tmp");
            std::fs::write(&temp, now)?;
            std::fs::rename(&temp, &*path)
        };
        match write() {
            Ok(()) => *last = now.to_vec(),
            Err(e) => eprintln!(
                "x68000: cannot save the battery-backed memory to {}: {e}",
                path.display()
            ),
        }
    }

    fn key(&mut self, name: &str, pressed: bool) -> Result<(), String> {
        if name.eq_ignore_ascii_case(INTERRUPT) {
            if pressed {
                self.machine.interrupt_switch();
            }
            return Ok(());
        }
        if let Some((port, set)) = joystick_control(name) {
            let mut held = self.machine.joystick_held(port);
            *set(&mut held) = pressed;
            self.machine.joystick(port, held);
            return Ok(());
        }
        if let Some(code) = keyboard::code(name) {
            if code == keyboard::SHIFT {
                self.hold_shift(0, pressed);
            } else {
                self.machine.key(code, pressed);
            }
            return Ok(());
        }
        let place = keyboard::SHIFTED
            .iter()
            .position(|s| s.0.eq_ignore_ascii_case(name));
        let (Some(place), Some(code)) = (place, keyboard::shifted(name)) else {
            return Err(format!("unknown key name \"{name}\" (see --list-keys)"));
        };
        // SHIFT goes down before the key and comes up after it
        if pressed {
            self.hold_shift(place + 1, true);
        }
        self.machine.key(code, pressed);
        if !pressed {
            self.hold_shift(place + 1, false);
        }
        Ok(())
    }

    fn hold_shift(&mut self, source: usize, down: bool) {
        if down {
            self.shift |= 1 << source;
        } else {
            self.shift &= !(1 << source);
        }
        self.machine.key(keyboard::SHIFT, self.shift != 0);
    }
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        self.save_sram();
    }
}

type Control = fn(&mut Joystick) -> &mut bool;

const JOYSTICK: [(&str, Control); 6] = [
    ("Up", |j| &mut j.up),
    ("Down", |j| &mut j.down),
    ("Left", |j| &mut j.left),
    ("Right", |j| &mut j.right),
    ("Fire1", |j| &mut j.a),
    ("Fire2", |j| &mut j.b),
];

/// `Joy1Up`: the port and the control it names.
fn joystick_control(name: &str) -> Option<(usize, Control)> {
    let head = name.get(..3).filter(|h| h.eq_ignore_ascii_case("joy"))?;
    let port = match name.get(head.len()..4)? {
        "1" => 0,
        "2" => 1,
        _ => return None,
    };
    let rest = name.get(4..)?;
    JOYSTICK
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(rest))
        .map(|(_, c)| (port, *c))
}

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

impl AdapterState {
    fn add(&mut self, record: InstanceRecord) -> MachineInstanceHandle {
        let handle = self.next_instance;
        self.next_instance = handle.wrapping_add(1).max(1);
        self.instances.insert(handle, record);
        handle
    }
}

fn state() -> &'static Mutex<AdapterState> {
    STATE.get_or_init(|| {
        Mutex::new(AdapterState {
            next_instance: 1,
            instances: Default::default(),
        })
    })
}

fn lock() -> Result<std::sync::MutexGuard<'static, AdapterState>, String> {
    state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())
}

fn model_of(id: &str) -> Option<Model> {
    if id.eq_ignore_ascii_case(SHARP_X68000) {
        Some(Model::X68000)
    } else if id.eq_ignore_ascii_case(SHARP_X68030) {
        Some(Model::X68030)
    } else {
        None
    }
}

fn id_of(model: Model) -> &'static str {
    match model {
        Model::X68000 => SHARP_X68000,
        Model::X68030 => SHARP_X68030,
    }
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
        required: matches!(kind, MachineOptionKind::File),
        kind,
        default,
        description: description.to_string(),
    }
}

fn default_sram(model: Model) -> PathBuf {
    Path::new("saves").join(format!("{}.sram", id_of(model)))
}

fn profile_for(model: Model) -> MachineProfile {
    let mut options = vec![
        option(
            "rom_ipl",
            MachineOptionKind::File,
            None,
            "IPL and IOCS ROM (128 KiB)",
        ),
        option(
            "rom_cg",
            MachineOptionKind::File,
            None,
            "Character generator ROM (768 KiB)",
        ),
        option(
            "ram",
            MachineOptionKind::Int {
                min: Some(1),
                max: Some(12),
            },
            Some(DebugValue::U64(4)),
            "Memory in MiB",
        ),
    ];
    if model == Model::X68000 {
        options.push(option(
            "clock",
            MachineOptionKind::Int {
                min: Some(10),
                max: Some(16),
            },
            Some(DebugValue::U64(10)),
            "Processor clock in MHz: 10, or 16 (an X68000 XVI's 16.67)",
        ));
    }
    options.extend([
        option(
            "sram_file",
            MachineOptionKind::Text,
            Some(DebugValue::Text(format!("saves/{}.sram", id_of(model)))),
            &format!(
                "Where the battery-backed settings are kept (default saves/{}.sram; none: not kept)",
                id_of(model)
            ),
        ),
        option(
            "write_protect",
            MachineOptionKind::Bool,
            Some(DebugValue::Bool(false)),
            "Write-protect the floppy disks",
        ),
        option(
            "rtc_time",
            MachineOptionKind::Int {
                min: Some(RTC_EPOCH as i64),
                max: None,
            },
            Some(DebugValue::U64(RTC_DEFAULT)),
            "The clock's start time, Unix seconds (default 2000-01-01 00:00:00)",
        ),
    ]);
    // the X68030 is timed one way only
    if model == Model::X68000 {
        options.push(adapter_api::ExecutionMode::option_defaulting(
            adapter_api::ExecutionMode::Accurate,
            "accurate (the default): with the wait states; fast: without",
        ));
    }
    MachineProfile {
        machine_id: id_of(model).to_string(),
        display_name: match model {
            Model::X68000 => "Sharp X68000",
            Model::X68030 => "Sharp X68030",
        }
        .to_string(),
        cpu_family: CpuFamily::M68k,
        default_region: None,
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::Disk,
            MachineCapability::SaveState,
            MachineCapability::Debug,
        ],
        media_kinds: vec![MediaKind::Disk],
        options,
        key_names: key_names(),
        axis_names: Vec::new(),
        typing_ms: None,
        cpus: Vec::new(),
    }
}

fn key_names() -> Vec<MachineKeyInfo> {
    let keys = keyboard::KEYS.iter().map(|&(_, name, plain, _)| {
        let pc = keyboard::ALIASES
            .iter()
            .find(|a| a.0 == name)
            .map_or(&[][..], |a| a.1);
        let info = MachineKeyInfo::with_aliases(name, pc);
        // letters and digits are known by their names, and Tab and Return by the host
        if plain.is_ascii_alphanumeric() || plain.is_ascii_control() {
            info
        } else {
            info.with_chars(&plain.to_string())
        }
    });
    let shifted = keyboard::SHIFTED
        .iter()
        .map(|(name, c)| MachineKeyInfo::new(name).with_chars(&c.to_string()));
    let sticks = (1..=2).flat_map(|p| {
        JOYSTICK
            .iter()
            .map(move |(n, _)| MachineKeyInfo::new(&format!("Joy{p}{n}")))
    });
    keys.chain(shifted)
        .chain(sticks)
        .chain([MachineKeyInfo::new(INTERRUPT)])
        .collect()
}

fn metadata_for(m: &X68000) -> MachineMetadata {
    let model = m.config().model;
    MachineMetadata {
        machine_id: id_of(model).to_string(),
        model: Some(match model {
            Model::X68000 => format!("X68000 (68000, {:.2} MHz)", f64::from(m.clock_hz()) / 1e6),
            Model::X68030 => "X68030 (68EC030, 25 MHz)".to_string(),
        }),
        region: None,
        notes: vec![
            "Runs Human68k and boots floppy disks (XDF, DIM, D88); no hard disk".to_string(),
        ],
        frame_rate: (m.clock_hz(), m.frame_clocks()),
        audio_channels: 2,
        audio_sample_rate: machine::AUDIO_SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

/// The configuration, the battery-backed file and the write-protect option.
type Settings = (Config, Option<PathBuf>, bool);

/// Builds the configuration from the request, refusing what the machine cannot be with a message that names the option.
fn settings_from(req: &MachineCreateRequest) -> Result<Settings, String> {
    let model = model_of(&req.machine_id).ok_or_else(|| {
        format!(
            "unsupported machine id \"{}\" (this adapter supports {SHARP_X68000} and {SHARP_X68030})",
            req.machine_id
        )
    })?;
    let rom = |key: &str| {
        req.roms
            .iter()
            .find(|b| b.key == key)
            .map(|b| b.bytes.clone())
            .ok_or_else(|| format!("missing required binary blob: {key}"))
    };
    let mut cfg = Config {
        model,
        cpu_hz: match model {
            Model::X68000 => 10_000_000,
            Model::X68030 => 25_000_000,
        },
        ram_mib: 4,
        execution: match adapter_api::ExecutionMode::from_options(&req.options)? {
            Some(adapter_api::ExecutionMode::Fast) => Execution::Fast,
            _ => Execution::Accurate,
        },
        ipl: rom("rom_ipl")?,
        cg: rom("rom_cg")?,
        sram: None,
        fit_ram: true,
        rtc_time: RTC_DEFAULT - RTC_EPOCH,
    };
    let mut sram = Some(default_sram(model));
    let mut write_protect = false;
    for NamedValue { key, value } in &req.options {
        match (key.as_str(), value) {
            ("ram", DebugValue::U64(v)) => {
                cfg.ram_mib =
                    u32::try_from(*v).map_err(|_| format!("option \"ram\": {v} is too much"))?;
            }
            ("clock", DebugValue::U64(10)) => cfg.cpu_hz = 10_000_000,
            ("clock", DebugValue::U64(16)) => cfg.cpu_hz = 16_666_667,
            ("sram_file", DebugValue::Text(t)) => {
                sram = (!t.eq_ignore_ascii_case("none")).then(|| PathBuf::from(t));
            }
            ("write_protect", DebugValue::Bool(v)) => write_protect = *v,
            ("rtc_time", DebugValue::U64(v)) => {
                cfg.rtc_time = v.checked_sub(RTC_EPOCH).ok_or_else(|| {
                    format!("option \"rtc_time\": {v} is before 1980, where the clock starts")
                })?;
            }
            ("ram" | "clock" | "sram_file" | "write_protect" | "rtc_time", other) => {
                return Err(format!("option \"{key}\": not {other:?}"));
            }
            // options the host passes for every machine and that mean nothing here
            _ => {}
        }
    }
    if let Some(path) = &sram {
        cfg.sram = match std::fs::read(path) {
            Ok(bytes) if bytes.len() == x68000::config::SRAM_BYTES => Some(bytes),
            Ok(bytes) => {
                return Err(format!(
                    "{} is {} bytes; the battery-backed memory is {} (option \"sram_file\")",
                    path.display(),
                    bytes.len(),
                    x68000::config::SRAM_BYTES
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e} (option \"sram_file\")", path.display())),
        };
    }
    Ok((cfg, sram, write_protect))
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let (cfg, path, write_protect) = settings_from(&req)?;
    // what the file holds; a machine without one writes it once it has settings of its own
    let kept = cfg.sram.clone().unwrap_or_default();
    let machine = X68000::new(cfg)?;
    let metadata = metadata_for(&machine);
    let instance = lock()?.add(InstanceRecord {
        machine,
        sram: path.map(|p| (p, kept)),
        write_protect,
        shift: 0,
        breakpoints: Vec::new(),
    });
    Ok(MachineCreateResponse { instance, metadata })
}

fn read_memory(m: &X68000, address: u64, len: u32) -> Vec<u8> {
    (0..u64::from(len))
        .map(|o| m.peek((address + o) as u32))
        .collect()
}

fn write_memory(m: &mut X68000, address: u64, bytes: &[u8]) -> u32 {
    let landed = |(o, b): (usize, &u8)| u32::from(m.poke((address + o as u64) as u32, *b));
    bytes.iter().enumerate().map(landed).sum()
}

fn unit(drive: u8) -> Result<usize, String> {
    if drive < DRIVES {
        Ok(usize::from(drive))
    } else {
        Err(format!("the X68000 has floppy drives 0 and 1, not {drive}"))
    }
}

fn media(m: &X68000) -> MediaSnapshot {
    let disk = |drive: u8| DiskStatus {
        attached: m.disk_image(usize::from(drive)).is_some(),
        image_id: None,
        drive: Some(drive),
        head: None,
        track: None,
        sector: None,
        controller_phase: None,
    };
    MediaSnapshot {
        tape: None,
        disks: (0..DRIVES).map(disk).collect(),
        cartridge: None,
    }
}

fn stopped(m: &X68000) -> bool {
    m.halted() || m.powered_off()
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    let m = &mut record.machine;
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(u64::from(m.clock_hz()))),
        MachineCommand::GetFrameHz => {
            let clocks = m.frame_clocks();
            Ok(MachineResponse::FrameHz(u64::from(
                (m.clock_hz() + clocks / 2) / clocks,
            )))
        }
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => {
            Ok(MachineResponse::FrameRate(m.clock_hz(), m.frame_clocks()))
        }
        MachineCommand::Step => {
            let cycles = m.step();
            Ok(MachineResponse::Step(StepResult {
                cycles,
                pc: u64::from(m.pc()),
                halted: stopped(m),
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(stopped(m))),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(m.pc()))),
        MachineCommand::SetPc { address } => {
            m.set_pc(address as u32);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Reset => {
            m.power_cycle();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ReadMemory { address, len, .. } => {
            Ok(MachineResponse::Memory(read_memory(m, address, len)))
        }
        MachineCommand::WriteMemory { address, bytes, .. }
        | MachineCommand::LoadBytes { address, bytes } => Ok(MachineResponse::BytesWritten(
            write_memory(m, address, &bytes),
        )),
        MachineCommand::RenderFrame => {
            let (width, height) = m.frame_size();
            Ok(MachineResponse::Frame {
                width: width as u32,
                height: height as u32,
                rgb: m.frame_rgb(),
            })
        }
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 2,
            sample_rate: machine::AUDIO_SAMPLE_RATE,
            samples: m
                .drain_audio()
                .into_iter()
                .map(|v| f32::from(v) / 32768.0)
                .collect(),
        }),
        MachineCommand::KeyEvent { key, pressed } => {
            record.key(&key, pressed).map(|()| MachineResponse::Ack)
        }
        MachineCommand::MouseMotion { dx, dy } => {
            m.mouse_move(dx as i32, dy as i32);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            match button {
                HostMouseButton::Left => m.mouse_button(0, pressed),
                HostMouseButton::Right => m.mouse_button(1, pressed),
                HostMouseButton::Middle | HostMouseButton::Other(_) => {}
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AxisEvent { .. } => Err("this machine has no analogue axes".to_string()),
        MachineCommand::MouseWheel { .. }
        | MachineCommand::SetBorder { .. }
        | MachineCommand::SetPortWatches { .. } => Ok(MachineResponse::Ack),
        MachineCommand::TakePortHit => Ok(MachineResponse::PortHit(None)),
        MachineCommand::GetMediaSnapshot => Ok(MachineResponse::MediaSnapshot(media(m))),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(c) => handle_debug_command(record, c).map(MachineResponse::Debug),
        // the host's frame interrupt is for machines without a video chip of their own; the front switch is a key
        MachineCommand::RequestInterrupt => {
            Err("unsupported: the video controller makes the interrupts".to_string())
        }
        MachineCommand::WriteIo { .. } => {
            Err("unsupported: the 68000 has no I/O port space".to_string())
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(m.save_state())),
        MachineCommand::LoadState { bytes } => {
            m.load_state(&bytes).map_err(|e| e.to_string())?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveSnapshot { .. } => {
            Err("unsupported: this machine has no snapshot format".to_string())
        }
        MachineCommand::AttachMedia {
            slot: MediaSlot::Disk { drive },
            bytes,
            name,
            ..
        } => {
            let unit = unit(drive)?;
            // a disk given before the first frame was in the drive at power-on; a later one is a disk change
            m.insert_disk(unit, name.as_deref(), &bytes, m.frames() > 0)?;
            if record.write_protect {
                m.protect_disk(unit, true);
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia {
            slot: MediaSlot::Disk { drive },
        } => {
            m.eject_disk(unit(drive)?);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia { .. } | MachineCommand::DetachMedia { .. } => {
            Err("unsupported: the X68000 takes floppy disks only (.xdf, .dim, .d88)".to_string())
        }
        MachineCommand::ExportDisk {
            drive,
            only_if_modified,
        } => {
            let unit = unit(drive)?;
            let image = if only_if_modified && !m.disk_dirty(unit) {
                None
            } else {
                m.disk_image(unit).transpose()?
            };
            Ok(MachineResponse::DiskImage(image))
        }
        MachineCommand::MarkDiskSaved { drive } => {
            m.mark_disk_saved(unit(drive)?);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ExportTape { .. }
        | MachineCommand::Freeze
        | MachineCommand::ExportCartridge
        | MachineCommand::ExportPrinter => Err(
            "unsupported: the X68000 has no tape, freezer, cartridge or printer here".to_string(),
        ),
    }
}

#[cfg(feature = "debug")]
fn registers(m: &X68000) -> RegisterSnapshot {
    let (d, a, sr, pc) = m.registers();
    let field = |name: String, value: u32, width_bits: u16| RegisterField {
        bank: "main".to_string(),
        name,
        value: u64::from(value),
        width_bits,
    };
    let bank =
        |letter: char, v: [u32; 8]| (0..8).map(move |i| field(format!("{letter}{i}"), v[i], 32));
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers: bank('D', d)
            .chain(bank('A', a))
            .chain([
                field("SR".to_string(), u32::from(sr), 16),
                field("PC".to_string(), pc, 32),
            ])
            .collect(),
        flags: Vec::new(),
    }
}

#[cfg(feature = "debug")]
fn handle_debug_command(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    let m = &mut record.machine;
    match command {
        DebugCommand::Layers => Ok(DebugResponse::Names(
            x68000::machine::LAYERS
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        DebugCommand::HideLayers { hidden } => {
            m.hide_layers(adapter_api::layer_bits(&x68000::machine::LAYERS, &hidden)?);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::SetWriteLog { chips } => {
            m.write_log_mut()
                .enable(x68000::machine::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(m.write_log_mut().take())),
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            x68000::machine::LOG_CHIPS
                .iter()
                .map(ToString::to_string)
                .collect(),
        )),
        // the host stops calling `step` while it is paused
        DebugCommand::Pause | DebugCommand::Resume => Ok(DebugResponse::Ack),
        DebugCommand::StepInstruction | DebugCommand::StepOver => {
            m.step();
            Ok(DebugResponse::Ack)
        }
        DebugCommand::SetBreakpoint { address } => {
            if let Err(place) = record.breakpoints.binary_search(&address) {
                record.breakpoints.insert(place, address);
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
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(registers(m))),
        DebugCommand::SetRegister { name, value } => {
            if m.set_register(&name, value as u32) {
                Ok(DebugResponse::Ack)
            } else {
                Err(format!(
                    "register {name} cannot be set (D0-D7, A0-A7 and PC can)"
                ))
            }
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "main".to_string(),
                addr_width_bits: 24,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::ReadMemory { address, len, .. } => {
            Ok(DebugResponse::Memory(read_memory(m, address, len)))
        }
        DebugCommand::WriteMemory { address, bytes, .. } => {
            write_memory(m, address, &bytes);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let model = match m.config().model {
                Model::X68000 => m68k::Model::M68000,
                Model::X68030 => m68k::Model::M68030,
            };
            let mut address = start.unwrap_or_else(|| u64::from(m.pc()));
            let mut out = Vec::with_capacity(lines as usize);
            for _ in 0..lines {
                // the longest instruction of the 68030 is 22 bytes
                let mut bytes = read_memory(m, address, 22);
                let (text, len) = m68k::disassemble::disassemble(&bytes, address as u32, model);
                bytes.truncate(len.max(2));
                let next = address + bytes.len() as u64;
                out.push(DisassemblyLine {
                    address,
                    bytes,
                    text,
                });
                address = next;
            }
            Ok(DebugResponse::Disassembly(out))
        }
        DebugCommand::GetMediaSnapshot => Ok(DebugResponse::MediaSnapshot(media(m))),
        DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(
            m.chip_dumps()
                .into_iter()
                .map(|(id, fields, registers)| {
                    let chip = ChipSnapshot::new(id, fields);
                    if registers.is_empty() {
                        chip
                    } else {
                        chip.with_blob("registers", registers)
                    }
                })
                .collect(),
        )),
        DebugCommand::OnCpu { cpu, command } => {
            if cpu == "main" {
                handle_debug_command(record, *command)
            } else {
                Err(format!(
                    "unknown cpu \"{cpu}\" (this machine has only \"main\")"
                ))
            }
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata_for(m))),
    }
}

fn adapter_list_profiles(_req: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: vec![profile_for(Model::X68000), profile_for(Model::X68030)],
        })
    })
}

fn adapter_create_instance(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || create_machine(req))
}

fn adapter_destroy_instance(i: MachineInstanceHandle) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        lock()?
            .instances
            .remove(&i)
            .map(drop)
            .ok_or_else(|| format!("unknown machine instance handle {i}"))
    })
}

fn adapter_instance_call(
    i: MachineInstanceHandle,
    req: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || {
        let mut st = lock()?;
        let record = st
            .instances
            .get_mut(&i)
            .ok_or_else(|| format!("unknown machine instance handle {i}"))?;
        let response = handle_machine_command(record, req.command)?;
        Ok(MachineInstanceCallResponse { response })
    })
}

/// One instruction: its clocks, and whether the picture ended in it.
fn adapter_step_frame(i: MachineInstanceHandle) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || {
        let Ok(mut st) = lock() else {
            return (0, false);
        };
        st.instances.get_mut(&i).map_or((0, false), |r| {
            (r.machine.step(), r.machine.take_frame_end())
        })
    })
}

fn adapter_step(i: MachineInstanceHandle) -> u32 {
    adapter_step_frame(i).0
}

fn adapter_halted(i: MachineInstanceHandle) -> bool {
    adapter_api::guard::has_crashed()
        || adapter_api::guard::guarded("halted", true, || {
            lock().map_or(true, |st| {
                st.instances.get(&i).is_none_or(|r| stopped(&r.machine))
            })
        })
}

fn adapter_pc(i: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc", 0, || {
        lock().map_or(0, |st| {
            st.instances
                .get(&i)
                .map_or(0, |r| u64::from(r.machine.pc()))
        })
    })
}

/// A copy for run-ahead. It owns no file: the battery-backed one stays with the original.
fn adapter_clone_instance(
    i: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut st = lock().ok()?;
    let record = st.instances.get(&i)?;
    let copy = InstanceRecord {
        machine: record.machine.clone(),
        sram: None,
        write_protect: record.write_protect,
        shift: record.shift,
        breakpoints: record.breakpoints.clone(),
    };
    Some(Ok(st.add(copy)))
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
mod tests;
