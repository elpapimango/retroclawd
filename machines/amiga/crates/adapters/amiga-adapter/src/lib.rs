//! The Amiga machine adapter: profile, options and commands over the `amiga` crate. Linked into the program and answering the
//! host through `adapter_api::MachineAdapter`.
//!
//! Four machines: the Amiga 500, 500 Plus and 1200 with floppies, keyboard and joysticks, and the CD32 console (`cd32.rs`).

mod cd32;
mod system_keymaps;

use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, DisassemblyLine};
use adapter_api::{
    BinaryBlob, CpuFamily, DebugValue, FnAdapter, HostMouseButton, ListProfilesRequest,
    ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCommand, MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSlot,
    MediaSnapshot, NamedValue, REQUIRED_MACHINE_DEBUG_CAPABILITIES, StepResult,
};
#[cfg(feature = "debug")]
use adapter_api::{RegisterField, RegisterSnapshot};
use amiga::machine::Amiga;
use amiga::machine::{CANVAS_H, CANVAS_W};
use amiga::{Config, Region};

const ADAPTER_ID: &str = "retroclawd.amiga.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();
/// The A500's machine id.
pub const AMIGA_500: &str = "amiga-500";
/// The A500 Plus: the ECS chip set and 1 MiB of chip RAM (fact V12).
pub const AMIGA_500_PLUS: &str = "amiga-500plus";
/// The A1200: the AGA chip set, a 68EC020 and 2 MiB of chip RAM (facts A1-A6).
pub const AMIGA_1200: &str = "amiga-1200";
/// The CD32: the A1200's chips with Akiko and a CD drive (facts AK1-AK13, CP1-CP4).
pub const AMIGA_CD32: &str = "amiga-cd32";

/// Which of the machines the adapter offers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    A500,
    A500Plus,
    A1200,
    Cd32,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::A500, Kind::A500Plus, Kind::A1200, Kind::Cd32];

    fn id(self) -> &'static str {
        match self {
            Kind::A500 => AMIGA_500,
            Kind::A500Plus => AMIGA_500_PLUS,
            Kind::A1200 => AMIGA_1200,
            Kind::Cd32 => AMIGA_CD32,
        }
    }

    fn from_id(id: &str) -> Option<Kind> {
        Self::ALL
            .into_iter()
            .find(|k| id.eq_ignore_ascii_case(k.id()))
    }

    #[cfg(feature = "debug")]
    fn of(model: amiga::Model) -> Kind {
        match model {
            amiga::Model::A500 => Kind::A500,
            amiga::Model::A500Plus => Kind::A500Plus,
            amiga::Model::A1200 => Kind::A1200,
            amiga::Model::Cd32 => Kind::Cd32,
        }
    }
}

/// The PAL CPU clock (fact B1: 7 093 790 Hz) and the clocks of one frame (142 102, fact B1).
const CLOCK_HZ: u64 = 7_093_790;
const FRAME_CLOCKS: u32 = 142_102;

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct InstanceRecord {
    machine: Amiga,
    /// What is pressed on each controller port (`JoyBits`), port 0 and 1.
    joy: [u8; 2],
    /// The file the serial port's output goes to (option `serial_out`).
    serial_out: Option<std::path::PathBuf>,
    /// The characters the system's keymap types (option `system_keymap`; the CD32 has no keyboard).
    typed: Option<adapter_api::typed_keys::TypedKeys<u8>>,
    /// The CD32's save memory file, written when the machine goes.
    backup: Option<cd32::Backup>,
    paused: bool,
    breakpoints: Vec<u64>,
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        if let Some(b) = &self.backup {
            b.save(&self.machine);
        }
    }
}

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

fn state() -> &'static Mutex<AdapterState> {
    STATE.get_or_init(|| {
        Mutex::new(AdapterState {
            next_instance: 1,
            instances: Default::default(),
        })
    })
}

fn option(
    key: &str,
    kind: MachineOptionKind,
    default: Option<DebugValue>,
    required: bool,
    description: &str,
) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind,
        default,
        required,
        description: description.to_string(),
    }
}

#[cfg(test)]
fn profile() -> MachineProfile {
    profile_for(Kind::A500)
}

fn profile_for(kind: Kind) -> MachineProfile {
    let (chip_max, chip_default, slow_default, fast_default) = match kind {
        Kind::A500 => (512, 512, 1024, 1024),
        Kind::A500Plus => (1024, 1024, 0, 1024),
        Kind::A1200 => (2048, 2048, 0, 2048),
        Kind::Cd32 => return cd32_profile(),
    };
    MachineProfile {
        machine_id: kind.id().to_string(),
        display_name: match kind {
            Kind::A500 => "Commodore Amiga 500",
            Kind::A500Plus => "Commodore Amiga 500 Plus",
            Kind::A1200 => "Commodore Amiga 1200",
            Kind::Cd32 => unreachable!("has its own profile"),
        }
        .to_string(),
        cpu_family: CpuFamily::M68k,
        default_region: Some("pal".to_string()),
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
        options: vec![
            option(
                "rom_kickstart",
                MachineOptionKind::File,
                None,
                true,
                "Kickstart ROM image (256 or 512 KiB; 1.3, 2.04 or 1.2)",
            ),
            option(
                "chip_ram",
                MachineOptionKind::Int {
                    min: Some(512),
                    max: Some(chip_max),
                },
                Some(DebugValue::U64(chip_default)),
                false,
                match kind {
                    Kind::A500 => "Chip RAM in KiB (OCS: 512)",
                    Kind::A500Plus => "Chip RAM in KiB (ECS: 512 or 1024)",
                    Kind::A1200 | Kind::Cd32 => "Chip RAM in KiB (AGA: 512, 1024 or 2048)",
                },
            ),
            option(
                "slow_ram",
                MachineOptionKind::Int {
                    min: Some(0),
                    max: Some(1536),
                },
                Some(DebugValue::U64(slow_default)),
                false,
                "Slow (trapdoor) RAM at $C00000 in KiB, steps of 256",
            ),
            option(
                "fast_ram",
                MachineOptionKind::Int {
                    min: Some(0),
                    max: Some(8192),
                },
                Some(DebugValue::U64(fast_default)),
                false,
                "Fast RAM (one autoconfig Zorro II board) in KiB, a power of two from 64",
            ),
            adapter_api::ExecutionMode::option_defaulting(
                adapter_api::ExecutionMode::Accurate,
                "accurate (the default): every device at its own rate; fast: a blit is busy for one colour clock and a disk transfer completes at its first word (picture and audio are the same); on the A1200 fast also drops the 68EC020 instruction cache and bus timing for a flat estimate",
            ),
            option(
                "rtc_time",
                MachineOptionKind::Int {
                    min: Some(0),
                    max: None,
                },
                Some(DebugValue::U64(946_684_800)),
                false,
                "The clock chip's start time, Unix seconds UTC (default 2000-01-01 00:00:00)",
            ),
            option(
                "serial_out",
                MachineOptionKind::Text,
                None,
                false,
                "A file the serial port's output is appended to (nothing is connected otherwise)",
            ),
            option(
                "system_keymap",
                MachineOptionKind::Enum {
                    choices: std::iter::once("usa")
                        .chain(system_keymaps::NATIONAL.map(|(name, _)| name))
                        .map(String::from)
                        .collect(),
                },
                Some(DebugValue::Text("usa".to_string())),
                false,
                "The keymap the system uses, by the name of its file in devs:keymaps, so that typed characters press the keys that make them. Kickstart starts with usa; name the one your Workbench disk loads with SetMap (s Sweden and Finland, d Germany, dk Denmark, n Norway, f France, e Spain, i Italy, is Iceland, ch1 and ch2 Switzerland, cdn Canada, gb Britain)",
            ),
        ],
        key_names: key_names(),
        axis_names: Vec::new(),
        typing_ms: None,
        cpus: Vec::new(),
    }
}

