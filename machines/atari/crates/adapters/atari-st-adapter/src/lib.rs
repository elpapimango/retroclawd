//! The `atari-st` machine adapter: profile, options and commands over the `atari-st` machine crate. It is linked into
//! the program and answers the host through `adapter_api::MachineAdapter`: an instance registry behind a mutex, every
//! entry point wrapped by `adapter_api::guard`, and the plain fast path for `step`/`halted`/`pc`. The machine crate
//! forbids `unsafe`.
//!
//! Files: the PC trace (`trace_file`) and the stop report (`diag_file`, else stderr) are written here, so the
//! machine crate does no I/O.

#![cfg_attr(not(feature = "debug"), allow(unused_mut))]

mod charset;
mod keytables;
mod virtualkeys;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, DebugCommand, DebugResponse};
use adapter_api::{
    BinaryBlob, CartridgeStatus, CpuFamily, CpuInfo, DebugValue, DiskStatus, ExecutionMode,
    FnAdapter, HostMouseButton, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineInstanceHandle, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSlot,
    MediaSnapshot, REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
#[cfg(feature = "debug")]
use adapter_api::{ChipSnapshot, DisassemblyLine, NamedValue, RegisterField, RegisterSnapshot};
use atari_st::serial::{FileSink, FileSource, LinePeer, MIDI_FRAME_CYCLES};
use atari_st::{Accuracy, AtariSt, Chipset, Config, Monitor, RamSize, Region};
use machine::Machine;

const MACHINE_ID: &str = "atari-st";
const ADAPTER_ID: &str = "retroclawd.atari-st.machine";
const ADAPTER_VERSION: &str = build_info::version_tag!();
const RAM_CHOICES: [&str; 6] = ["256k", "512k", "1m", "2m", "2.5m", "4m"];
const DEFAULT_TRACE_LIMIT: u64 = 100_000;
/// I/O accesses the `io_trace_file` records.
const IO_LOG_LIMIT: u32 = 100_000;

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: AtariSt,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    region: String,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    model: String,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    breakpoints: Vec<u64>,
    trace_file: Option<PathBuf>,
    trace_written: bool,
    io_trace_file: Option<PathBuf>,
    io_trace_written: bool,
    diag_file: Option<PathBuf>,
    /// The host's joystick switches per ST port (bit 7 fire, bits 0-3 the stick).
    joy: [u8; 2],
    /// What each drive's image was loaded as, so it is exported in the same format.
    disk_formats: [DiskFormat; 2],
    /// The keys named after characters, from the ROM's tables (none without them).
    keyboard: virtualkeys::Keyboard,
    /// The answer to `GetKeyNames`, when the ROM has tables.
    typed_keys: Option<Vec<MachineKeyInfo>>,
}

/// The file format an image came in (`.st` raw sectors, `.msa` run-length encoded tracks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DiskFormat {
    #[default]
    St,
    Msa,
}

impl DiskFormat {
    /// By the effective file name's extension; with no name, by the `.msa` ID word.
    fn detect(name: Option<&str>, bytes: &[u8]) -> DiskFormat {
        let by_name = name
            .and_then(|n| n.rsplit_once('.'))
            .map(|(_, e)| e.to_ascii_lowercase());
        match by_name.as_deref() {
            Some("msa") => DiskFormat::Msa,
            Some(_) => DiskFormat::St,
            None if bytes.starts_with(&[0x0E, 0x0F]) => DiskFormat::Msa,
            None => DiskFormat::St,
        }
    }

    fn parse(self, bytes: &[u8]) -> Result<atari_st::st_floppy::Image, String> {
        match self {
            DiskFormat::St => atari_st::st_floppy::Image::parse(bytes).map_err(|e| e.to_string()),
            DiskFormat::Msa => atari_st::st_floppy::msa::parse(bytes).map_err(|e| e.to_string()),
        }
    }

    fn encode(self, image: &atari_st::st_floppy::Image) -> Vec<u8> {
        match self {
            DiskFormat::St => image.to_bytes(),
            DiskFormat::Msa => atari_st::st_floppy::msa::write(image),
        }
    }
}

impl InstanceRecord {
    /// Writes what is due after a step: the stop report once, the trace once it is complete or the machine stopped.
    fn after_step(&mut self) {
        if let Some(report) = self.machine.take_stop_report() {
            match &self.diag_file {
                Some(path) => {
                    if let Err(e) = std::fs::write(path, &report) {
                        eprintln!("atari-st: cannot write {}: {e}", path.display());
                    }
                }
                None => eprint!("atari-st: {report}"),
            }
        }
        if !self.trace_written && (self.machine.trace_full() || self.machine.halted()) {
            self.write_trace();
        }
        if !self.io_trace_written && self.machine.halted() {
            self.write_io_trace();
        }
    }

    fn write_io_trace(&mut self) {
        let Some(path) = &self.io_trace_file else {
            return;
        };
        self.io_trace_written = true;
        let text: String = self
            .machine
            .io_log()
            .iter()
            .map(|a| {
                a.hatari_line()
                    + "
"
            })
            .collect();
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("atari-st: cannot write {}: {e}", path.display());
        }
    }

    fn write_trace(&mut self) {
        let Some(path) = &self.trace_file else { return };
        self.trace_written = true;
        let text: String = self
            .machine
            .trace()
            .iter()
            .map(|pc| format!("{pc:06X}\n"))
            .collect();
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("atari-st: cannot write {}: {e}", path.display());
        }
    }
}