fn cd32_profile() -> MachineProfile {
    MachineProfile {
        machine_id: AMIGA_CD32.to_string(),
        display_name: "Commodore Amiga CD32".to_string(),
        cpu_family: CpuFamily::M68k,
        default_region: Some("pal".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::SaveState,
            MachineCapability::Debug,
        ],
        media_kinds: cd32::media_kinds(),
        options: cd32::options(),
        key_names: cd32::key_names(),
        axis_names: Vec::new(),
        cpus: Vec::new(),
        typing_ms: None,
    }
}

fn key_names() -> Vec<MachineKeyInfo> {
    let mut keys: Vec<MachineKeyInfo> = amiga::keycodes::KEYS
        .iter()
        .map(|(name, _)| MachineKeyInfo::new(name))
        .chain(
            amiga::keycodes::JOYSTICK_KEYS
                .iter()
                .map(|(name, ..)| MachineKeyInfo::new(name)),
        )
        .collect();
    let missing = adapter_api::set_key_chars(&mut keys, amiga::keycodes::KEY_CHARS);
    debug_assert!(missing.is_empty(), "{missing:?}");
    keys
}

fn metadata_for(region: Region, kind: Kind) -> MachineMetadata {
    let ntsc = region == Region::Ntsc;
    MachineMetadata {
        machine_id: kind.id().to_string(),
        model: Some(
            match kind {
                Kind::A500 => "A500 (OCS)",
                Kind::A500Plus => "A500 Plus (ECS)",
                Kind::A1200 => "A1200 (AGA, 68EC020)",
                Kind::Cd32 => "CD32 (AGA, 68EC020, Akiko)",
            }
            .to_string(),
        ),
        region: Some(if ntsc { "ntsc" } else { "pal" }.to_string()),
        notes: vec![if kind == Kind::Cd32 {
            "Boots CD32 discs and plays audio CDs; two CD32 pads, a mouse in port 1, save memory, PAL and NTSC"
        } else {
            "Runs Kickstart and boots ADF disks (read and write, DF0-DF3); audio and sprites; keyboard, mouse, joystick, clock, PAL and NTSC"
        }
        .to_string()],
        frame_rate: if ntsc { (7_159_090, 119_664) } else { (CLOCK_HZ as u32, FRAME_CLOCKS) },
        // The 720 x 287 canvas is hires pixels on non-interlaced lines: a pixel is half as wide as it is tall on a 4:3 monitor (owner's decision 2026-12-04).
        pixel_aspect: (1, 2),
        // what `DrainAudio` answers with: unset, the host takes the two channels for one and plays them at half speed
        audio_channels: 2,
        audio_sample_rate: machine::AUDIO_SAMPLE_RATE,
        ..MachineMetadata::default()
    }
}

fn blob<'a>(roms: &'a [BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|b| b.key == key)
        .map(|b| b.bytes.as_slice())
}

/// Builds the configuration from the request, refusing what the machine cannot represent with a message that names the option.
fn config_from(req: &MachineCreateRequest, hashed: bool) -> Result<Config, String> {
    let Some(kind) = Kind::from_id(&req.machine_id) else {
        return Err(format!(
            "unsupported machine id \"{}\" (this adapter supports {AMIGA_500}, {AMIGA_500_PLUS}, {AMIGA_1200} and {AMIGA_CD32})",
            req.machine_id
        ));
    };
    let region = match req.region.as_deref() {
        None | Some("pal") => Region::Pal,
        Some("ntsc") => Region::Ntsc,
        Some(other) => {
            return Err(format!("region \"{other}\": must be pal or ntsc"));
        }
    };
    let kickstart = blob(&req.roms, "rom_kickstart")
        .ok_or_else(|| "missing required binary blob: rom_kickstart".to_string())?;
    let mut cfg = match kind {
        Kind::A500 => Config::a500(kickstart.to_vec()),
        Kind::A500Plus => Config::a500_plus(kickstart.to_vec()),
        Kind::A1200 => Config::a1200(kickstart.to_vec()),
        Kind::Cd32 => {
            let ext = blob(&req.roms, "rom_extended")
                .ok_or_else(|| "missing required binary blob: rom_extended".to_string())?;
            let mut cfg = Config::cd32(kickstart.to_vec(), ext.to_vec());
            cfg.cd_double = cd32::always_double(&req.options)?;
            cfg
        }
    };
    cfg.region = region;
    cfg.execution = match adapter_api::ExecutionMode::from_options(&req.options)? {
        Some(adapter_api::ExecutionMode::Fast) => amiga::Execution::Fast,
        _ => amiga::Execution::Accurate,
    };
    for NamedValue { key, value } in &req.options {
        match (key.as_str(), value) {
            // the CD32's memory is soldered in
            ("chip_ram" | "slow_ram" | "fast_ram", _) if kind == Kind::Cd32 => {
                return Err(format!(
                    "option {key}: the CD32 has 2 MiB of chip RAM and no other"
                ));
            }
            ("chip_ram", DebugValue::U64(v)) => {
                cfg.chip_kib =
                    u32::try_from(*v).map_err(|_| format!("chip_ram {v}: out of range"))?
            }
            ("slow_ram", DebugValue::U64(v)) => {
                cfg.slow_kib =
                    u32::try_from(*v).map_err(|_| format!("slow_ram {v}: out of range"))?
            }
            ("fast_ram", DebugValue::U64(v)) => {
                cfg.fast_kib =
                    u32::try_from(*v).map_err(|_| format!("fast_ram {v}: out of range"))?
            }
            ("chip_ram" | "slow_ram" | "fast_ram", other) => {
                return Err(format!(
                    "option {key}: expected a number of KiB, got {other:?}"
                ));
            }
            ("execution_mode", _) => {
                // read below by ExecutionMode::from_options
            }
            ("rtc_time", DebugValue::U64(v)) => {
                cfg.rtc_time =
                    i64::try_from(*v).map_err(|_| format!("rtc_time {v}: out of range"))?;
            }
            ("rtc_time", other) => {
                return Err(format!(
                    "option rtc_time: expected Unix seconds, got {other:?}"
                ));
            }
            // Options the host passes for every machine and that mean nothing here.
            _ => {}
        }
    }
    cfg.validate_with(hashed)
        .map_err(|e| format!("{e}; Kickstart SHA-1 {}", cfg.kickstart_sha1()))?;
    Ok(cfg)
}

/// The option `serial_out`: a file the serial port's output is written to (appended as the program runs).
fn serial_out_path(options: &[NamedValue]) -> Option<std::path::PathBuf> {
    options
        .iter()
        .find_map(|o| match (o.key.as_str(), &o.value) {
            ("serial_out", DebugValue::Text(t)) if !t.is_empty() => {
                Some(std::path::PathBuf::from(t))
            }
            _ => None,
        })
}

fn create_machine(
    req: MachineCreateRequest,
    hashed: bool,
) -> Result<MachineCreateResponse, String> {
    let cfg = config_from(&req, hashed)?;
    let serial_out = serial_out_path(&req.options);
    let region = cfg.region;
    let kind = Kind::from_id(&req.machine_id).unwrap_or(Kind::A500);
    let typed = if kind == Kind::Cd32 {
        None
    } else {
        let name = req.options.iter().find_map(|o| match &o.value {
            DebugValue::Text(t) if o.key == "system_keymap" => Some(t.as_str()),
            _ => None,
        });
        Some(system_keymaps::keyboard(name.unwrap_or("usa"))?)
    };
    let mut machine = if hashed {
        Amiga::new(cfg)?
    } else {
        Amiga::new_unhashed(cfg)?
    };
    let backup = if kind == Kind::Cd32 {
        cd32::equip(&mut machine, &req.options)?
    } else {
        None
    };
    let mut st = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = st.next_instance;
    st.next_instance = st.next_instance.wrapping_add(1).max(1);
    st.instances.insert(
        instance,
        InstanceRecord {
            machine,
            joy: [0; 2],
            serial_out,
            typed,
            backup,
            paused: false,
            breakpoints: Vec::new(),
        },
    );
    Ok(MachineCreateResponse {
        instance,
        metadata: metadata_for(region, kind),
    })
}

/// The picture as the host shows it. The host takes its shape from its size and the pixel aspect of the plain 720-wide canvas, so a
/// super-hires or an interlaced frame is doubled in the other direction too and keeps that shape.
fn shown_frame(m: &Amiga) -> (u32, u32, Vec<u8>) {
    let (w, h) = m.frame_size();
    let (sx, sy) = if m.programmable_mode() {
        programmed_scale(w, h)
    } else {
        shape_scale(w, h)
    };
    let frame = m.frame();
    let mut rgb = Vec::with_capacity(w * sx * h * sy * 3);
    for line in frame.chunks(w) {
        let start = rgb.len();
        for p in line {
            for _ in 0..sx {
                rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
        }
        for _ in 1..sy {
            rgb.extend_from_within(start..start + w * sx * 3);
        }
    }
    ((w * sx) as u32, (h * sy) as u32, rgb)
}

/// How often the columns and lines of a programmable screen mode are repeated to come nearest the shape of the plain canvas: a monitor
/// shows every mode on the same screen, whatever its number of lines.
fn programmed_scale(w: usize, h: usize) -> (usize, usize) {
    let want = (CANVAS_W as f64 / CANVAS_H as f64).ln();
    let off =
        |(sx, sy): (usize, usize)| (((w * sx) as f64 / (h * sy).max(1) as f64).ln() - want).abs();
    [(1, 1), (2, 1), (1, 2), (3, 1), (4, 1)]
        .into_iter()
        .min_by(|a, b| off(*a).total_cmp(&off(*b)))
        .unwrap_or((1, 1))
}

/// How often a `w` x `h` frame's columns and lines are repeated (`CANVAS_W` x `CANVAS_H` is the plain canvas; NTSC's is shorter).
fn shape_scale(w: usize, h: usize) -> (usize, usize) {
    let wide = w > CANVAS_W;
    let tall = h > CANVAS_H;
    (
        if tall && !wide { 2 } else { 1 },
        if wide && !tall { 2 } else { 1 },
    )
}

fn read_memory(m: &Amiga, address: u64, len: u32) -> Vec<u8> {
    (0..u64::from(len))
        .map(|o| m.peek8(((address + o) & 0xFF_FFFF) as u32))
        .collect()
}

fn write_memory(m: &mut Amiga, address: u64, bytes: &[u8]) -> u32 {
    let mut n = 0;
    for (o, b) in bytes.iter().enumerate() {
        if m.poke8(((address + o as u64) & 0xFF_FFFF) as u32, *b) {
            n += 1;
        }
    }
    n
}

#[cfg(feature = "debug")]
fn registers(m: &Amiga) -> RegisterSnapshot {
    let (d, a, sr, pc) = m.registers();
    let field = |name: String, value: u32, width_bits: u16| RegisterField {
        bank: "main".to_string(),
        name,
        value: u64::from(value),
        width_bits,
    };
    let mut registers = Vec::new();
    for (i, v) in d.iter().enumerate() {
        registers.push(field(format!("D{i}"), *v, 32));
    }
    for (i, v) in a.iter().enumerate() {
        registers.push(field(format!("A{i}"), *v, 32));
    }
    registers.push(field("SR".to_string(), u32::from(sr), 16));
    registers.push(field("PC".to_string(), pc, 32));
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers,
        flags: Vec::new(),
    }
}