impl Drop for InstanceRecord {
    fn drop(&mut self) {
        if !self.trace_written {
            self.write_trace();
        }
        if !self.io_trace_written {
            self.write_io_trace();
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

fn text_choices(choices: &[&str]) -> MachineOptionKind {
    MachineOptionKind::Enum {
        choices: choices.iter().map(|c| c.to_string()).collect(),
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
        kind,
        default,
        required: false,
        description: description.to_string(),
    }
}

/// The profile of the ST, STF and STFM (the machine id every test and the first adapter version knew).
#[cfg(test)]
fn machine_profile() -> MachineProfile {
    machine_profile_for(Chipset::St)
}

fn machine_profile_for(chipset: Chipset) -> MachineProfile {
    let text = |s: &str| Some(DebugValue::Text(s.to_string()));
    let (display_name, rom_text) = match chipset {
        Chipset::St => (
            "Atari ST / STF / STFM",
            "192 KB TOS image (EmuTOS 1.4 etos192*.img via --firmware auto, or your own TOS 1.0x)",
        ),
        Chipset::MegaSt => (
            "Atari Mega ST",
            "192 KB TOS image (EmuTOS 1.4 etos192*.img via --firmware auto, or your own TOS 1.02 or 1.04)",
        ),
        Chipset::Ste => (
            "Atari STE",
            "256 KB TOS image at $E00000 (EmuTOS 1.4 etos256*.img via --firmware auto, or your own TOS 1.62 or 2.0x)",
        ),
    };
    MachineProfile {
        machine_id: chipset.id().to_string(),
        display_name: display_name.to_string(),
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
        media_kinds: vec![MediaKind::Disk, MediaKind::Cartridge, MediaKind::Program],
        options: vec![
            MachineOptionInfo {
                required: true,
                ..option(
                    "rom",
                    MachineOptionKind::File,
                    None,
                    rom_text,
                )
            },
            option("ram", text_choices(&RAM_CHOICES), text("1m"), "RAM fitted"),
            option(
                "country",
                text_choices(&COUNTRIES),
                None,
                "Which country's EmuTOS `--firmware auto` fetches, and so which keyboard the machine has (a keymap may name it)",
            ),
            option(
                "monitor",
                text_choices(&["color", "mono"]),
                text("color"),
                "Monitor: color, or mono (501 lines of 224 clocks, 640x400 one plane)",
            ),
            option(
                "model",
                text_choices(&["st", "stf", "stfm"]),
                text("stfm"),
                "Model (metadata; the models differ only in drives and the TV modulator)",
            ),
            ExecutionMode::option_defaulting(
ExecutionMode::Fast,
                "Emulation granularity: fast (default) batches whole instructions, accurate follows every bus cycle",
            ),
            option(
                "borders",
                text_choices(&["off", "on"]),
                text("off"),
                "Draw the picture with its borders (832x552; needs execution_mode = accurate)",
            ),
            #[cfg(feature = "debug")]
            option(
                "trace_file",
                MachineOptionKind::Text,
                None,
                "Write the PC of every instruction to this file",
            ),
            #[cfg(feature = "debug")]
            option(
                "watch",
                MachineOptionKind::Text,
                None,
                "Stop the machine at the first access to a watched range: comma separated ADDR or ADDR-ADDR (inclusive, $hex, 0xhex or decimal), each with an optional :r, :w or :rw (default), at most 16, e.g. $1000-$10FF:w,$400",
            ),
            option(
                "drives",
                MachineOptionKind::Int {
                    min: Some(1),
                    max: Some(2),
                },
                Some(DebugValue::U64(2)),
                "Floppy drives fitted (A, and B with 2)",
            ),
            option(
                "write_protect",
                MachineOptionKind::Bool,
                Some(DebugValue::Bool(false)),
                "Write-protect the floppy disks: the guest cannot change them (the controller sees the write-protect line)",
            ),
            #[cfg(feature = "debug")]
            option(
                "trace_limit",
                MachineOptionKind::Int {
                    min: Some(1),
                    max: Some(10_000_000),
                },
                Some(DebugValue::U64(DEFAULT_TRACE_LIMIT)),
                "Instructions the trace file records",
            ),
            #[cfg(feature = "debug")]
            option(
                "io_trace_file",
                MachineOptionKind::Text,
                None,
                "Write every I/O register access to this file, in the format of Hatari's --trace io_all",
            ),
            #[cfg(feature = "debug")]
            option(
                "diag_file",
                MachineOptionKind::Text,
                None,
                "Write the diagnostic report of a stop at an unemulated device here (default: stderr)",
            ),
            option(
                "serial_out",
                MachineOptionKind::Text,
                None,
                "Write the characters the guest sends on the RS-232 port to this new file",
            ),
            option(
                "serial_in",
                MachineOptionKind::Text,
                None,
                "Send the bytes of this file (up to 16 MiB) to the guest on the RS-232 port",
            ),
            option(
                "serial_loopback",
                MachineOptionKind::Bool,
                Some(DebugValue::Bool(false)),
                "Connect the RS-232 transmit line to its receive line",
            ),
            option(
                "midi_out",
                MachineOptionKind::Text,
                None,
                "Write the bytes the guest sends to the MIDI OUT port to this new file",
            ),
            option(
                "midi_in",
                MachineOptionKind::Text,
                None,
                "Send the bytes of this file (up to 16 MiB) to the guest on the MIDI IN port",
            ),
            option(
                "midi_loopback",
                MachineOptionKind::Bool,
                Some(DebugValue::Bool(false)),
                "Connect MIDI OUT to MIDI IN",
            ),
            option(
                "centronics_out",
                MachineOptionKind::Text,
                None,
                "Connect a Centronics printer that writes to this new file (without it the printer is off line: BUSY stays set)",
            ),
            option(
                "overwrite_outputs",
                MachineOptionKind::Bool,
                Some(DebugValue::Bool(false)),
                "Let serial_out, midi_out and centronics_out replace a file that already exists (otherwise that is an error)",
            ),
        ]
        .into_iter()
        .chain((0..8).map(|n| {
            option(
                &format!("acsi{n}"),
                MachineOptionKind::File,
                None,
                &format!(
                    "A raw hard disk image (a whole number of 512-byte blocks, at most 512 MiB) behind ACSI target {n}: with an AHDI partition, EmuTOS sees it as a drive. The guest's writes change the copy in memory only."
                ),
            )
        }))
        .chain(
            chipset
                .has_rtc()
                .then(|| {
                    [
                        option(
                            "rtc_time",
                            MachineOptionKind::Text,
                            text("1980-01-01 00:00:00"),
                            "The real-time clock's time at power-on, YYYY-MM-DD HH:MM:SS (1980 to 2079); the clock counts machine time from it",
                        ),
                        option(
                            "rtc_mode",
                            text_choices(&["running", "stopped"]),
                            text("running"),
                            "running: the clock counts machine time from rtc_time; stopped: it stands still there",
                        ),
                    ]
                })
                .into_iter()
                .flatten(),
        )
        .collect(),
        key_names: key_names(chipset),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "MC68000".to_string(),
            family: CpuFamily::M68k,
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The countries with an EmuTOS image.
const COUNTRIES: [&str; 19] = [
    "us", "uk", "de", "fr", "es", "it", "se", "fi", "sg", "no", "nl", "ca", "cz", "gr", "hu", "pl",
    "ro", "ru", "tr",
];

/// Host joystick names: `Joy1*` is the ST's joystick port (port 1), `Joy2*` the mouse port (port 0); the bit is the
/// IKBD's (`ikbd::Ikbd::joystick`).
const JOYSTICK_KEYS: [(&str, u8, u8); 10] = [
    ("Joy1Up", 1, 0x01),
    ("Joy1Down", 1, 0x02),
    ("Joy1Left", 1, 0x04),
    ("Joy1Right", 1, 0x08),
    ("Joy1Fire1", 1, 0x80),
    ("Joy2Up", 0, 0x01),
    ("Joy2Down", 0, 0x02),
    ("Joy2Left", 0, 0x04),
    ("Joy2Right", 0, 0x08),
    ("Joy2Fire1", 0, 0x80),
];

/// The characters the unshifted keys type, from the keytops in the IKBD document's Appendix A (letters and digits
/// need none).
const KEY_CHARS: &[(&str, &str)] = &[
    ("Minus", "-"),
    ("Equal", "="),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Backquote", "`"),
    ("Backslash", "\\"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
    ("Space", " "),
];

/// The STE's enhanced-port pad key names: `Joy1PadUp` ... `Joy2PadPause` (`Joy1Pad*` is pad 1, `Joy2Pad*` pad 2).
fn pad_key(name: &str) -> Option<(usize, atari_st::ste::PadButton)> {
    let rest = name
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("joy1") || p.eq_ignore_ascii_case("joy2"))?;
    let pad = usize::from(rest.as_bytes()[3] == b'2');
    let suffix = name
        .get(4..)?
        .strip_prefix("Pad")
        .or_else(|| name.get(4..)?.strip_prefix("pad"))?;
    atari_st::ste::PadButton::ALL
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(suffix))
        .map(|&(_, b)| (pad, b))
}

fn key_names(chipset: Chipset) -> Vec<MachineKeyInfo> {
    let mut keys: Vec<MachineKeyInfo> = atari_st::ikbd::SCANCODES
        .iter()
        .map(|(name, _)| MachineKeyInfo::new(name))
        .chain(
            JOYSTICK_KEYS
                .iter()
                .map(|(name, ..)| MachineKeyInfo::new(name)),
        )
        .collect();
    if chipset == Chipset::Ste {
        for pad in [1, 2] {
            for (suffix, _) in atari_st::ste::PadButton::ALL {
                keys.push(MachineKeyInfo::new(&format!("Joy{pad}Pad{suffix}")));
            }
        }
    }
    let missing = adapter_api::set_key_chars(&mut keys, KEY_CHARS);
    debug_assert!(missing.is_empty(), "{missing:?}");
    keys
}

fn blob<'a>(roms: &'a [BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|blob| blob.key.eq_ignore_ascii_case(key))
        .map(|blob| blob.bytes.as_slice())
}

fn metadata(machine: &AtariSt, region: &str, model: &str) -> MachineMetadata {
    let rate = machine.frame_rate();
    MachineMetadata {
        machine_id: machine.chipset().id().to_string(),
        model: Some(model.to_string()),
        region: Some(region.to_string()),
        notes: vec![
            "slice 1: CPU, memory map and VBL; stops at the first unemulated device".to_string(),
        ],
        frame_rate: (rate.num, rate.den),
        // The host labels the audio it drains by what the metadata says: an STE is stereo.
        audio_channels: machine.audio_format().channels,
        audio_sample_rate: machine.audio_format().sample_rate,
        ..MachineMetadata::default()
    }
}

/// The serial line, MIDI and printer options: files and echoes on the far ends of the ST's lines.
#[derive(Default)]
struct LineOptions {
    serial_out: Option<PathBuf>,
    serial_in: Option<PathBuf>,
    serial_loopback: bool,
    midi_out: Option<PathBuf>,
    midi_in: Option<PathBuf>,
    midi_loopback: bool,
    centronics_out: Option<PathBuf>,
    overwrite: bool,
}

impl LineOptions {
    /// Takes the option when it is one of these; false for any other key.
    fn accept(&mut self, key: &str, value: &DebugValue) -> bool {
        let path = |v: &DebugValue| match v {
            DebugValue::Text(t) if !t.is_empty() => Some(PathBuf::from(t)),
            _ => None,
        };
        let flag = |v: &DebugValue| matches!(v, DebugValue::Bool(true));
        match key {
            "serial_out" => self.serial_out = path(value),
            "serial_in" => self.serial_in = path(value),
            "serial_loopback" => self.serial_loopback = flag(value),
            "midi_out" => self.midi_out = path(value),
            "midi_in" => self.midi_in = path(value),
            "midi_loopback" => self.midi_loopback = flag(value),
            "centronics_out" => self.centronics_out = path(value),
            "overwrite_outputs" => self.overwrite = flag(value),
            _ => return false,
        }
        true
    }

    fn peer(
        &self,
        out: &Option<PathBuf>,
        input: &Option<PathBuf>,
        loopback: bool,
        frame_cycles: u64,
    ) -> Result<Option<LinePeer>, String> {
        if out.is_none() && input.is_none() && !loopback {
            return Ok(None);
        }
        let sink = match out {
            Some(path) => Some(
                FileSink::create(path, self.overwrite)
                    .map_err(|e| format!("{}: {e}", path.display()))?,
            ),
            None => None,
        };
        let source = match input {
            Some(path) => {
                Some(FileSource::open(path).map_err(|e| format!("{}: {e}", path.display()))?)
            }
            None => None,
        };
        Ok(Some(LinePeer::new(sink, source, loopback, frame_cycles)))
    }

    fn connect(&self, machine: &mut AtariSt) -> Result<(), String> {
        if let Some(peer) = self.peer(&self.serial_out, &self.serial_in, self.serial_loopback, 0)? {
            machine.attach_rs232_peer(Box::new(peer));
        }
        if let Some(peer) = self.peer(
            &self.midi_out,
            &self.midi_in,
            self.midi_loopback,
            MIDI_FRAME_CYCLES,
        )? {
            machine.attach_serial_peer(1, Box::new(peer));
        }
        if let Some(path) = &self.centronics_out {
            machine.attach_printer(
                FileSink::create(path, self.overwrite)
                    .map_err(|e| format!("{}: {e}", path.display()))?,
            );
        }
        Ok(())
    }
}

/// The 8.3 name a program gets on its floppy: the file's stem upper-cased with the characters a name may not hold left
/// out and at most eight of them (`PROG` when nothing is left), and `.PRG` (or the file's own `.TOS` / `.TTP`).
fn program_name(name: Option<&str>) -> String {
    let file = name
        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n))
        .unwrap_or("PROG.PRG");
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, "PRG"));
    let clean = |s: &str, max: usize| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(max)
            .collect::<String>()
            .to_ascii_uppercase()
    };
    let stem = clean(stem, 8);
    let ext = match clean(ext, 3).as_str() {
        "TOS" => "TOS",
        "TTP" => "TTP",
        _ => "PRG",
    };
    format!("{}.{ext}", if stem.is_empty() { "PROG" } else { &stem })
}

/// `ExportDisk` and `MarkDiskSaved` name the ACSI hard disk behind target `n` as drive `ACSI_DRIVE_BASE + n`.
const ACSI_DRIVE_BASE: u8 = 8;

/// The target number of a media slot called `acsi0` to `acsi7`.
fn acsi_target(slot: &str) -> Result<u8, String> {
    slot.strip_prefix("acsi")
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|&n| n < 8)
        .ok_or_else(|| format!("\"{slot}\" is not an ACSI slot (acsi0 to acsi7)"))
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let Some(chipset) = Chipset::from_id(&req.machine_id) else {
        return Err(format!(
            "unsupported machine id \"{}\" (adapter supports atari-st, atari-mega-st and atari-ste)",
            req.machine_id
        ));
    };
    let rom =
        blob(&req.roms, "rom").ok_or_else(|| "missing required binary blob: rom".to_string())?;
    let mut ram = RamSize::M1;
    let accuracy = match ExecutionMode::from_options(&req.options)? {
        Some(ExecutionMode::Accurate) => Accuracy::Accurate,
        Some(ExecutionMode::Fast) | None => Accuracy::Fast,
    };
    let mut monitor = Monitor::Colour;
    let mut borders = false;
    let mut model = "stfm".to_string();
    let mut trace_file: Option<PathBuf> = None;
    let mut trace_limit = DEFAULT_TRACE_LIMIT;
    let mut diag_file: Option<PathBuf> = None;
    let mut io_trace_file: Option<PathBuf> = None;
    let mut drives = 2u8;
    let mut write_protect = false;
    let mut lines = LineOptions::default();
    let mut rtc_time = None;
    let mut watch: Option<String> = None;
    let mut rtc_running = true;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("ram", DebugValue::Text(v)) => {
                ram = RamSize::parse(v)
                    .ok_or_else(|| format!("option \"ram\": unknown size \"{v}\""))?;
            }
            ("execution_mode", _) => {} // read above
            ("country", _) => {} // the host picks the ROM by it; the keyboard follows the ROM
            ("borders", DebugValue::Text(v)) => {
                borders = match v.as_str() {
                    "off" => false,
                    "on" => true,
                    other => return Err(format!("option \"borders\": unknown value \"{other}\"")),
                };
            }
            ("model", DebugValue::Text(v)) => model = v.clone(),
            ("monitor", DebugValue::Text(v)) => {
                monitor = match v.as_str() {
                    "color" => Monitor::Colour,
                    "mono" => Monitor::Mono,
                    other => return Err(format!("option \"monitor\": unknown value \"{other}\"")),
                };
            }
            #[cfg(feature = "debug")]
            ("trace_file", DebugValue::Text(v)) => trace_file = Some(PathBuf::from(v)),
            #[cfg(feature = "debug")]
            ("watch", DebugValue::Text(v)) => watch = Some(v.clone()),
            #[cfg(feature = "debug")]
            ("trace_limit", DebugValue::U64(v)) => trace_limit = *v,
            ("drives", DebugValue::U64(v @ 1..=2)) => drives = *v as u8,
            ("write_protect", DebugValue::Bool(v)) => write_protect = *v,
            ("drives", other) => return Err(format!("option \"drives\": 1 or 2, not {other:?}")),
            #[cfg(feature = "debug")]
            ("diag_file", DebugValue::Text(v)) => diag_file = Some(PathBuf::from(v)),
            ("rtc_time", DebugValue::Text(v)) if chipset.has_rtc() => {
                rtc_time = Some(
                    atari_st::rtc::parse_time(v)
                        .map_err(|e| format!("option \"rtc_time\": {e}"))?,
                );
            }
            ("rtc_mode", DebugValue::Text(v)) if chipset.has_rtc() => {
                rtc_running = match v.as_str() {
                    "running" => true,
                    "stopped" => false,
                    other => return Err(format!("option \"rtc_mode\": unknown value \"{other}\"")),
                };
            }
            (key, value) if lines.accept(key, value) => {}
            #[cfg(feature = "debug")]
            ("io_trace_file", DebugValue::Text(v)) => io_trace_file = Some(PathBuf::from(v)),
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for {MACHINE_ID}"
                ));
            }
        }
    }
    let region = match req
        .region
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("pal") => Region::Pal,
        Some("ntsc") => Region::Ntsc,
        Some(other) => return Err(format!("unsupported region \"{other}\" (pal or ntsc)")),
    };
    let region_name = if region == Region::Pal { "pal" } else { "ntsc" };
    let machine = AtariSt::with_chipset(
        Config {
            ram,
            region,
            accuracy,
            monitor,
            rom: rom.to_vec(),
            trace_limit: if trace_file.is_some() {
                trace_limit.min(u32::MAX as u64) as u32
            } else {
                0
            },
            io_log_limit: if io_trace_file.is_some() {
                IO_LOG_LIMIT
            } else {
                0
            },
        },
        chipset,
    )?;
    let mut machine = machine;
    machine
        .set_borders(borders)
        .map_err(|e| format!("option \"borders\": {e}"))?;
    lines.connect(&mut machine)?;
    for id in 0..8u8 {
        if let Some(image) = blob(&req.roms, &format!("acsi{id}")) {
            machine
                .attach_hard_disk(id, image.to_vec())
                .map_err(|e| format!("option \"acsi{id}\": {e}"))?;
        }
    }
    if chipset.has_rtc() {
        machine.set_rtc(rtc_time.unwrap_or(0), rtc_running)?;
    }
    if let Some(text) = watch {
        machine
            .set_watch(&text)
            .map_err(|e| format!("option \"watch\": {e}"))?;
    }
    machine.set_drives(drives);
    machine.set_version_tag(ADAPTER_VERSION);
    for drive in 0..drives {
        machine.set_write_protect(drive, write_protect);
    }
    let keyboard = keytables::find(rom)
        .map(|tables| virtualkeys::Keyboard::new(tables.typing(), tables.dual()))
        .unwrap_or_default();
    let typed_keys = Some(keyboard.key_names())
        .filter(|keys| !keys.is_empty())
        .map(|mut keys| {
            // the other keys type nothing by themselves: the profile's characters are the US keytops
            keys.extend(key_names(chipset).into_iter().map(|k| MachineKeyInfo {
                chars: String::new(),
                ..k
            }));
            keys
        });
    let metadata = metadata(&machine, region_name, &model);
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            region: region_name.to_string(),
            model,
            breakpoints: Vec::new(),
            trace_file,
            trace_written: false,
            io_trace_file,
            io_trace_written: false,
            diag_file,
            joy: [0; 2],
            keyboard,
            typed_keys,
            disk_formats: [DiskFormat::St; 2],
        },
    );
    Ok(MachineCreateResponse { instance, metadata })
}

#[cfg(feature = "debug")]
/// MFP register names in register order (MC68901 register map).
const MFP_REGISTERS: [&str; 24] = [
    "gpip", "aer", "ddr", "iera", "ierb", "ipra", "iprb", "isra", "isrb", "imra", "imrb", "vr",
    "tacr", "tbcr", "tcdcr", "tadr", "tbdr", "tcdr", "tddr", "scr", "ucr", "rsr", "tsr", "udr",
];

#[cfg(feature = "debug")]
/// The devices' state for the debugger: MMU, Shifter, MFP and the scheduler.
fn chip_snapshots(machine: &AtariSt) -> Vec<ChipSnapshot> {
    let chip = |id: &str, fields: Vec<(String, u64)>| ChipSnapshot {
        chip_id: id.to_string(),
        fields: fields
            .into_iter()
            .map(|(key, v)| NamedValue {
                key,
                value: DebugValue::U64(v),
            })
            .collect(),
        blobs: Vec::new(),
    };
    let bus = machine.bus();
    let shifter = bus.shifter();
    let mut video = vec![
        ("video_base".to_string(), shifter.video_base() as u64),
        ("resolution".to_string(), shifter.resolution() as u64),
        ("sync_50hz".to_string(), shifter.sync_50hz() as u64),
        (
            "sync_log_len".to_string(),
            shifter.sync_log().count() as u64,
        ),
    ];
    video.extend(
        shifter
            .palette()
            .iter()
            .enumerate()
            .map(|(i, &c)| (format!("palette{i}"), c as u64)),
    );
    let mut mfp: Vec<(String, u64)> = MFP_REGISTERS
        .iter()
        .enumerate()
        .map(|(i, name)| (name.to_string(), bus.mfp().peek(i as u8) as u64))
        .collect();
    mfp.push(("irq".to_string(), bus.mfp().irq() as u64));
    let named = |fields: &[(&str, u8)]| -> Vec<(String, u64)> {
        let field = |&(name, value): &(&str, u8)| (name.to_string(), value.into());
        fields.iter().map(field).collect()
    };
    let ym = bus.psg().chip();
    let [keyboard, midi] = bus.acia_chips();
    let mut added = vec![
        ChipSnapshot::new("psg", [("selected", ym.selected_register().into())]).with_blob(
            "registers",
            (0..16).map(|r| ym.read_register(r)).collect::<Vec<_>>(),
        ),
        chip(
            "acia",
            named(&[
                ("keyboard_control", keyboard.control()),
                ("keyboard_status", keyboard.peek(false)),
                ("keyboard_data", keyboard.peek(true)),
                ("midi_control", midi.control()),
                ("midi_status", midi.peek(false)),
                ("midi_data", midi.peek(true)),
            ]),
        ),
    ];
    let (ste, chipset) = bus.ste();
    if chipset == Chipset::Ste {
        let lmc = ste.dma.lmc;
        // the registers are at the odd addresses; the Microwire's two words follow them
        let registers = (0..0x22).map(|at| ste.dma.read_byte(at).unwrap_or(0xFF));
        let registers = registers.chain(ste.sound[0x22..].iter().copied());
        added.push(
            chip(
                "dma-sound",
                named(&[
                    ("mixer", lmc.mixer),
                    ("bass", lmc.bass),
                    ("treble", lmc.treble),
                    ("master", lmc.master),
                    ("right", lmc.right),
                    ("left", lmc.left),
                ]),
            )
            .with_blob("registers", registers.collect::<Vec<_>>()),
        );
    }
    if chipset != Chipset::St {
        let registers: Vec<u8> = (0..0x40).map(|at| ste.blitter.read_byte(at)).collect();
        added.push(chip("blitter", Vec::new()).with_blob("registers", registers));
    }
    if chipset == Chipset::MegaSt {
        let (now, hz) = (machine.now(), machine.clock_hz());
        let registers: Vec<u8> = (0..16).map(|r| ste.rtc.read_reg(r, now, hz)).collect();
        added.push(chip("rtc", Vec::new()).with_blob("registers", registers));
    }
    let mut chips = vec![
        chip("mmu", vec![("config".to_string(), bus.mmu_config() as u64)]),
        chip("shifter", video),
        chip("mfp", mfp),
        chip(
            "scheduler",
            vec![
                ("now".to_string(), machine.now()),
                ("frame".to_string(), machine.vbl_count()),
                ("line".to_string(), machine.line() as u64),
                (
                    "next_event_at".to_string(),
                    machine.next_event_at().unwrap_or(u64::MAX),
                ),
            ],
        ),
        chip(
            "dma",
            vec![
                ("mode".to_string(), bus.dma().mode() as u64),
                ("status".to_string(), bus.dma().status() as u64),
                ("address".to_string(), bus.dma_address() as u64),
            ],
        ),
        chip(
            "fdc",
            ["status", "track", "sector", "data"]
                .iter()
                .enumerate()
                .map(|(i, n)| (n.to_string(), bus.dma().fdc_register_value(i as u8) as u64))
                .collect(),
        ),
    ];
    chips.extend(added);
    chips
}

#[cfg(feature = "debug")]
fn register_snapshot(machine: &AtariSt) -> RegisterSnapshot {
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
fn disassembly(machine: &AtariSt, start: u64, lines: u32) -> Vec<DisassemblyLine> {
    let mut cursor = start & 0xFF_FFFF;
    let mut out = Vec::with_capacity(lines as usize);
    for _ in 0..lines {
        let raw: Vec<u8> = (0..10u64)
            .map(|i| machine.read_memory(cursor + i))
            .collect();
        let (text, len) = m68k::disassemble::disassemble(&raw, cursor as u32, m68k::Model::M68000);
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
                .enable(&atari_st::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            atari_st::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        #[cfg(not(feature = "debug"))]
        DebugCommand::SetWriteLog { .. }
        | DebugCommand::TakeWriteLog
        | DebugCommand::WriteLogChips => Err("no write log in this build".to_string()),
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
        DebugCommand::SetRegister { .. } => {
            Err("unsupported: setting registers on the atari-st".to_string())
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "main".to_string(),
                addr_width_bits: 24,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::ReadMemory { address, len, .. } => Ok(DebugResponse::Memory(
            (0..len as u64)
                .map(|i| record.machine.read_memory(address.wrapping_add(i)))
                .collect(),
        )),
        DebugCommand::WriteMemory { address, bytes, .. } => {
            record.machine.load(address, &bytes);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetDisassembly { start, lines } => Ok(DebugResponse::Disassembly(
            disassembly(&record.machine, start.unwrap_or(record.machine.pc()), lines),
        )),
        DebugCommand::GetMediaSnapshot => Ok(DebugResponse::MediaSnapshot(MediaSnapshot {
            tape: None,
            disks: Vec::new(),
            cartridge: Some(CartridgeStatus {
                attached: record.machine.cartridge().is_some(),
                mapper: None,
                active_banks: Vec::new(),
            }),
        })),
        DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(chip_snapshots(
            &record.machine,
        ))),
        DebugCommand::OnCpu { cpu, command } => {
            if cpu == "main" {
                handle_debug_command(record, *command)
            } else {
                Err(format!(
                    "unknown cpu \"{cpu}\" (this machine has only \"main\")"
                ))
            }
        }
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(metadata(
            &record.machine,
            &record.region,
            &record.model,
        ))),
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
            record.keyboard.reset();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ReadMemory { address, len, .. } => Ok(MachineResponse::Memory(
            (0..len as u64)
                .map(|i| record.machine.read_memory(address.wrapping_add(i)))
                .collect(),
        )),
        MachineCommand::WriteMemory { space: Some(_), .. } => {
            Err("unsupported: banked memory writes on the atari-st (one address space)".to_string())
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
        MachineCommand::SaveState => record
            .machine
            .save_state_checked()
            .map(MachineResponse::StateBlob)
            .map_err(|e| e.to_string()),
        MachineCommand::LoadState { bytes } => {
            record
                .machine
                .load_state_checked(&bytes)
                .map_err(|e| e.to_string())?;
            for note in record.machine.take_state_warnings() {
                eprintln!("atari-st: {note}");
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveSnapshot { .. } => {
            Err("unsupported: the atari-st has no snapshot format".to_string())
        }
        MachineCommand::AttachMedia {
            slot: MediaSlot::Disk { drive },
            bytes,
            name,
            ..
        } => {
            let format = DiskFormat::detect(name.as_deref(), &bytes);
            let image = format.parse(&bytes)?;
            record.machine.insert_disk(drive, image)?;
            if let Some(f) = record.disk_formats.get_mut(drive as usize) {
                *f = format;
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia {
            slot: MediaSlot::Disk { drive },
        } => {
            record.machine.eject_disk(drive);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::ExportDisk {
            drive,
            only_if_modified,
        } => {
            if let Some(id) = drive.checked_sub(ACSI_DRIVE_BASE).filter(|&id| id < 8) {
                // Hard disks are exported by drive number 8 + target.
                return Ok(MachineResponse::DiskImage(
                    if only_if_modified && !record.machine.hard_disk_modified(id) {
                        None
                    } else {
                        record.machine.hard_disk_image(id).map(<[u8]>::to_vec)
                    },
                ));
            }
            if drive >= record.machine.drives() {
                return Err(format!("drive {drive} does not exist"));
            }
            record.machine.commit_disks();
            let format = record.disk_formats[drive as usize];
            Ok(MachineResponse::DiskImage(
                if only_if_modified && !record.machine.disk_modified(drive) {
                    None
                } else {
                    record.machine.disk(drive).map(|image| format.encode(image))
                },
            ))
        }
        MachineCommand::MarkDiskSaved { drive } => {
            if let Some(id) = drive.checked_sub(ACSI_DRIVE_BASE).filter(|&id| id < 8) {
                record.machine.mark_hard_disk_saved(id);
                return Ok(MachineResponse::Ack);
            }
            if drive >= record.machine.drives() {
                return Err(format!("drive {drive} does not exist"));
            }
            record.machine.mark_disk_saved(drive);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia {
            slot: MediaSlot::Other(slot),
            kind: MediaKind::Other(kind),
            bytes,
            ..
        } if kind == "acsi" => {
            let id = acsi_target(&slot)?;
            record.machine.attach_hard_disk(id, bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia {
            slot: MediaSlot::Other(slot),
        } if slot.starts_with("acsi") => {
            record.machine.detach_hard_disk(acsi_target(&slot)?);
            Ok(MachineResponse::Ack)
        }
        // A GEMDOS program: the machine gets a floppy built around it (AUTO\NAME.PRG) in drive A, which TOS runs at boot.
        MachineCommand::AttachMedia {
            kind: MediaKind::Program,
            bytes,
            name,
            ..
        } => {
            let file = program_name(name.as_deref());
            let image =
                atari_st::st_floppy::boot::with_auto_program(&file, &bytes).map_err(|e| e.to_string())?;
            record.machine.insert_disk(0, image)?;
            if let Some(f) = record.disk_formats.get_mut(0) {
                *f = DiskFormat::St;
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia {
            slot: MediaSlot::Cartridge { slot: 0 },
            kind: MediaKind::Cartridge,
            bytes,
            ..
        } => {
            record.machine.set_cartridge(Some(bytes))?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::DetachMedia {
            slot: MediaSlot::Cartridge { slot: 0 },
        } => {
            record.machine.set_cartridge(None)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia { .. }
        | MachineCommand::DetachMedia { .. }
        | MachineCommand::ExportTape { .. }
        | MachineCommand::Freeze
        | MachineCommand::ExportCartridge
        | MachineCommand::ExportPrinter => {
            Err("unsupported: the atari-st takes floppy disks (.st, .msa) and one ROM cartridge (.stc, up to 128 KB)".to_string())
        }
        MachineCommand::GetMediaSnapshot => Ok(MachineResponse::MediaSnapshot(MediaSnapshot {
            tape: None,
            disks: (0..record.machine.drives())
                .map(|d| DiskStatus {
                    attached: record.machine.disk(d).is_some(),
                    image_id: None,
                    drive: Some(d),
                    head: None,
                    track: None,
                    sector: None,
                    controller_phase: None,
                })
                .collect(),
            cartridge: Some(CartridgeStatus {
                attached: record.machine.cartridge().is_some(),
                mapper: None,
                active_banks: Vec::new(),
            }),
        })),
        MachineCommand::KeyEvent { key, pressed } => {
            if let Some(&(_, port, bit)) = JOYSTICK_KEYS
                .iter()
                .find(|(n, ..)| n.eq_ignore_ascii_case(&key))
            {
                let p = port as usize;
                record.joy[p] = if pressed {
                    record.joy[p] | bit
                } else {
                    record.joy[p] & !bit
                };
                record.machine.joystick(port, record.joy[p]);
            } else if let Some((pad, button)) = pad_key(&key) {
                record.machine.pad_button(pad, button, pressed)?;
            } else {
                let InstanceRecord {
                    keyboard, machine, ..
                } = record;
                keyboard.key(&key, pressed, &mut |name, down| machine.key_event(name, down))?;
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetKeyNames => record
            .typed_keys
            .clone()
            .map(MachineResponse::KeyNames)
            .ok_or_else(|| "this ROM has no keyboard tables to read".to_string()),
        MachineCommand::MouseMotion { dx, dy } => {
            record.machine.mouse_motion(dx as i32, dy as i32);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseButton { button, pressed } => {
            match button {
                HostMouseButton::Left => record.machine.mouse_button(true, pressed),
                HostMouseButton::Right => record.machine.mouse_button(false, pressed),
                // The ST mouse has two buttons.
                HostMouseButton::Middle | HostMouseButton::Other(_) => {}
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SetBorder { .. } | MachineCommand::MouseWheel { .. } => {
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AxisEvent { .. } => Err("this machine has no analogue axes".to_string()),
        MachineCommand::WriteIo { .. } | MachineCommand::SetPortWatches { .. } => Err(
            "unsupported: the 68000 has no I/O port space (devices are memory-mapped)".to_string(),
        ),
        // the frame length is the metadata's, fixed
        MachineCommand::GetFrameRate => Err("unsupported: GetFrameRate".to_string()),
        MachineCommand::TakePortHit => Ok(MachineResponse::PortHit(None)),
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
            profiles: [Chipset::St, Chipset::MegaSt, Chipset::Ste]
                .into_iter()
                .map(machine_profile_for)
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
    clone_instance: None,
};

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;
    use adapter_api::NamedValue;
    use machine::AUDIO_SAMPLE_RATE;

    fn rom(program: &[u16]) -> Vec<u8> {
        let mut rom = vec![0u8; 196_608];
        rom[0..4].copy_from_slice(&0x8000u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x00FC_0030u32.to_be_bytes());
        for (i, w) in program.iter().enumerate() {
            rom[0x30 + 2 * i..0x32 + 2 * i].copy_from_slice(&w.to_be_bytes());
        }
        rom
    }

    fn create(program: &[u16], options: Vec<NamedValue>) -> MachineInstanceHandle {
        create_from(rom(program), options)
    }

    fn create_from(image: Vec<u8>, options: Vec<NamedValue>) -> MachineInstanceHandle {
        create_machine(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: image,
            }],
            options,
        })
        .unwrap()
        .instance
    }

    fn text(key: &str, value: &str) -> NamedValue {
        NamedValue {
            key: key.to_string(),
            value: DebugValue::Text(value.to_string()),
        }
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "atari-st-adapter-test-{}-{name}",
            std::process::id()
        ))
    }

    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn the_profile_declares_the_options_and_one_m68k_cpu() {
        let p = machine_profile();
        assert_eq!(p.machine_id, "atari-st");
        assert_eq!(p.cpu_family, CpuFamily::M68k);
        assert_eq!(p.cpus.len(), 1);
        let keys: Vec<&str> = p.options.iter().map(|o| o.key.as_str()).collect();
        for key in [
            "rom",
            "ram",
            "monitor",
            "model",
            "execution_mode",
            "trace_file",
            "trace_limit",
            "io_trace_file",
            "diag_file",
        ] {
            assert!(keys.contains(&key), "{key} missing from {keys:?}");
        }
        assert!(p.options.iter().any(|o| o.key == "rom" && o.required));
        assert!(!keys.contains(&"accuracy"), "the old name is gone");
    }

    #[test]
    fn country_is_an_option_without_a_default() {
        let p = machine_profile();
        let country = p.options.iter().find(|o| o.key == "country").unwrap();
        assert_eq!(country.default, None);
        let MachineOptionKind::Enum { choices } = &country.kind else {
            panic!("{:?}", country.kind);
        };
        assert_eq!(
            choices,
            &[
                "us", "uk", "de", "fr", "es", "it", "se", "fi", "sg", "no", "nl", "ca", "cz", "gr",
                "hu", "pl", "ro", "ru", "tr"
            ]
        );
        let id = create(&[0x60FE], vec![text("country", "se")]);
        state().lock().unwrap().instances.remove(&id);
    }

    /// Borders exist only in the accurate machine, so they show which one the option built.
    #[test]
    fn execution_mode_picks_the_accurate_machine() {
        let with_borders = |mode: &str| {
            create_machine(MachineCreateRequest {
                machine_id: MACHINE_ID.to_string(),
                region: Some("pal".to_string()),
                roms: vec![BinaryBlob {
                    key: "rom".to_string(),
                    bytes: rom(&[0x60FE]),
                }],
                options: vec![text("execution_mode", mode), text("borders", "on")],
            })
            .map(|made| made.instance)
        };
        assert!(with_borders("accurate").is_ok());
        assert!(with_borders("fast").is_err());
    }

    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn the_io_stop_report_goes_to_the_diag_file_once() {
        let diag = temp("diag.txt");
        let _ = std::fs::remove_file(&diag);
        // MOVE.B $FF9000,D0
        let id = create(
            &[0x1039, 0x00FF, 0x9000],
            vec![text("diag_file", diag.to_str().unwrap())],
        );
        for _ in 0..1000 {
            adapter_step_inner(id);
        }
        assert_eq!(adapter_halted_v1(id), 1);
        let report = std::fs::read_to_string(&diag).expect("report written");
        assert!(report.contains("stop: read byte $FF9000"), "{report}");
        std::fs::write(&diag, "").unwrap();
        for _ in 0..1000 {
            adapter_step_inner(id);
        }
        assert_eq!(std::fs::read_to_string(&diag).unwrap(), "", "reported once");
        state().lock().unwrap().instances.remove(&id);
        let _ = std::fs::remove_file(&diag);
    }

    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn trace_file_lists_pcs_up_to_the_limit() {
        let trace = temp("trace.txt");
        let _ = std::fs::remove_file(&trace);
        let id = create(
            &[0x4E71, 0x4E71, 0x60FE],
            vec![
                text("trace_file", trace.to_str().unwrap()),
                NamedValue {
                    key: "trace_limit".to_string(),
                    value: DebugValue::U64(5),
                },
            ],
        );
        for _ in 0..100 {
            adapter_step_inner(id);
        }
        let lines: Vec<String> = std::fs::read_to_string(&trace)
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(lines, ["FC0030", "FC0032", "FC0034", "FC0034", "FC0034"]);
        state().lock().unwrap().instances.remove(&id);
        let _ = std::fs::remove_file(&trace);
    }

    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn io_trace_file_is_written_on_drop() {
        let io = temp("io.txt");
        let _ = std::fs::remove_file(&io);
        // MOVE.B #$12,$FFFC3B (an open address); BRA.S *
        let id = create(
            &[0x13FC, 0x0012, 0x00FF, 0xFC3B, 0x60FE],
            vec![text("io_trace_file", io.to_str().unwrap())],
        );
        for _ in 0..10 {
            adapter_step_inner(id);
        }
        state().lock().unwrap().instances.remove(&id);
        let text = std::fs::read_to_string(&io).expect("I/O trace written");
        assert_eq!(
            text,
            "IO write.b $fffffc3b = $12 pc=fc0030
"
        );
        let _ = std::fs::remove_file(&io);
    }

    fn command(
        id: MachineInstanceHandle,
        command: MachineCommand,
    ) -> Result<MachineResponse, String> {
        let mut state = state().lock().unwrap();
        let record = state.instances.get_mut(&id).unwrap();
        handle_machine_command(record, command)
    }

    fn mb(value: u8, addr: u16) -> [u16; 3] {
        [0x11FC, value as u16, addr]
    }

    fn mw(value: u16, addr: u16) -> [u16; 3] {
        [0x31FC, value, addr]
    }

    /// Writes zeros from `$10000` to sector 3 of cylinder 0, side 0 by DMA, then loops.
    fn write_sector_3_program() -> Vec<u16> {
        let mut p = Vec::new();
        for (v, a) in [(7, 0x8800), (0xC0, 0x8802), (14, 0x8800), (0x05, 0x8802)] {
            p.extend(mb(v, a));
        }
        p.extend(mb(0, 0x860D));
        p.extend(mb(0, 0x860B));
        p.extend(mb(1, 0x8609));
        p.extend(mw(0x090, 0x8606));
        p.extend(mw(0x190, 0x8606));
        p.extend(mw(1, 0x8604));
        p.extend(mw(0x184, 0x8606));
        p.extend(mw(3, 0x8604));
        p.extend(mw(0x180, 0x8606));
        p.extend(mw(0xA8, 0x8604));
        p.push(0x60FE);
        p
    }

    /// 720K, every byte `$AA`, with the BPB of a 720K disk.
    fn aa_disk() -> Vec<u8> {
        let mut b = vec![0xAAu8; 737_280];
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[19..21].copy_from_slice(&1440u16.to_le_bytes());
        b[24..26].copy_from_slice(&9u16.to_le_bytes());
        b[26..28].copy_from_slice(&2u16.to_le_bytes());
        b
    }

    fn attach_named(id: MachineInstanceHandle, drive: u8, name: &str, bytes: Vec<u8>) {
        command(
            id,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Disk { drive },
                kind: MediaKind::Disk,
                name: Some(name.to_string()),
                bytes,
                options: Vec::new(),
            },
        )
        .unwrap();
    }

    fn run_steps(id: MachineInstanceHandle, steps: usize) {
        for _ in 0..steps {
            command(id, MachineCommand::Step).unwrap();
        }
    }

    fn export(id: MachineInstanceHandle, drive: u8, only_if_modified: bool) -> Option<Vec<u8>> {
        match command(
            id,
            MachineCommand::ExportDisk {
                drive,
                only_if_modified,
            },
        ) {
            Ok(MachineResponse::DiskImage(i)) => i,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn export_returns_the_written_sector_and_dirty() {
        let id = create(&write_sector_3_program(), Vec::new());
        attach_named(id, 0, "disk.st", aa_disk());
        run_steps(id, 400_000);
        let bytes = export(id, 0, true).expect("modified");
        assert_eq!(bytes.len(), 737_280);
        let sector = 2 * 512;
        assert!(
            bytes[sector..sector + 512].iter().all(|&b| b == 0),
            "sector 3 was written"
        );
        assert_eq!(bytes[sector - 1], 0xAA, "sector 2 untouched");
        assert_eq!(bytes[sector + 512], 0xAA, "sector 4 untouched");
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn mark_saved_clears_dirty() {
        let id = create(&write_sector_3_program(), Vec::new());
        attach_named(id, 0, "disk.st", aa_disk());
        run_steps(id, 400_000);
        assert!(export(id, 0, true).is_some());
        assert!(matches!(
            command(id, MachineCommand::MarkDiskSaved { drive: 0 }),
            Ok(MachineResponse::Ack)
        ));
        assert!(export(id, 0, true).is_none());
        assert!(export(id, 0, false).is_some(), "the image is still there");
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn an_msa_disk_exports_as_msa() {
        let id = create(&[0x60FE], Vec::new());
        let st = atari_st::st_floppy::Image::parse(&aa_disk()).unwrap();
        attach_named(id, 0, "game.MSA", atari_st::st_floppy::msa::write(&st));
        let out = export(id, 0, false).unwrap();
        assert_eq!(&out[..2], &[0x0E, 0x0F]);
        assert_eq!(atari_st::st_floppy::msa::parse(&out).unwrap(), st);
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn write_protect_option_refuses_writes() {
        let id = create(
            &write_sector_3_program(),
            vec![NamedValue {
                key: "write_protect".to_string(),
                value: DebugValue::Bool(true),
            }],
        );
        attach_named(id, 0, "disk.st", aa_disk());
        run_steps(id, 400_000);
        assert!(export(id, 0, true).is_none(), "nothing was written");
        assert_eq!(export(id, 0, false).unwrap(), aa_disk());
        state().lock().unwrap().instances.remove(&id);
    }

    fn create_with(options: Vec<NamedValue>) -> Result<MachineInstanceHandle, String> {
        create_machine(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom(&[0x60FE]),
            }],
            options,
        })
        .map(|r| r.instance)
    }

    #[test]
    fn an_existing_output_file_is_an_error_unless_overwrite_is_asked_for() {
        let path = temp("line-out");
        std::fs::write(&path, b"keep").unwrap();
        for key in ["serial_out", "midi_out", "centronics_out"] {
            let Err(err) = create_with(vec![text(key, path.to_str().unwrap())]) else {
                panic!("{key} replaced a file");
            };
            assert!(err.contains("exists"), "{key}: {err}");
            assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        }
        let id = create_with(vec![
            text("serial_out", path.to_str().unwrap()),
            NamedValue {
                key: "overwrite_outputs".to_string(),
                value: DebugValue::Bool(true),
            },
        ])
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"", "replaced on request");
        state().lock().unwrap().instances.remove(&id);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unreadable_input_file_is_an_error() {
        let Err(err) = create_with(vec![text(
            "serial_in",
            temp("no-such-input").to_str().unwrap(),
        )]) else {
            panic!("an unreadable input was accepted");
        };
        assert!(err.contains("no-such-input"), "{err}");
    }

    #[test]
    fn a_program_attached_as_program_media_becomes_the_floppy_in_drive_a() {
        let id = create(&[0x60FE], Vec::new());
        let mut prg = vec![0u8; 28];
        prg[0] = 0x60;
        prg[1] = 0x1A;
        prg.extend([0x4E, 0x75, 0, 0, 0, 0]);
        let attach = |name: Option<&str>, bytes: Vec<u8>| {
            command(
                id,
                MachineCommand::AttachMedia {
                    slot: MediaSlot::Other("program".to_string()),
                    kind: MediaKind::Program,
                    name: name.map(str::to_string),
                    bytes,
                    options: Vec::new(),
                },
            )
        };
        assert!(matches!(
            attach(Some(r"C:\games\My Tool!.prg"), prg.clone()),
            Ok(MachineResponse::Ack)
        ));
        let Ok(MachineResponse::DiskImage(Some(image))) = command(
            id,
            MachineCommand::ExportDisk {
                drive: 0,
                only_if_modified: false,
            },
        ) else {
            panic!("no disk in drive A");
        };
        // The name is made an 8.3 name: letters and digits, upper case, at most 8: `MYTOOL.PRG`.
        assert!(
            image.windows(11).any(|w| w == b"MYTOOL  PRG"),
            "the program's directory entry"
        );
        // Not a GEMDOS program, and nothing at all, are refused with the reason.
        assert!(attach(None, vec![1, 2, 3]).unwrap_err().contains("$601A"));
        assert!(attach(None, Vec::new()).is_err());
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn hard_disks_attach_by_option_and_by_media_and_two_targets_are_independent() {
        let blob = |key: &str, bytes: Vec<u8>| BinaryBlob {
            key: key.to_string(),
            bytes,
        };
        // An option with a bad image is an error that names the option.
        let bad = create_machine(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: Some("pal".to_string()),
            roms: vec![blob("rom", rom(&[0x60FE])), blob("acsi2", vec![0; 1000])],
            options: Vec::new(),
        });
        let Err(e) = bad else {
            panic!("an image that is not whole blocks was accepted");
        };
        assert!(e.contains("acsi2") && e.contains("512"), "{e}");
        let id = create_machine(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: Some("pal".to_string()),
            roms: vec![blob("rom", rom(&[0x60FE])), blob("acsi0", vec![1; 1024])],
            options: Vec::new(),
        })
        .unwrap()
        .instance;
        // Target 1 by media: a different image.
        assert!(matches!(
            command(
                id,
                MachineCommand::AttachMedia {
                    slot: MediaSlot::Other("acsi1".to_string()),
                    kind: MediaKind::Other("acsi".to_string()),
                    name: None,
                    bytes: vec![2; 2048],
                    options: Vec::new(),
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        let export = |drive| match command(
            id,
            MachineCommand::ExportDisk {
                drive,
                only_if_modified: false,
            },
        ) {
            Ok(MachineResponse::DiskImage(i)) => i,
            other => panic!("{other:?}"),
        };
        assert_eq!(export(8), Some(vec![1; 1024]));
        assert_eq!(export(9), Some(vec![2; 2048]));
        assert_eq!(export(10), None, "no disk behind target 2");
        // Not modified: nothing to save.
        let Ok(MachineResponse::DiskImage(none)) = command(
            id,
            MachineCommand::ExportDisk {
                drive: 8,
                only_if_modified: true,
            },
        ) else {
            panic!();
        };
        assert!(none.is_none());
        // A state saved and loaded with disks attached still works (the disks are the user's, not the state's).
        let Ok(MachineResponse::StateBlob(saved)) = command(id, MachineCommand::SaveState) else {
            panic!("no state");
        };
        assert!(matches!(
            command(id, MachineCommand::LoadState { bytes: saved }),
            Ok(MachineResponse::Ack)
        ));
        assert_eq!(export(9), Some(vec![2; 2048]));
        // Detaching removes it; a slot that is not an ACSI slot is an error.
        assert!(matches!(
            command(
                id,
                MachineCommand::DetachMedia {
                    slot: MediaSlot::Other("acsi1".to_string())
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        assert_eq!(export(9), None);
        assert!(
            command(
                id,
                MachineCommand::AttachMedia {
                    slot: MediaSlot::Other("acsi9".to_string()),
                    kind: MediaKind::Other("acsi".to_string()),
                    name: None,
                    bytes: vec![0; 512],
                    options: Vec::new(),
                }
            )
            .is_err()
        );
        state().lock().unwrap().instances.remove(&id);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn a_cartridge_attaches_shows_in_memory_and_detaches() {
        let id = create(&[0x60FE], Vec::new());
        let image = vec![0xAB, 0xCD, 0xEF, 0x42, 1, 2, 3, 4];
        assert!(matches!(
            command(
                id,
                MachineCommand::AttachMedia {
                    slot: MediaSlot::Cartridge { slot: 0 },
                    kind: MediaKind::Cartridge,
                    name: Some("cartridge.stc".to_string()),
                    bytes: image,
                    options: Vec::new(),
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        let read = |id| match command(
            id,
            MachineCommand::Debug(DebugCommand::ReadMemory {
                address: 0xFA_0000,
                len: 4,
                space: None,
            }),
        ) {
            Ok(MachineResponse::Debug(DebugResponse::Memory(bytes))) => bytes,
            other => panic!("{other:?}"),
        };
        assert_eq!(read(id), vec![0xAB, 0xCD, 0xEF, 0x42]);
        let attached = |id| match command(id, MachineCommand::GetMediaSnapshot) {
            Ok(MachineResponse::MediaSnapshot(m)) => m.cartridge.unwrap().attached,
            other => panic!("{other:?}"),
        };
        assert!(attached(id));
        assert!(matches!(
            command(
                id,
                MachineCommand::DetachMedia {
                    slot: MediaSlot::Cartridge { slot: 0 }
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        assert_eq!(read(id), vec![0xFF; 4]);
        assert!(!attached(id));
        // Too big, and a slot that does not exist, are errors.
        let big = |slot, len| MachineCommand::AttachMedia {
            slot: MediaSlot::Cartridge { slot },
            kind: MediaKind::Cartridge,
            name: None,
            bytes: vec![0; len],
            options: Vec::new(),
        };
        assert!(
            command(id, big(0, 128 * 1024 + 1))
                .unwrap_err()
                .contains("128 KB")
        );
        assert!(command(id, big(1, 16)).is_err());
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn drive_b_export_is_independent_of_drive_a() {
        let id = create(&write_sector_3_program(), Vec::new());
        attach_named(id, 0, "disk.st", aa_disk());
        attach_named(id, 1, "other.st", aa_disk());
        run_steps(id, 400_000);
        assert!(export(id, 0, true).is_some());
        assert!(
            export(id, 1, true).is_none(),
            "the program writes drive A only"
        );
        assert!(
            command(
                id,
                MachineCommand::ExportDisk {
                    drive: 2,
                    only_if_modified: false
                }
            )
            .is_err()
        );
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn a_state_saved_through_the_adapter_loads_back() {
        let id = create(&write_sector_3_program(), Vec::new());
        attach_named(id, 0, "disk.st", aa_disk());
        run_steps(id, 50_000);
        let Ok(MachineResponse::StateBlob(saved)) = command(id, MachineCommand::SaveState) else {
            panic!("no state");
        };
        assert_eq!(&saved[..4], b"RCST");
        run_steps(id, 350_000);
        assert!(
            export(id, 0, true).is_some(),
            "the program wrote its sector"
        );
        assert!(matches!(
            command(
                id,
                MachineCommand::LoadState {
                    bytes: saved.clone()
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        // The disk is the user's file: it keeps what the guest wrote since the state, and still counts as modified
        // (so --disk-save does not lose it).
        assert!(export(id, 0, true).is_some(), "the disk is still modified");
        run_steps(id, 350_000);
        assert!(export(id, 0, true).is_some());
        // A state of another machine is refused with the reason.
        let mut bad = saved;
        bad[0] = b'X';
        let err = command(id, MachineCommand::LoadState { bytes: bad }).unwrap_err();
        assert!(err.contains("RCST"), "{err}");
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn the_ste_reports_stereo_audio_and_the_others_mono() {
        for (id, channels) in [("atari-st", 1u8), ("atari-mega-st", 1), ("atari-ste", 2)] {
            let rom_len = if id == "atari-ste" { 262_144 } else { 196_608 };
            let base = if id == "atari-ste" {
                0x00E0_0010u32
            } else {
                0x00FC_0030
            };
            let mut rom = vec![0u8; rom_len];
            rom[0..4].copy_from_slice(&0x8000u32.to_be_bytes());
            rom[4..8].copy_from_slice(&base.to_be_bytes());
            let created = create_machine(MachineCreateRequest {
                machine_id: id.to_string(),
                region: Some("pal".to_string()),
                roms: vec![BinaryBlob {
                    key: "rom".to_string(),
                    bytes: rom,
                }],
                options: Vec::new(),
            })
            .unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(created.metadata.audio_channels, channels, "{id}");
            state().lock().unwrap().instances.remove(&created.instance);
        }
    }

    #[cfg(feature = "debug")] // asserts options and hooks only the debug build declares
    #[test]
    fn every_machine_has_the_watch_option() {
        for chipset in [Chipset::St, Chipset::MegaSt, Chipset::Ste] {
            assert!(
                machine_profile_for(chipset)
                    .options
                    .iter()
                    .any(|o| o.key == "watch"),
                "{chipset:?}"
            );
        }
    }

    #[test]
    fn only_the_mega_st_has_the_clock_options() {
        let has = |chipset: Chipset, key: &str| {
            machine_profile_for(chipset)
                .options
                .iter()
                .any(|o| o.key == key)
        };
        for key in ["rtc_time", "rtc_mode"] {
            assert!(has(Chipset::MegaSt, key), "{key}");
            assert!(!has(Chipset::St, key) && !has(Chipset::Ste, key), "{key}");
        }
    }

    #[test]
    fn only_the_ste_lists_the_pad_keys() {
        let has = |chipset: Chipset, name: &str| {
            machine_profile_for(chipset)
                .key_names
                .iter()
                .any(|k| k.name == name)
        };
        for name in ["Joy1PadUp", "Joy1PadA", "Joy2PadPause", "Joy2PadOption"] {
            assert!(has(Chipset::Ste, name), "{name}");
            assert!(
                !has(Chipset::St, name) && !has(Chipset::MegaSt, name),
                "{name}"
            );
        }
        assert!(has(Chipset::St, "Joy1Up") && has(Chipset::Ste, "Joy1Up"));
        assert_eq!(pad_key("Joy2PadLeft").map(|(p, _)| p), Some(1));
        assert!(pad_key("Joy1Up").is_none() && pad_key("KeyA").is_none());
    }

    #[test]
    fn profile_lists_atari_key_names() {
        let p = machine_profile();
        let names: Vec<&str> = p.key_names.iter().map(|k| k.name.as_str()).collect();
        for n in [
            "KeyA",
            "Space",
            "Help",
            "Undo",
            "NumpadEnter",
            "IntlBackslash",
            "Joy1Up",
            "Joy1Fire1",
            "Joy2Left",
        ] {
            assert!(names.contains(&n), "{n}");
        }
        assert_eq!(names.len(), atari_st::ikbd::SCANCODES.len() + 10);
        let chars = |n: &str| {
            p.key_names
                .iter()
                .find(|k| k.name == n)
                .unwrap()
                .chars
                .clone()
        };
        assert_eq!(chars("Semicolon"), ";");
        assert_eq!(chars("Space"), " ");
    }

    #[test]
    fn a_rom_with_key_tables_reports_its_characters_first_and_types_them() {
        let mut image = rom(&[0x60FE]);
        image[8..12].copy_from_slice(&0x00FC_0000u32.to_be_bytes());
        for (at, a) in [(0x1000, b'a'), (0x1080, b'A')] {
            for (scan, c) in [(1, 0x1B), (14, 8), (15, 9), (28, 0x0D), (57, 0x20), (30, a)] {
                image[at + scan] = c;
            }
        }
        let id = create_from(image, Vec::new());
        let Ok(MachineResponse::KeyNames(keys)) = command(id, MachineCommand::GetKeyNames) else {
            panic!("no key names");
        };
        let at = |name: &str| keys.iter().position(|k| k.name == name).expect(name);
        assert!(at("Char0041") < at("KeyA"));
        assert!(keys[at("Semicolon")].chars.is_empty(), "no US keytop");
        at("Joy1Up");
        for key in ["Char0041", "KeyA", "ShiftLeft"] {
            let r = command(
                id,
                MachineCommand::KeyEvent {
                    key: key.to_string(),
                    pressed: true,
                },
            );
            assert!(matches!(r, Ok(MachineResponse::Ack)), "{key}: {r:?}");
        }
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn key_names_without_tables_is_an_error() {
        let id = create(&[0x60FE], Vec::new());
        assert!(command(id, MachineCommand::GetKeyNames).is_err());
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn unknown_key_name_is_an_error() {
        let id = create(&[0x60FE], Vec::new());
        let r = command(
            id,
            MachineCommand::KeyEvent {
                key: "NoSuchKey".to_string(),
                pressed: true,
            },
        );
        assert!(r.unwrap_err().contains("NoSuchKey"));
        for key in ["KeyA", "Joy1Fire1"] {
            let r = command(
                id,
                MachineCommand::KeyEvent {
                    key: key.to_string(),
                    pressed: true,
                },
            );
            assert!(matches!(r, Ok(MachineResponse::Ack)), "{key}");
        }
        assert!(matches!(
            command(id, MachineCommand::MouseMotion { dx: 3, dy: -1 }),
            Ok(MachineResponse::Ack)
        ));
        state().lock().unwrap().instances.remove(&id);
    }

    fn attach(
        id: MachineInstanceHandle,
        drive: u8,
        bytes: Vec<u8>,
    ) -> Result<MachineResponse, String> {
        command(
            id,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Disk { drive },
                kind: MediaKind::Disk,
                name: Some("disk.st".to_string()),
                bytes,
                options: Vec::new(),
            },
        )
    }

    #[test]
    fn attach_st_inserts_into_drive_a() {
        let id = create(&[0x60FE], Vec::new());
        assert!(matches!(
            attach(id, 0, vec![0; 737_280]),
            Ok(MachineResponse::Ack)
        ));
        let Ok(MachineResponse::MediaSnapshot(media)) =
            command(id, MachineCommand::GetMediaSnapshot)
        else {
            panic!("no media snapshot");
        };
        assert!(media.disks.iter().any(|d| d.attached && d.drive == Some(0)));
        let Ok(MachineResponse::DiskImage(Some(bytes))) = command(
            id,
            MachineCommand::ExportDisk {
                drive: 0,
                only_if_modified: false,
            },
        ) else {
            panic!("no image");
        };
        assert_eq!(bytes.len(), 737_280);
        assert!(matches!(
            command(
                id,
                MachineCommand::ExportDisk {
                    drive: 0,
                    only_if_modified: true
                }
            ),
            Ok(MachineResponse::DiskImage(None))
        ));
        assert!(matches!(
            command(
                id,
                MachineCommand::DetachMedia {
                    slot: MediaSlot::Disk { drive: 0 }
                }
            ),
            Ok(MachineResponse::Ack)
        ));
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn attach_garbage_is_an_error_with_the_geometry_message() {
        let id = create(&[0x60FE], Vec::new());
        let err = attach(id, 0, vec![0; 1000]).unwrap_err();
        assert!(err.contains("512-byte sectors"), "{err}");
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn drive_b_refused_with_drives_1() {
        let one = NamedValue {
            key: "drives".to_string(),
            value: DebugValue::U64(1),
        };
        let id = create(&[0x60FE], vec![one]);
        let err = attach(id, 1, vec![0; 737_280]).unwrap_err();
        assert!(err.contains("no drive B"), "{err}");
        state().lock().unwrap().instances.remove(&id);
    }

    /// The YM2149's samples reach the host: 44 100 per second of machine time, mono.
    #[test]
    fn drain_audio_returns_the_psg_samples() {
        let id = create(&[0x60FE], Vec::new());
        for _ in 0..20_000 {
            command(id, MachineCommand::Step).unwrap();
        }
        let Ok(MachineResponse::AudioPcm {
            channels,
            sample_rate,
            samples,
        }) = command(id, MachineCommand::DrainAudio)
        else {
            panic!("no audio response");
        };
        assert_eq!((channels, sample_rate), (1, AUDIO_SAMPLE_RATE));
        assert!(!samples.is_empty(), "samples for the time run");
        state().lock().unwrap().instances.remove(&id);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn chip_snapshots_name_every_device() {
        let id = create(&[0x60FE], Vec::new());
        let chips = {
            let state = state().lock().unwrap();
            chip_snapshots(&state.instances[&id].machine)
        };
        let ids: Vec<&str> = chips.iter().map(|c| c.chip_id.as_str()).collect();
        let st = [
            "mmu",
            "shifter",
            "mfp",
            "scheduler",
            "dma",
            "fdc",
            "psg",
            "acia",
        ];
        assert_eq!(ids, st);
        let field = |chip: &str, key: &str| {
            chips
                .iter()
                .find(|c| c.chip_id == chip)
                .and_then(|c| c.fields.iter().find(|f| f.key == key))
                .map(|f| f.value.clone())
        };
        assert_eq!(field("mfp", "gpip"), Some(DebugValue::U64(0xA1)));
        assert_eq!(field("mfp", "vr"), Some(DebugValue::U64(0x08)));
        assert_eq!(field("shifter", "palette15"), Some(DebugValue::U64(0)));
        assert_eq!(field("mmu", "config"), Some(DebugValue::U64(0)));
        assert!(field("scheduler", "next_event_at").is_some());
        state().lock().unwrap().instances.remove(&id);
    }

    #[test]
    fn mono_monitor_is_accepted_and_has_the_mono_frame() {
        let created = create_machine(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom(&[0x60FE]),
            }],
            options: vec![text("monitor", "mono")],
        })
        .expect("a mono monitor is created");
        let id = created.instance;
        let mut guard = state().lock().unwrap();
        let machine = guard.instances.get(&id).expect("the instance exists");
        assert_eq!(machine.machine.cycles_per_frame(), 224 * 501);
        guard.instances.remove(&id);
    }

    #[test]
    fn the_adapter_declares_three_machine_ids_with_their_options() {
        let profiles: Vec<_> = [Chipset::St, Chipset::MegaSt, Chipset::Ste]
            .into_iter()
            .map(machine_profile_for)
            .collect();
        let ids: Vec<&str> = profiles.iter().map(|p| p.machine_id.as_str()).collect();
        assert_eq!(ids, ["atari-st", "atari-mega-st", "atari-ste"]);
        let rom_text = |p: &MachineProfile| {
            p.options
                .iter()
                .find(|o| o.key == "rom")
                .map(|o| o.description.clone())
                .unwrap()
        };
        assert!(rom_text(&profiles[0]).contains("192 KB"));
        assert!(rom_text(&profiles[2]).contains("256 KB"));
    }

    #[test]
    fn an_ste_is_created_from_a_256_kb_image_and_reports_its_id() {
        let mut rom = vec![0u8; 262_144];
        rom[0..4].copy_from_slice(&0x8000u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x00E0_0030u32.to_be_bytes());
        rom[0x30..0x32].copy_from_slice(&0x60FEu16.to_be_bytes());
        let created = create_machine(MachineCreateRequest {
            machine_id: "atari-ste".to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom,
            }],
            options: Vec::new(),
        })
        .expect("an STE is created");
        assert_eq!(created.metadata.machine_id, "atari-ste");
        state().lock().unwrap().instances.remove(&created.instance);
        // An ST image is refused by the STE.
        let err = create_machine(MachineCreateRequest {
            machine_id: "atari-ste".to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom_for_st(),
            }],
            options: Vec::new(),
        })
        .expect_err("refused");
        assert!(err.contains("262144"), "{err}");
    }

    fn rom_for_st() -> Vec<u8> {
        rom(&[0x60FE])
    }
}