/// The drive number the host names (0 = DF0) as a unit.
fn disk_unit(drive: u8) -> Result<usize, String> {
    if drive < 4 {
        Ok(usize::from(drive))
    } else {
        Err(format!("the Amiga has drives DF0 to DF3, not {drive}"))
    }
}

/// The bytes of an ADF. An `.adz` is an ADF compressed with gzip: it is found by its name or by the gzip signature, and unpacked
/// (never past one disk's size, so a hostile file cannot grow without end).
fn adf_bytes(name: Option<&str>, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let adz = name.is_some_and(|n| n.to_ascii_lowercase().ends_with(".adz"));
    if !adz && !bytes.starts_with(&[0x1F, 0x8B]) {
        return Ok(bytes);
    }
    let mut out = Vec::with_capacity(amiga::adf::ADF_SIZE);
    flate2::read::GzDecoder::new(bytes.as_slice())
        .take(amiga::adf::ADF_SIZE as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("the .adz disk image does not unpack: {e}"))?;
    if out.len() > amiga::adf::ADF_SIZE {
        return Err(format!(
            "the .adz disk image unpacks to more than one disk ({} bytes)",
            amiga::adf::ADF_SIZE
        ));
    }
    Ok(out)
}

fn unsupported(what: &str) -> String {
    format!("unsupported: {what} (not on the Amiga)")
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    let m = &mut record.machine;
    let cd32 = m.model() == amiga::Model::Cd32;
    match command {
        MachineCommand::GetClockHz => {
            Ok(MachineResponse::ClockHz(u64::from(m.clock_and_frame().0)))
        }
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(
            if m.clock_and_frame().0 == CLOCK_HZ as u32 {
                50
            } else {
                60
            },
        )),
        MachineCommand::GetKeyNames => record
            .typed
            .as_ref()
            .map(|t| MachineResponse::KeyNames(t.key_names()))
            .ok_or_else(|| "the CD32 has no keyboard".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => {
            let (hz, clocks) = m.clock_and_frame();
            Ok(MachineResponse::FrameRate(hz, clocks))
        }
        MachineCommand::Step => {
            let cycles = m.step();
            Ok(MachineResponse::Step(StepResult {
                cycles,
                pc: u64::from(m.pc()),
                halted: m.stopped().is_some(),
            }))
        }
        MachineCommand::IsHalted => Ok(MachineResponse::Halted(m.stopped().is_some())),
        MachineCommand::GetPc => Ok(MachineResponse::Pc(u64::from(m.pc()))),
        MachineCommand::SetPc { address } => {
            m.set_pc(address as u32);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Reset => {
            m.reset()?;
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
            let (width, height, rgb) = shown_frame(m);
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::DrainAudio => {
            // once a frame: the serial port's bytes go to the file
            let bytes = m.take_serial_out();
            if let (Some(path), false) = (&record.serial_out, bytes.is_empty()) {
                use std::io::Write;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut f| f.write_all(&bytes))
                    .map_err(|e| format!("serial_out {}: {e}", path.display()))?;
            }
            Ok(MachineResponse::AudioPcm {
                channels: 2,
                sample_rate: machine::AUDIO_SAMPLE_RATE,
                samples: m
                    .drain_audio()
                    .into_iter()
                    .map(|v| f32::from(v) / 32768.0)
                    .collect(),
            })
        }
        MachineCommand::KeyEvent { key, pressed } if cd32 => {
            if cd32::key(m, &key, pressed) {
                Ok(MachineResponse::Ack)
            } else {
                Err(format!("unknown key name \"{key}\" (see --list-keys)"))
            }
        }
        MachineCommand::KeyEvent { key, pressed } => {
            if let Some(&(_, port, bit)) = amiga::keycodes::JOYSTICK_KEYS
                .iter()
                .find(|(n, ..)| n.eq_ignore_ascii_case(&key))
            {
                let p = usize::from(port);
                record.joy[p] = if pressed {
                    record.joy[p] | bit
                } else {
                    record.joy[p] & !bit
                };
                m.joystick(port, amiga::JoyBits(record.joy[p]));
                Ok(MachineResponse::Ack)
            } else if let Some(typed) = &mut record.typed
                && typed.key(&key, pressed, &mut |code, down| m.key_event(code, down))
            {
                Ok(MachineResponse::Ack)
            } else if let Some(code) = amiga::keycodes::code(&key) {
                m.key_event(code, pressed);
                Ok(MachineResponse::Ack)
            } else {
                Err(format!("unknown key name \"{key}\" (see --list-keys)"))
            }
        }
        MachineCommand::MouseMotion { dx, dy } => {
            m.mouse_move(dx as i32, dy as i32);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            match button {
                HostMouseButton::Left => m.mouse_button(0, pressed),
                HostMouseButton::Right => m.mouse_button(1, pressed),
                HostMouseButton::Middle => m.mouse_button(2, pressed),
                HostMouseButton::Other(_) => {}
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AxisEvent { .. } => Err("this machine has no analogue axes".to_string()),
        MachineCommand::MouseWheel { .. }
        | MachineCommand::SetBorder { .. }
        | MachineCommand::SetPortWatches { .. } => Ok(MachineResponse::Ack),
        MachineCommand::TakePortHit => Ok(MachineResponse::PortHit(None)),
        MachineCommand::GetMediaSnapshot => Ok(MachineResponse::MediaSnapshot(MediaSnapshot {
            tape: None,
            disks: Vec::new(),
            cartridge: None,
        })),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(c) => handle_debug_command(record, c).map(MachineResponse::Debug),
        MachineCommand::RequestInterrupt => Err(unsupported("RequestInterrupt")),
        MachineCommand::WriteIo { .. } => {
            Err("unsupported: the 68000 has no I/O port space".to_string())
        }
        MachineCommand::SaveState => m
            .save_state()
            .map(MachineResponse::StateBlob)
            .map_err(|e| e.to_string()),
        MachineCommand::LoadState { bytes } => {
            m.load_state(&bytes).map_err(|e| e.to_string())?;
            // the adapter's record of held joystick directions follows the restored ports
            record.joy = [m.joystick_bits(0).0, m.joystick_bits(1).0];
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveSnapshot { .. } => Err(unsupported("snapshots")),
        MachineCommand::AttachMedia { .. }
        | MachineCommand::DetachMedia { .. }
        | MachineCommand::ExportDisk { .. }
        | MachineCommand::MarkDiskSaved { .. }
            if cd32 =>
        {
            Err("unsupported: the CD32 has no floppy drive (the CD is the option disc)".to_string())
        }
        MachineCommand::AttachMedia {
            slot: MediaSlot::Disk { drive },
            bytes,
            name,
            ..
        } => {
            let unit = disk_unit(drive)?;
            let bytes = adf_bytes(name.as_deref(), bytes)?;
            // media given before the first frame was in the drive at power-on (no disk change); later ones are a user swapping disks
            if m.frames() == 0 {
                m.insert_disk_loaded(unit, bytes)?;
            } else {
                m.insert_disk(unit, bytes)?;
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia {
            slot: MediaSlot::Disk { drive },
        } => {
            m.eject_disk(disk_unit(drive)?);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia { .. } | MachineCommand::DetachMedia { .. } => {
            Err("unsupported: the Amiga takes floppy disks (.adf) only".to_string())
        }
        MachineCommand::ExportDisk {
            drive,
            only_if_modified,
        } => {
            let unit = disk_unit(drive)?;
            Ok(MachineResponse::DiskImage(if only_if_modified {
                m.peek_dirty_disk(unit)
            } else {
                m.disk_image(unit)
            }))
        }
        MachineCommand::MarkDiskSaved { drive } => {
            m.mark_disk_saved(disk_unit(drive)?);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ExportTape { .. }
        | MachineCommand::Freeze
        | MachineCommand::ExportCartridge
        | MachineCommand::ExportPrinter => Err(
            "unsupported: the Amiga has no tape, freezer, cartridge or printer here".to_string(),
        ),
    }
}

#[cfg(feature = "debug")]
fn handle_debug_command(
    record: &mut InstanceRecord,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    match command {
        #[cfg(feature = "debug")]
        DebugCommand::Layers => Ok(DebugResponse::Names(
            amiga::LAYERS.iter().map(ToString::to_string).collect(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::HideLayers { hidden } => {
            record
                .machine
                .hide_layers(adapter_api::layer_bits(&amiga::LAYERS, &hidden)?);
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::SetWriteLog { chips } => {
            record
                .machine
                .write_log_mut()
                .enable(&amiga::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            amiga::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        #[cfg(not(feature = "debug"))]
        DebugCommand::SetWriteLog { .. }
        | DebugCommand::TakeWriteLog
        | DebugCommand::Layers
        | DebugCommand::HideLayers { .. }
        | DebugCommand::WriteLogChips => Err("no write log or layers in this build".to_string()),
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
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(registers(&record.machine))),
        DebugCommand::SetRegister { name, value } => {
            if name.eq_ignore_ascii_case("pc") {
                record.machine.set_pc(value as u32);
                Ok(DebugResponse::Ack)
            } else {
                Err(format!("register {name} cannot be set yet (only PC)"))
            }
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "main".to_string(),
                addr_width_bits: 24,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(read_memory(
            &record.machine,
            address,
            len,
        ))),
        DebugCommand::WriteMemory { address, bytes, .. } => {
            write_memory(&mut record.machine, address, &bytes);
            Ok(DebugResponse::Ack)
        }
        // No 68000 disassembler is linked into the adapter yet: the words are shown as data.
        DebugCommand::GetDisassembly { start, lines } => {
            let mut cursor = start.unwrap_or_else(|| u64::from(record.machine.pc()));
            let mut out = Vec::with_capacity(lines as usize);
            for _ in 0..lines {
                let bytes = read_memory(&record.machine, cursor, 2);
                let text = format!("dc.w ${:02X}{:02X}", bytes[0], bytes[1]);
                out.push(DisassemblyLine {
                    address: cursor,
                    bytes,
                    text,
                });
                cursor += 2;
            }
            Ok(DebugResponse::Disassembly(out))
        }
        DebugCommand::GetMediaSnapshot => Ok(DebugResponse::MediaSnapshot(MediaSnapshot {
            tape: None,
            disks: Vec::new(),
            cartridge: None,
        })),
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
        DebugCommand::OnCpu { cpu, command } => {
            if cpu == "main" {
                handle_debug_command(record, *command)
            } else {
                Err(format!(
                    "unknown cpu \"{cpu}\" (this machine has only \"main\")"
                ))
            }
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata_for(
            record.machine.region(),
            Kind::of(record.machine.model()),
        ))),
    }
}

fn adapter_list_profiles(_req: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: Kind::ALL.map(profile_for).to_vec(),
        })
    })
}

fn adapter_create_instance(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || create_machine(req, true))
}

fn adapter_destroy_instance(i: MachineInstanceHandle) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        let mut st = state()
            .lock()
            .map_err(|_| "adapter state mutex poisoned".to_string())?;
        if st.instances.remove(&i).is_some() {
            Ok(())
        } else {
            Err(format!("unknown machine instance handle {i}"))
        }
    })
}

fn adapter_instance_call(
    i: MachineInstanceHandle,
    req: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || {
        let mut st = state()
            .lock()
            .map_err(|_| "adapter state mutex poisoned".to_string())?;
        let record = st
            .instances
            .get_mut(&i)
            .ok_or_else(|| format!("unknown machine instance handle {i}"))?;
        let response = handle_machine_command(record, req.command)?;
        Ok(MachineInstanceCallResponse { response })
    })
}

fn adapter_step(i: MachineInstanceHandle) -> u32 {
    if adapter_api::guard::has_crashed() {
        return 4;
    }
    adapter_api::guard::guarded("step", 4, || {
        let Ok(mut st) = state().lock() else { return 0 };
        // A stopped machine still advances the host's clock by a little so a paused or stalled run is not a busy loop.
        st.instances.get_mut(&i).map_or(0, |r| {
            r.machine
                .step()
                .max(if r.machine.stopped().is_some() { 4 } else { 0 })
        })
    })
}

fn adapter_halted(i: MachineInstanceHandle) -> bool {
    if adapter_api::guard::has_crashed() {
        return true;
    }
    adapter_api::guard::guarded("halted", true, || {
        let Ok(st) = state().lock() else { return true };
        st.instances
            .get(&i)
            .is_none_or(|r| r.machine.stopped().is_some())
    })
}

fn adapter_pc(i: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc", 0, || {
        let Ok(st) = state().lock() else { return 0 };
        st.instances
            .get(&i)
            .map_or(0, |r| u64::from(r.machine.pc()))
    })
}

/// A copy for run-ahead. It owns no file: `serial_out` and the save memory's stay with the original.
fn adapter_clone_instance(
    instance: MachineInstanceHandle,
) -> Option<Result<MachineInstanceHandle, String>> {
    let mut state = state().lock().ok()?;
    let record = state.instances.get(&instance)?;
    let copy = InstanceRecord {
        machine: record.machine.clone(),
        joy: record.joy,
        serial_out: None,
        typed: None,
        backup: None,
        paused: record.paused,
        breakpoints: record.breakpoints.clone(),
    };
    let handle = state.next_instance;
    state.next_instance += 1;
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
    use adapter_api::BinaryBlob;
    use amiga::machine::{CANVAS_H, CANVAS_W};

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(bytes).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn an_adz_unpacks_to_the_adf_it_holds() {
        let adf: Vec<u8> = (0..amiga::adf::ADF_SIZE).map(|i| (i % 251) as u8).collect();
        let packed = gzip(&adf);
        assert!(packed.len() < adf.len());
        assert_eq!(adf_bytes(Some("game.adz"), packed.clone()).unwrap(), adf);
        // the signature finds it too, whatever the name
        assert_eq!(adf_bytes(Some("game.adf"), packed).unwrap(), adf);
        // a plain ADF passes through untouched
        assert_eq!(adf_bytes(Some("game.adf"), adf.clone()).unwrap(), adf);
    }

    #[test]
    fn a_bad_or_oversized_adz_is_refused_in_words() {
        let e = adf_bytes(Some("x.adz"), vec![0x1F, 0x8B, 8, 0, 1, 2, 3]).unwrap_err();
        assert!(e.contains("does not unpack"), "{e}");
        let big = gzip(&vec![0u8; amiga::adf::ADF_SIZE + 1]);
        let e = adf_bytes(Some("x.adz"), big).unwrap_err();
        assert!(e.contains("more than one disk"), "{e}");
    }

    fn rom(len: usize) -> BinaryBlob {
        // A ROM whose reset vectors point at a loop: initial SSP $1000, initial PC $FC0008, `bra.s *` there.
        let mut b = vec![0u8; len];
        b[0..4].copy_from_slice(&0x1000u32.to_be_bytes());
        b[4..8].copy_from_slice(&0x00FC_0008u32.to_be_bytes());
        b[8..10].copy_from_slice(&0x60FEu16.to_be_bytes());
        BinaryBlob {
            key: "rom_kickstart".to_string(),
            bytes: b,
        }
    }

    fn request(options: Vec<NamedValue>) -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: AMIGA_500.to_string(),
            region: None,
            roms: vec![rom(262_144)],
            options,
        }
    }

    fn opt(key: &str, v: u64) -> NamedValue {
        NamedValue {
            key: key.to_string(),
            value: DebugValue::U64(v),
        }
    }

    fn call(i: MachineInstanceHandle, command: MachineCommand) -> MachineResponse {
        adapter_instance_call(i, MachineInstanceCallRequest { command })
            .expect("call")
            .response
    }

    #[test]
    fn the_a1200_profile_names_aga_and_defaults_to_2_mib_of_chip_ram() {
        let p = profile_for(Kind::A1200);
        assert_eq!(p.machine_id, "amiga-1200");
        let chip = p.options.iter().find(|o| o.key == "chip_ram").unwrap();
        assert_eq!(chip.default, Some(DebugValue::U64(2048)));
        assert!(matches!(
            chip.kind,
            MachineOptionKind::Int {
                max: Some(2048),
                ..
            }
        ));
        assert_eq!(
            Kind::from_id("AMIGA-1200"),
            Some(Kind::A1200),
            "ids compare without case"
        );
        assert_eq!(
            metadata_for(Region::Pal, Kind::A1200).machine_id,
            "amiga-1200"
        );
    }

    #[test]
    fn the_plus_profile_allows_1_mib_of_chip_ram_and_the_plain_one_does_not() {
        let chip = |p: &MachineProfile| {
            p.options
                .iter()
                .find(|o| o.key == "chip_ram")
                .map(|o| (o.kind.clone(), o.default.clone()))
                .unwrap()
        };
        let (kind, def) = chip(&profile_for(Kind::A500Plus));
        assert_eq!(profile_for(Kind::A500Plus).machine_id, "amiga-500plus");
        assert_eq!(def, Some(DebugValue::U64(1024)));
        assert!(matches!(
            kind,
            MachineOptionKind::Int {
                max: Some(1024),
                ..
            }
        ));
        let (kind, _) = chip(&profile_for(Kind::A500));
        assert!(matches!(
            kind,
            MachineOptionKind::Int { max: Some(512), .. }
        ));
    }

    #[test]
    fn profile_lists_amiga_500_with_stock_defaults() {
        let p = profile();
        assert_eq!(p.machine_id, "amiga-500");
        assert_eq!(p.cpu_family, CpuFamily::M68k);
        let default = |k: &str| {
            p.options
                .iter()
                .find(|o| o.key == k)
                .and_then(|o| o.default.clone())
        };
        assert_eq!(default("chip_ram"), Some(DebugValue::U64(512)));
        assert_eq!(default("slow_ram"), Some(DebugValue::U64(1024)));
        assert_eq!(default("fast_ram"), Some(DebugValue::U64(1024)));
        assert!(
            p.options
                .iter()
                .any(|o| o.key == "rom_kickstart" && o.required)
        );
    }

    #[test]
    fn create_refuses_unknown_kickstart_with_its_hash() {
        // A 256 KiB image that is not a known Kickstart still runs (a probe ROM); the hash is reported when the configuration is refused.
        let mut req = request(vec![opt("slow_ram", 100)]);
        req.roms = vec![rom(262_144)];
        let err = adapter_create_instance(req).unwrap_err();
        assert!(err.contains("slow_kib 100"), "{err}");
        assert!(err.contains("Kickstart SHA-1"), "{err}");
        let mut req = request(Vec::new());
        req.roms = vec![BinaryBlob {
            key: "rom_kickstart".to_string(),
            bytes: vec![0; 1000],
        }];
        assert!(
            adapter_create_instance(req)
                .unwrap_err()
                .contains("1000 bytes")
        );
    }

    #[test]
    fn memory_options_reach_the_machine() {
        let r = create_machine(
            request(vec![opt("slow_ram", 512), opt("fast_ram", 0)]),
            false,
        )
        .expect("create");
        // $C00000 is slow RAM: 512 KiB present, so $C7FFFF is writable and $C80000 is not.
        let MachineResponse::BytesWritten(n) = call(
            r.instance,
            MachineCommand::WriteMemory {
                address: 0xC7_FFFF,
                bytes: vec![0x5A],
                space: None,
            },
        ) else {
            panic!("expected BytesWritten");
        };
        assert_eq!(n, 1);
        let MachineResponse::BytesWritten(n) = call(
            r.instance,
            MachineCommand::WriteMemory {
                address: 0xC8_0000,
                bytes: vec![0x5A],
                space: None,
            },
        ) else {
            panic!("expected BytesWritten");
        };
        assert_eq!(n, 0);
        adapter_destroy_instance(r.instance).expect("destroy");
    }

    #[test]
    fn reset_restores_the_overlay() {
        let r = create_machine(request(Vec::new()), false).expect("create");
        // After reset the ROM is overlaid at $0: its first long word is the initial SSP.
        let rom_at_zero = |i| {
            let MachineResponse::Memory(m) = call(
                i,
                MachineCommand::ReadMemory {
                    address: 0,
                    len: 4,
                    space: None,
                },
            ) else {
                panic!("memory")
            };
            m
        };
        let before = rom_at_zero(r.instance);
        call(
            r.instance,
            MachineCommand::WriteMemory {
                address: 0x100,
                bytes: vec![1, 2, 3, 4],
                space: None,
            },
        );
        for _ in 0..50 {
            call(r.instance, MachineCommand::Step);
        }
        call(r.instance, MachineCommand::Reset);
        assert_eq!(rom_at_zero(r.instance), before);
        let MachineResponse::Memory(m) = call(
            r.instance,
            MachineCommand::ReadMemory {
                address: 0x100,
                len: 4,
                space: None,
            },
        ) else {
            panic!("memory")
        };
        assert_eq!(m, vec![0, 0, 0, 0], "reset clears chip RAM");
        adapter_destroy_instance(r.instance).expect("destroy");
    }

    #[test]
    fn an_adf_of_the_wrong_size_names_its_size_in_the_error() {
        let r = create_machine(request(vec![]), false).expect("create");
        let Err(err) = adapter_instance_call(
            r.instance,
            MachineInstanceCallRequest {
                command: MachineCommand::AttachMedia {
                    slot: MediaSlot::Disk { drive: 0 },
                    kind: MediaKind::Disk,
                    name: Some("disk.adf".to_string()),
                    bytes: vec![0; 819_200],
                    options: Vec::new(),
                },
            },
        ) else {
            panic!("a short image was accepted");
        };
        assert!(err.contains("819200") && err.contains("901120"), "{err}");
    }

    #[test]
    fn a_copied_instance_runs_as_the_original_does() {
        let r = create_machine(request(vec![]), false).expect("create");
        let run = |i| {
            for _ in 0..20_000 {
                adapter_step(i);
            }
        };
        let state = |i| match call(i, MachineCommand::SaveState) {
            MachineResponse::StateBlob(blob) => blob,
            other => panic!("{other:?}"),
        };
        run(r.instance);
        let copy = ADAPTER
            .clone_instance(r.instance)
            .expect("the adapter copies")
            .expect("copy");
        assert_ne!(copy, r.instance);
        assert_eq!(state(copy), state(r.instance), "at the copy");
        run(r.instance);
        run(copy);
        assert_eq!(state(copy), state(r.instance), "after running both");
        adapter_destroy_instance(copy).expect("destroy the copy");
        adapter_destroy_instance(r.instance).expect("destroy");
    }

    #[test]
    fn a_super_hires_or_interlaced_frame_keeps_the_canvas_shape() {
        assert_eq!(programmed_scale(736, 496), (2, 1), "640x480 super-hires");
        assert_eq!(programmed_scale(368, 496), (3, 1), "the same in hires");
        assert_eq!(programmed_scale(928, 315), (1, 1), "800x300");
        assert_eq!(shape_scale(720, 287), (1, 1));
        assert_eq!(shape_scale(1440, 287), (1, 2));
        assert_eq!(shape_scale(720, 574), (2, 1));
        assert_eq!(shape_scale(1440, 574), (1, 1));
        assert_eq!(shape_scale(720, 242), (1, 1), "NTSC");
    }

    #[test]
    fn frame_has_the_canvas_size() {
        let r = create_machine(request(Vec::new()), false).expect("create");
        let MachineResponse::Frame { width, height, rgb } =
            call(r.instance, MachineCommand::RenderFrame)
        else {
            panic!("frame")
        };
        assert_eq!((width as usize, height as usize), (CANVAS_W, CANVAS_H));
        assert_eq!(rgb.len(), CANVAS_W * CANVAS_H * 3);
        adapter_destroy_instance(r.instance).expect("destroy");
    }

    #[test]
    fn keys_reach_the_machine_and_an_unknown_name_is_refused() {
        let r = create_machine(request(vec![]), false).expect("create");
        // a joystick key and a keyboard key are accepted
        for key in ["Joy1Fire1", "KeyA", "Escape", "ArrowUp"] {
            call(
                r.instance,
                MachineCommand::KeyEvent {
                    key: key.to_string(),
                    pressed: true,
                },
            );
        }
        let Err(err) = adapter_instance_call(
            r.instance,
            MachineInstanceCallRequest {
                command: MachineCommand::KeyEvent {
                    key: "Klingon".to_string(),
                    pressed: true,
                },
            },
        ) else {
            panic!("an unknown key was accepted");
        };
        assert!(err.contains("Klingon"), "{err}");
        let names: Vec<String> = key_names().into_iter().map(|k| k.name).collect();
        assert!(names.iter().any(|n| n == "KeyA") && names.iter().any(|n| n == "Joy2Fire2"));
    }

    #[test]
    fn a_state_saved_through_the_adapter_loads_back_and_a_bad_one_is_refused_by_name() {
        let r = create_machine(request(vec![]), false).expect("create");
        let MachineResponse::StateBlob(blob) = call(r.instance, MachineCommand::SaveState) else {
            panic!("no state");
        };
        call(
            r.instance,
            MachineCommand::LoadState {
                bytes: blob.clone(),
            },
        );
        let mut bad = blob;
        let n = bad.len() - 1;
        bad[n] ^= 1;
        let Err(err) = adapter_instance_call(
            r.instance,
            MachineInstanceCallRequest {
                command: MachineCommand::LoadState { bytes: bad },
            },
        ) else {
            panic!("a damaged state was accepted");
        };
        assert!(err.contains("CRC"), "{err}");
    }

    #[test]
    fn execution_mode_fast_is_accepted_and_a_state_refuses_the_other_mode() {
        let fast = NamedValue {
            key: "execution_mode".to_string(),
            value: DebugValue::Text("fast".to_string()),
        };
        let a = create_machine(request(vec![]), false).expect("create");
        let MachineResponse::StateBlob(blob) = call(a.instance, MachineCommand::SaveState) else {
            panic!("no state");
        };
        let f = create_machine(request(vec![fast]), false).expect("create fast");
        let Err(err) = adapter_instance_call(
            f.instance,
            MachineInstanceCallRequest {
                command: MachineCommand::LoadState { bytes: blob },
            },
        ) else {
            panic!("a state of the other mode was accepted");
        };
        assert!(err.contains("execution mode"), "{err}");
    }

    #[test]
    fn region_ntsc_changes_the_frame_rate_and_the_canvas() {
        let mut req = request(vec![]);
        req.region = Some("ntsc".to_string());
        let r = create_machine(req, false).expect("create");
        assert_eq!(r.metadata.frame_rate, (7_159_090, 119_664));
        let MachineResponse::Frame { width, height, .. } =
            call(r.instance, MachineCommand::RenderFrame)
        else {
            panic!("no frame");
        };
        assert_eq!((width, height), (720, 242));
        let mut req = request(vec![]);
        req.region = Some("secam".to_string());
        assert!(create_machine(req, false).unwrap_err().contains("secam"));
    }

    fn cd32_request(options: Vec<NamedValue>) -> MachineCreateRequest {
        let mut ext = rom(524_288);
        ext.key = "rom_extended".to_string();
        MachineCreateRequest {
            machine_id: AMIGA_CD32.to_string(),
            region: None,
            roms: vec![rom(524_288), ext],
            options: [("backup_ram", "none")]
                .map(|(k, v)| text(k, v))
                .into_iter()
                .chain(options)
                .collect(),
        }
    }

    fn text(key: &str, v: &str) -> NamedValue {
        NamedValue {
            key: key.to_string(),
            value: DebugValue::Text(v.to_string()),
        }
    }

    #[test]
    fn the_cd32_takes_a_disc_and_pads_and_no_floppy_or_memory_options() {
        let p = profile_for(Kind::Cd32);
        assert_eq!(p.machine_id, AMIGA_CD32);
        assert_eq!(
            p.media_kinds,
            [adapter_api::MediaKind::Other("disc-path".to_string())]
        );
        let keys: Vec<&str> = p.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "disc",
                "rom_kickstart",
                "rom_extended",
                "cd_speed",
                "backup_ram",
                "execution_mode"
            ]
        );
        assert_eq!(p.key_names.len(), 22);

        let r = create_machine(cd32_request(vec![]), false).expect("create");
        let ask =
            |command| adapter_instance_call(r.instance, MachineInstanceCallRequest { command });
        for pressed in [true, false] {
            for key in ["Joy1Red", "joy2play", "Joy1Up"] {
                assert!(
                    ask(MachineCommand::KeyEvent {
                        key: key.to_string(),
                        pressed
                    })
                    .is_ok(),
                    "{key}"
                );
            }
        }
        for key in ["Joy1Fire1", "KeyA", "Joy3Red"] {
            assert!(
                ask(MachineCommand::KeyEvent {
                    key: key.to_string(),
                    pressed: true
                })
                .is_err(),
                "{key}"
            );
        }
        let floppy = MachineCommand::ExportDisk {
            drive: 0,
            only_if_modified: false,
        };
        assert!(ask(floppy).err().unwrap().contains("no floppy drive"));
    }

    #[test]
    fn a_wrong_cd32_option_is_refused_in_words() {
        for (options, want) in [
            (vec![opt("chip_ram", 1024)], "2 MiB of chip RAM"),
            (vec![text("cd_speed", "quad")], "drive or double"),
            (vec![text("disc", "no/such.cue")], "no/such.cue"),
        ] {
            let e = create_machine(cd32_request(options), false).err().unwrap();
            assert!(e.contains(want), "{e}");
        }
        let mut lone = cd32_request(vec![]);
        lone.roms.pop();
        assert!(
            create_machine(lone, false)
                .err()
                .unwrap()
                .contains("rom_extended")
        );
    }

    #[test]
    fn every_amiga_declares_the_stereo_sound_it_drains() {
        for kind in [Kind::A500, Kind::A500Plus, Kind::A1200, Kind::Cd32] {
            for region in [Region::Pal, Region::Ntsc] {
                let m = metadata_for(region, kind);
                assert_eq!(
                    (m.audio_channels, m.audio_sample_rate),
                    (2, machine::AUDIO_SAMPLE_RATE),
                    "{}",
                    kind.id()
                );
            }
        }
    }
}
