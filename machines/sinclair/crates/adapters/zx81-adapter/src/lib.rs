use std::sync::{Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, DisassemblyLine};
use adapter_api::{
    BinaryBlob, BitmapExplorerDefaults, BitmapPaletteColor, CpuFamily, FnAdapter,
    ListProfilesRequest, ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter,
    MachineCapability, MachineCommand, MachineCreateRequest, MachineCreateResponse,
    MachineInstanceCallRequest, MachineInstanceCallResponse, MachineInstanceHandle,
    MachineMetadata, MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse,
    MediaKind, MediaSnapshot, REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
#[cfg(feature = "debug")]
use adapter_api::{RegisterField, RegisterSnapshot};
use machine::{AUDIO_SAMPLE_RATE, Machine, Region};
use zx81::{Display, Model, Zx81, Zx81Key};

const ADAPTER_ID: &str = "retroclawd.zx81.machine";

/// `MachineMetadata::frame_rate`: one TV frame exactly (the host paces and
/// budgets by it instead of the rounded `frame_hz`).
fn exact_frame_rate(machine: &Zx81) -> (u32, u32) {
    let rate = Machine::frame_rate(machine);
    (rate.num, rate.den)
}

fn bitmap_palette() -> Vec<BitmapPaletteColor> {
    vec![
        BitmapPaletteColor {
            name: "black".to_string(),
            rgb: [0x00, 0x00, 0x00],
        },
        BitmapPaletteColor {
            name: "white".to_string(),
            rgb: [0xFF, 0xFF, 0xFF],
        },
    ]
}

fn bitmap_defaults() -> BitmapExplorerDefaults {
    BitmapExplorerDefaults {
        address: 0x4000,
        bytes_width: 32,
        bitplanes: 1,
        zoom: 3,
    }
}
const ADAPTER_VERSION: &str = build_info::version_tag!();

static STATE: OnceLock<Mutex<AdapterState>> = OnceLock::new();

struct AdapterState {
    next_instance: MachineInstanceHandle,
    instances: adapter_api::InstanceMap<InstanceRecord>,
}

struct InstanceRecord {
    machine: Zx81,
    model: Model,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    region: String,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    paused: bool,
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    breakpoints: Vec<u64>,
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

const MACHINES: [(&str, Model); 2] = [
    ("sinclair-zx81", Model::Zx81),
    ("sinclair-zx80", Model::Zx80),
];

/// The name of a machine in messages.
fn model_name(model: Model) -> &'static str {
    match model {
        Model::Zx80 => "zx80",
        Model::Zx81 => "zx81",
    }
}

fn machine_profile(machine_id: &str, model: Model) -> MachineProfile {
    let (rom, ram_choices) = match model {
        Model::Zx80 => ("4K ZX80 ROM image", &zx81::ZX80_RAM_KB_CHOICES[..]),
        Model::Zx81 => ("8K ZX81 ROM image", &zx81::RAM_KB_CHOICES[..]),
    };
    MachineProfile {
        machine_id: machine_id.to_string(),
        display_name: format!("Sinclair {} (adapter)", model_name(model).to_uppercase()),
        cpu_family: CpuFamily::Z80,
        default_region: Some("pal".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Snapshot,
            MachineCapability::SaveState,
            MachineCapability::Debug,
        ],
        media_kinds: vec![MediaKind::Snapshot, MediaKind::Tape],
        options: vec![
            MachineOptionInfo {
                key: "rom".to_string(),
                flag: "rom".to_string(),
                short: None,
                kind: MachineOptionKind::File,
                default: None,
                required: true,
                description: rom.to_string(),
            },
            MachineOptionInfo {
                key: "ram_kb".to_string(),
                flag: "ram-kb".to_string(),
                short: None,
                kind: MachineOptionKind::Enum {
                    choices: ram_choices
                        .iter()
                        .map(|kb| kb.to_string())
                        .collect(),
                },
                default: Some(adapter_api::DebugValue::Text("1".to_string())),
                required: false,
                description:
                    "RAM installed, in K: the on-board 1K, a 2K upgrade, or a 16K/32K/48K/56K pack"
                        .to_string(),
            },
            MachineOptionInfo {
                key: "display".to_string(),
                flag: "display".to_string(),
                short: None,
                kind: MachineOptionKind::Enum {
                    choices: vec!["beam".to_string(), "memory".to_string()],
                },
                default: Some(adapter_api::DebugValue::Text("beam".to_string())),
                required: false,
                description: "How the picture is made: beam draws what the program sends to the television (hi-res and mid-frame tricks; blank while it computes in FAST), memory always decodes the display file"
                    .to_string(),
            },
            MachineOptionInfo {
                key: "fast_tape_load".to_string(),
                flag: "fast-tape-load".to_string(),
                short: None,
                kind: MachineOptionKind::Bool,
                default: Some(adapter_api::DebugValue::Bool(false)),
                required: false,
                description: "LOAD takes the data of a tape file straight into RAM once the ROM has matched the name (the real signal is 307 bit/s)"
                    .to_string(),
            },
        ],
        key_names: key_names(model),
        cpus: Vec::new(),
        axis_names: Vec::new(),
        // the ROMs take a key pressed again within 5 frames of its release for the same press, and the ZX80 makes no frames
        // while it handles one
        typing_ms: Some(match model {
            Model::Zx80 => 200,
            Model::Zx81 => 120,
        }),
    }
}

fn parse_region(region: Option<&str>) -> Result<Region, String> {
    match region.map(|s| s.to_ascii_lowercase()) {
        None => Ok(Region::Pal),
        Some(value) if value == "pal" => Ok(Region::Pal),
        Some(value) if value == "ntsc" => Ok(Region::Ntsc),
        Some(value) if value == "japan" => Ok(Region::Japan),
        Some(other) => Err(format!("unsupported region \"{other}\"")),
    }
}

fn blob<'a>(roms: &'a [BinaryBlob], key: &str) -> Option<&'a [u8]> {
    roms.iter()
        .find(|blob| blob.key.eq_ignore_ascii_case(key))
        .map(|blob| blob.bytes.as_slice())
}

fn create_machine(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    let (machine_id, model) = MACHINES
        .into_iter()
        .find(|(id, _)| req.machine_id.eq_ignore_ascii_case(id))
        .ok_or_else(|| {
            format!(
                "unsupported machine id \"{}\" (adapter supports only the zx80 and zx81)",
                req.machine_id
            )
        })?;

    let rom =
        blob(&req.roms, "rom").ok_or_else(|| "missing required binary blob: rom".to_string())?;
    let rom_size = match model {
        Model::Zx80 => zx81::ZX80_ROM_SIZE,
        Model::Zx81 => zx81::ROM_SIZE,
    };
    if rom.len() != rom_size {
        return Err(format!(
            "rom blob has wrong size: expected {rom_size} bytes, got {}",
            rom.len()
        ));
    }

    let mut ram_kb = 1usize;
    let mut fast_tape_load = false;
    let mut display = Display::Beam;
    for option in &req.options {
        match (option.key.as_str(), &option.value) {
            ("fast_tape_load", adapter_api::DebugValue::Bool(on)) => fast_tape_load = *on,
            ("display", adapter_api::DebugValue::Text(name)) => {
                display = match name.as_str() {
                    "beam" => Display::Beam,
                    "memory" => Display::Memory,
                    other => return Err(format!("unsupported display \"{other}\"")),
                }
            }
            ("ram_kb", adapter_api::DebugValue::Text(kb)) => {
                ram_kb = kb.parse().map_err(|_| {
                    format!("option \"ram_kb\" must be a number of K, got \"{kb}\"")
                })?;
            }
            (key, _) => {
                return Err(format!(
                    "unsupported machine-create option \"{key}\" for the {} adapter",
                    model_name(model)
                ));
            }
        }
    }

    let region = parse_region(req.region.as_deref())?;
    let mut state = state()
        .lock()
        .map_err(|_| "adapter state mutex poisoned".to_string())?;
    let instance = state.allocate_instance();
    let mut machine = match model {
        Model::Zx80 => Zx81::zx80(rom.to_vec(), region, ram_kb),
        Model::Zx81 => Zx81::with_ram_kb(rom.to_vec(), region, ram_kb),
    }?;
    machine.set_display(display);
    machine.set_fast_tape_load(fast_tape_load);
    let frame_rate = exact_frame_rate(&machine);
    state.instances.insert(
        instance,
        InstanceRecord {
            machine,
            model,
            region: region_name(region).to_string(),
            paused: false,
            breakpoints: Vec::new(),
        },
    );

    Ok(MachineCreateResponse {
        instance,
        metadata: MachineMetadata {
            machine_id: machine_id.to_string(),
            model: Some(model_name(model).to_string()),
            region: Some(region_name(region).to_string()),
            notes: vec!["external machine adapter v1".to_string()],
            bitmap_palette: bitmap_palette(),
            bitmap_defaults: Some(bitmap_defaults()),
            frame_rate,
            ..MachineMetadata::default()
        },
    })
}

fn region_name(region: Region) -> &'static str {
    match region {
        Region::Pal => "pal",
        Region::Ntsc => "ntsc",
        Region::Japan => "japan",
    }
}

fn option_u32(options: &[adapter_api::NamedValue], key: &str) -> Result<Option<u32>, String> {
    let Some(value) = options
        .iter()
        .find(|item| item.key.eq_ignore_ascii_case(key))
        .map(|item| &item.value)
    else {
        return Ok(None);
    };

    match value {
        adapter_api::DebugValue::U64(v) => u32::try_from(*v)
            .map(Some)
            .map_err(|_| format!("option \"{key}\" out of range for u32")),
        _ => Err(format!("option \"{key}\" must be an unsigned integer")),
    }
}

fn handle_machine_command(
    record: &mut InstanceRecord,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    match command {
        MachineCommand::GetClockHz => Ok(MachineResponse::ClockHz(record.machine.clock_hz())),
        MachineCommand::GetFrameHz => Ok(MachineResponse::FrameHz(record.machine.frame_hz())),
        MachineCommand::RequestInterrupt => {
            record.machine.request_interrupt();
            Ok(MachineResponse::Ack)
        }
        MachineCommand::Step => {
            let cycles = record.machine.step();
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
        MachineCommand::ReadMemory { address, len, .. } => {
            let bytes = (0..len)
                .map(|offset| {
                    record
                        .machine
                        .read_memory(address.wrapping_add(offset.into()))
                })
                .collect();
            Ok(MachineResponse::Memory(bytes))
        }
        // A `space` request (banked/paged poke) is a clear error here, not
        // a silent flat write -- ZX81 has no banked memory at all (1K RAM,
        // no rampack concept modeled), so honoring an unrecognized `space`
        // by writing flat memory instead would silently poke the wrong
        // place, same reasoning `c64-adapter`'s own `WriteMemory`
        // handler now uses.
        MachineCommand::WriteMemory { space: Some(_), .. } => {
            Err("banked/paged memory writes are not supported for the zx81 adapter".to_string())
        }
        MachineCommand::WriteMemory {
            address,
            bytes,
            space: None,
        }
        | MachineCommand::LoadBytes { address, bytes } => {
            let written = record.machine.load(address, &bytes);
            Ok(MachineResponse::BytesWritten(written as u32))
        }
        MachineCommand::SetPc { address } => {
            record.machine.set_pc(address);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SaveState => Ok(MachineResponse::StateBlob(record.machine.save_state())),
        MachineCommand::SaveSnapshot { extension } => match extension.to_ascii_lowercase().as_str()
        {
            "o" | "80" if record.model == Model::Zx80 => {
                Ok(MachineResponse::SnapshotBlob(record.machine.save_o()?))
            }
            other if record.model == Model::Zx80 => Err(format!(
                "unsupported snapshot save extension \".{other}\" for the zx80 (expected .o or .80)"
            )),
            "p" | "81" => {
                let snapshot = record.machine.save_p_snapshot()?;
                Ok(MachineResponse::SnapshotBlob(zx81_snapshot::write_p(
                    &snapshot,
                )))
            }
            "p81" => Err(
                "a .p81 needs a program name the emulator does not have: save a .p and add the \
                 name with `rcsnap convert game.p game.p81 --name NAME`"
                    .to_string(),
            ),
            other => Err(format!(
                "unsupported snapshot save extension \".{other}\" for zx81 adapter (expected .p or .81)"
            )),
        },
        MachineCommand::LoadState { bytes } => {
            record.machine.load_state(&bytes)?;
            Ok(MachineResponse::Ack)
        }
        MachineCommand::AttachMedia {
            slot: _,
            kind,
            name,
            bytes,
            options,
        } => {
            let _tape_speed = option_u32(&options, "tape_speed")
                .or_else(|_| option_u32(&options, "speed_multiplier"))?
                .unwrap_or(1);
            if kind == MediaKind::Tape {
                // A `.p` / `.81` played as the cassette signal `LOAD` reads; a `.p81` brings its own name, a
                // nameless file gets the file's name (letters and digits) -- `LOAD ""` takes any.
                let (tape_name, data) = match snapshot_extension(name.as_deref()).as_str() {
                    // A ZX80's file has no name on the tape.
                    "o" | "80" if record.model == Model::Zx80 => {
                        (Vec::new(), parse_o(&bytes)?.data)
                    }
                    "p" | "81" | "p81" if record.model == Model::Zx80 => {
                        return Err(ZX81_FILE.to_string());
                    }
                    "p" | "81" => (
                        zx81::tape::name_from_stem(&file_stem(name.as_deref())),
                        bytes.clone(),
                    ),
                    "p81" => {
                        let snapshot =
                            zx81_snapshot::parse_p81(&bytes).map_err(|e| e.to_string())?;
                        (snapshot.program_name_raw.unwrap_or_default(), snapshot.data)
                    }
                    // Pulse formats: the signal itself, rescaled to the ZX81's clock. Such a tape plays through `LOAD`, but
                    // the fast-load trap (which needs the file) is off.
                    "tzx" | "pzx" | "csw" | "voc" | "wav" => {
                        let extension = snapshot_extension(name.as_deref());
                        record
                            .machine
                            .load_tape(pulse_tape_for_zx81(&extension, &bytes)?);
                        return Ok(MachineResponse::Ack);
                    }
                    "o" | "80" => return Err(zx80_refusal(&bytes)),
                    other => {
                        return Err(format!(
                            "unsupported tape file for zx81 adapter: .{other} (expected .p, .81, .p81, .tzx, .pzx, .csw, .voc or .wav)"
                        ));
                    }
                };
                record.machine.load_tape_file(&tape_name, &data);
                return Ok(MachineResponse::Ack);
            }
            if kind != MediaKind::Snapshot {
                return Err(format!(
                    "unsupported media kind for zx81 adapter: {:?} (expected a snapshot or a tape)",
                    kind
                ));
            }
            let extension = snapshot_extension(name.as_deref());
            match extension.as_str() {
                "o" | "80" if record.model == Model::Zx80 => {
                    record.machine.load_o(&parse_o(&bytes)?)?;
                    Ok(MachineResponse::Ack)
                }
                "p" | "81" | "p81" if record.model == Model::Zx80 => Err(ZX81_FILE.to_string()),
                "p" | "81" => {
                    record
                        .machine
                        .load_p_snapshot(zx81_snapshot::parse_p(&bytes));
                    Ok(MachineResponse::Ack)
                }
                "p81" => {
                    let snapshot = zx81_snapshot::parse_p81(&bytes).map_err(|e| e.to_string())?;
                    record.machine.load_p_snapshot(snapshot);
                    Ok(MachineResponse::Ack)
                }
                "o" | "80" => Err(zx80_refusal(&bytes)),
                other => Err(format!(
                    "unsupported snapshot extension for zx81 adapter: .{other} (expected .p, .p81, or .81)"
                )),
            }
        }
        MachineCommand::DetachMedia { slot } => match slot {
            adapter_api::MediaSlot::Tape => {
                record.machine.eject_tape();
                Ok(MachineResponse::Ack)
            }
            other => Err(format!("detach media not implemented for slot {:?}", other)),
        },
        MachineCommand::ExportDisk { .. } | MachineCommand::MarkDiskSaved { .. } => {
            Err("unsupported: the zx81 has no writable disk".to_string())
        }
        MachineCommand::ExportTape { format } => {
            let Some(file) = record.machine.recorded_tape_file() else {
                return Ok(MachineResponse::TapeImage(None));
            };
            let image = match format.to_ascii_lowercase().as_str() {
                "o" | "80" if record.model == Model::Zx80 => file.data,
                other if record.model == Model::Zx80 => {
                    return Err(format!(
                        "unsupported tape format \"{other}\" for the zx80 (expected o or 80)"
                    ));
                }
                "p" | "81" => file.data,
                "p81" => zx81_snapshot::write_p81(&zx81_snapshot::Snapshot {
                    program_name_raw: Some(file.name),
                    data: file.data,
                })
                .map_err(|e| e.to_string())?,
                other => {
                    return Err(format!(
                        "unsupported tape format \"{other}\" for the zx81 (expected p, 81 or p81)"
                    ));
                }
            };
            Ok(MachineResponse::TapeImage(Some(image)))
        }
        MachineCommand::Freeze
        | MachineCommand::ExportCartridge
        | MachineCommand::ExportPrinter => {
            Err("unsupported: the zx81 has no freezer or writable cartridge".to_string())
        }
        MachineCommand::GetMediaSnapshot => Ok(MachineResponse::MediaSnapshot(MediaSnapshot {
            tape: None,
            disks: Vec::new(),
            cartridge: None,
        })),
        MachineCommand::SetBorder { enabled } => {
            record.machine.set_border(enabled);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::KeyEvent { key, pressed } => {
            // A combo is Shift plus a key, pressed and released together (`Plus` is Shift+K).
            let keys: Vec<Zx81Key> = match zx81_combo_from_name(record.model, &key) {
                Some(base) => vec![Zx81Key::Shift, base],
                None => zx81_key_from_name(&key).into_iter().collect(),
            };
            for key in keys {
                if pressed {
                    record.machine.press_key(key);
                } else {
                    record.machine.release_key(key);
                }
            }
            Ok(MachineResponse::Ack)
        }
        MachineCommand::MouseMotion { .. }
        | MachineCommand::MouseButton { .. }
        | MachineCommand::MouseWheel { .. } => Ok(MachineResponse::Ack),
        MachineCommand::WriteIo { port, value } => {
            record.machine.write_port(port, value);
            Ok(MachineResponse::Ack)
        }
        MachineCommand::SetPortWatches { watches } => {
            record.machine.set_port_watches(
                watches
                    .into_iter()
                    .map(|w| machine::PortWatch {
                        port: w.port,
                        mask: w.mask,
                        on_read: w.on_read,
                        on_write: w.on_write,
                    })
                    .collect(),
            );
            Ok(MachineResponse::Ack)
        }
        // the frame length is the metadata's, fixed
        MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
        MachineCommand::StepDisc { .. } => {
            Err("this machine has no list of discs to change".to_string())
        }
        MachineCommand::GetFrameRate => Err("unsupported: GetFrameRate".to_string()),
        MachineCommand::TakePortHit => Ok(MachineResponse::PortHit(
            record
                .machine
                .take_port_hit()
                .map(|hit| adapter_api::PortHitInfo {
                    port: hit.port,
                    value: hit.value,
                    write: hit.write,
                }),
        )),
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = record
                .machine
                .render_frame()
                .ok_or_else(|| "render_frame unavailable for zx81".to_string())?;
            Ok(MachineResponse::Frame { width, height, rgb })
        }
        MachineCommand::AxisEvent { .. } => Err("this machine has no analogue axes".to_string()),
        MachineCommand::DrainAudio => Ok(MachineResponse::AudioPcm {
            channels: 1,
            sample_rate: AUDIO_SAMPLE_RATE,
            samples: record.machine.drain_audio(),
        }),
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => {
            let response = handle_debug_command(record, command)?;
            Ok(MachineResponse::Debug(response))
        }
    }
}

/// A `.tzx` / `.pzx` / `.csw` / `.voc` / `.wav` as the ZX81 hears it. The parsers give pulse lengths in the Spectrum's domain --
/// `.tzx` and `.pzx` count T-states of the 3.5 MHz Spectrum, `.csw`, `.voc` and `.wav` turn seconds into cycles at 3.5469 MHz -- and
/// the ZX81's CPU runs at 3.25 MHz, so the tape is rescaled (a second of signal must stay a second of signal).
fn pulse_tape_for_zx81(extension: &str, bytes: &[u8]) -> Result<zx_tape::Tape, String> {
    const ZX81_HZ: u64 = 3_250_000;
    let (tape, from_hz) = match extension {
        "tzx" => (zx_tape::parse_tzx(bytes), 3_500_000),
        "pzx" => (zx_tape::parse_pzx(bytes), 3_500_000),
        "csw" => (zx_tape::parse_csw(bytes), 3_546_900),
        "voc" => (zx_tape::parse_voc(bytes), 3_546_900),
        "wav" => (zx_tape::parse_wav(bytes), 3_546_900),
        other => return Err(format!("not a pulse tape format: .{other}")),
    };
    Ok(tape.map_err(|e| e.to_string())?.rescaled(from_hz, ZX81_HZ))
}

/// The file name without its extension and folders (`demo` for `C:\games\demo.p`).
fn file_stem(name: Option<&str>) -> String {
    name.and_then(|n| std::path::Path::new(n).file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

const ZX81_FILE: &str = "this is a ZX81 program: run it on sinclair-zx81";

fn parse_o(bytes: &[u8]) -> Result<zx81_snapshot::Zx80Program, String> {
    zx81_snapshot::parse_o(bytes).map_err(|e| e.to_string())
}

/// Why a ZX80 `.o` program cannot run on the ZX81: its ROM does not know the ZX80's tokens or its memory layout.
fn zx80_refusal(bytes: &[u8]) -> String {
    match parse_o(bytes) {
        Ok(_) => "this is a ZX80 program: run it on sinclair-zx80".to_string(),
        Err(error) => format!("not a ZX80 .o file ({error})"),
    }
}

fn snapshot_extension(name: Option<&str>) -> String {
    if let Some(name) = name
        && let Some(ext) = name.rsplit('.').next()
    {
        return ext.to_ascii_lowercase();
    }
    "p".to_string()
}

/// Every key name this machine's `KeyEvent` accepts -- built from the same
/// tables the event handler looks names up in, so the list cannot drift.
fn key_names(model: Model) -> Vec<adapter_api::MachineKeyInfo> {
    let mut infos = adapter_api::key_infos(
        zx81_key_table()
            .iter()
            .map(|(name, _)| *name)
            .chain(zx81_combo_table(model).iter().map(|(name, _)| *name)),
    );
    adapter_api::set_key_chars(&mut infos, ZX81_CHARS);
    infos
}

/// The ASCII character each key types on a real ZX81 (its Shift legends), for the host's symbolic keyboard layout and for
/// typing text. `£` (Shift+Space) has no ASCII character, so it is a key but types nothing.
const ZX81_CHARS: &[(&str, &str)] = &[
    ("Space", " "),
    ("Period", "."),
    ("Colon", ":"),
    ("Semicolon", ";"),
    ("Question", "?"),
    ("Slash", "/"),
    ("DoubleQuote", "\""),
    ("RightParen", ")"),
    ("LeftParen", "("),
    ("Dollar", "$"),
    ("Pound", "£"),
    ("Equals", "="),
    ("Plus", "+"),
    ("Minus", "-"),
    ("Comma", ","),
    ("GreaterThan", ">"),
    ("LessThan", "<"),
    ("Asterisk", "*"),
];

/// The keys that are Shift plus another key, with the symbol each types. The pairs are read from the ZX81 ROM's own
/// shifted key table (0x00A5): Shift+Z `:`, X `;`, C `?`, V `/`, P `"`, O `)`, I `(`, U `$`, L `=`, K `+`, J `-`,
/// `.` `,`, M `>`, N `<`, B `*`, Space `£`.
///
/// The ZX80 has `"` on Y and `*` on P (its keyboard as Martin Korth's ZX documentation gives it).
fn zx81_combo_table(model: Model) -> &'static [(&'static str, Zx81Key)] {
    use Zx81Key::*;
    if model == Model::Zx80 {
        return &[
            ("Colon", Z),
            ("Semicolon", X),
            ("Question", C),
            ("Slash", V),
            ("DoubleQuote", Y),
            ("RightParen", O),
            ("LeftParen", I),
            ("Dollar", U),
            ("Equals", L),
            ("Plus", K),
            ("Minus", J),
            ("Comma", Dot),
            ("GreaterThan", M),
            ("LessThan", N),
            ("Asterisk", P),
            ("Pound", Space),
        ];
    }
    &[
        ("Colon", Z),
        ("Semicolon", X),
        ("Question", C),
        ("Slash", V),
        ("DoubleQuote", P),
        ("RightParen", O),
        ("LeftParen", I),
        ("Dollar", U),
        ("Equals", L),
        ("Plus", K),
        ("Minus", J),
        ("Comma", Dot),
        ("GreaterThan", M),
        ("LessThan", N),
        ("Asterisk", B),
        ("Pound", Space),
    ]
}

fn zx81_combo_from_name(model: Model, name: &str) -> Option<Zx81Key> {
    zx81_combo_table(model)
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, value)| *value)
}

fn zx81_key_table() -> &'static [(&'static str, Zx81Key)] {
    use Zx81Key::*;
    &[
        ("KeyA", A),
        ("KeyB", B),
        ("KeyC", C),
        ("KeyD", D),
        ("KeyE", E),
        ("KeyF", F),
        ("KeyG", G),
        ("KeyH", H),
        ("KeyI", I),
        ("KeyJ", J),
        ("KeyK", K),
        ("KeyL", L),
        ("KeyM", M),
        ("KeyN", N),
        ("KeyO", O),
        ("KeyP", P),
        ("KeyQ", Q),
        ("KeyR", R),
        ("KeyS", S),
        ("KeyT", T),
        ("KeyU", U),
        ("KeyV", V),
        ("KeyW", W),
        ("KeyX", X),
        ("KeyY", Y),
        ("KeyZ", Z),
        ("Digit0", Digit0),
        ("Digit1", Digit1),
        ("Digit2", Digit2),
        ("Digit3", Digit3),
        ("Digit4", Digit4),
        ("Digit5", Digit5),
        ("Digit6", Digit6),
        ("Digit7", Digit7),
        ("Digit8", Digit8),
        ("Digit9", Digit9),
        ("Space", Space),
        ("Period", Dot),
        ("Enter", Enter),
        ("ShiftLeft", Shift),
        ("ShiftRight", Shift),
        ("ArrowLeft", Digit5),
        ("ArrowDown", Digit6),
        ("ArrowUp", Digit7),
        ("ArrowRight", Digit8),
    ]
}

fn zx81_key_from_name(name: &str) -> Option<Zx81Key> {
    zx81_key_table()
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, value)| *value)
}

#[cfg(feature = "debug")]
fn register_snapshot(registers: Vec<(&'static str, u64)>) -> RegisterSnapshot {
    let registers = registers
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "main".to_string(),
            name: name.to_string(),
            value,
            width_bits: inferred_width_bits(value),
        })
        .collect();

    RegisterSnapshot {
        cpu_family: CpuFamily::Z80,
        registers,
        flags: Vec::new(),
    }
}

#[cfg(feature = "debug")]
fn inferred_width_bits(value: u64) -> u16 {
    if value <= 0xFF {
        8
    } else if value <= 0xFFFF {
        16
    } else if value <= 0xFFFF_FFFF {
        32
    } else {
        64
    }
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
                .enable(&zx81::LOG_CHIPS, &chips)?;
            Ok(DebugResponse::Ack)
        }
        #[cfg(feature = "debug")]
        DebugCommand::TakeWriteLog => Ok(DebugResponse::WriteLog(
            record.machine.write_log_mut().take(),
        )),
        #[cfg(feature = "debug")]
        DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
            zx81::LOG_CHIPS.map(str::to_string).to_vec(),
        )),
        #[cfg(not(feature = "debug"))]
        DebugCommand::SetWriteLog { .. }
        | DebugCommand::TakeWriteLog
        | DebugCommand::WriteLogChips => Err("no write log in this build".to_string()),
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
        DebugCommand::GetRegisters => Ok(DebugResponse::Registers(register_snapshot(
            record.machine.registers(),
        ))),
        DebugCommand::SetRegister { name, value } => {
            record.machine.set_register(&name, value)?;
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetAddressSpaces => {
            Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                name: "main".to_string(),
                addr_width_bits: 16,
                bank_context: Vec::new(),
            }]))
        }
        DebugCommand::ReadMemory { address, len, .. } => {
            let bytes = (0..len)
                .map(|offset| {
                    record
                        .machine
                        .read_memory(address.wrapping_add(offset.into()))
                })
                .collect();
            Ok(DebugResponse::Memory(bytes))
        }
        DebugCommand::WriteMemory { address, bytes, .. } => {
            record.machine.load(address, &bytes);
            Ok(DebugResponse::Ack)
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let mut cursor = start.unwrap_or(record.machine.pc());
            let mut out = Vec::with_capacity(lines as usize);
            for _ in 0..lines {
                let raw: Vec<u8> = (0..4u16)
                    .map(|offset| {
                        record
                            .machine
                            .read_memory(cursor.wrapping_add(offset.into()))
                    })
                    .collect();
                let (text, consumed) = z80::disassemble::disassemble(&raw);
                let consumed = consumed.clamp(1, 4);
                out.push(DisassemblyLine {
                    address: cursor,
                    bytes: raw[..consumed].to_vec(),
                    text,
                });
                cursor = cursor.wrapping_add((consumed as u16).into());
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
                .map(|(id, fields)| ChipSnapshot::new(id, fields))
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
        DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(MachineMetadata {
            machine_id: "sinclair-zx81".to_string(),
            model: Some("zx81".to_string()),
            region: Some(record.region.clone()),
            notes: vec!["external machine adapter v1".to_string()],
            bitmap_palette: bitmap_palette(),
            bitmap_defaults: Some(bitmap_defaults()),
            frame_rate: exact_frame_rate(&record.machine),
            ..MachineMetadata::default()
        })),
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
                .map(|(id, model)| machine_profile(id, model))
                .to_vec(),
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
        // A crashed machine idles like a halted CPU; 0 would spin the host.
        return 4;
    }
    adapter_api::guard::guarded("step", 4, || adapter_step_inner(instance))
}

fn adapter_step_inner(instance: MachineInstanceHandle) -> u32 {
    let Ok(mut state) = state().lock() else {
        return 0;
    };
    match state.instances.get_mut(&instance) {
        Some(record) => record.machine.step(),
        None => 0,
    }
}

fn adapter_halted_v1(instance: MachineInstanceHandle) -> u8 {
    if adapter_api::guard::has_crashed() {
        return 1;
    }
    adapter_api::guard::guarded("halted", 1, || adapter_halted_inner(instance))
}

fn adapter_halted_inner(instance: MachineInstanceHandle) -> u8 {
    let Ok(state) = state().lock() else {
        return 1;
    };
    match state.instances.get(&instance) {
        Some(record) => u8::from(record.machine.halted()),
        None => 1,
    }
}

fn adapter_pc_wide_v1(instance: MachineInstanceHandle) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || adapter_pc_inner(instance))
}

fn adapter_pc_inner(instance: MachineInstanceHandle) -> u64 {
    let Ok(state) = state().lock() else {
        return 0;
    };
    match state.instances.get(&instance) {
        Some(record) => record.machine.pc(),
        None => 0,
    }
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

    // Byte-level shims over the typed functions, so these tests still check what a message looks like serialised.
    use adapter_api::testkit::{RcCallResult, RcSlice, RcStatus, StatusCode};

    fn adapter_list_profiles_v1(req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes()).and_then(adapter_list_profiles),
        )
    }

    fn adapter_create_instance_v1(req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes()).and_then(adapter_create_instance),
        )
    }

    fn adapter_destroy_instance_v1(instance: MachineInstanceHandle) -> RcStatus {
        RcStatus {
            code: u32::from(adapter_destroy_instance(instance).is_err()),
        }
    }

    fn adapter_instance_call_v1(instance: MachineInstanceHandle, req: RcSlice) -> RcCallResult {
        RcCallResult::of(
            adapter_api::decode_message(req.as_bytes())
                .and_then(|request| adapter_instance_call(instance, request)),
        )
    }
    #[test]
    fn key_names_list_everything_the_key_event_path_accepts() {
        let names = key_names(Model::Zx81);
        let listed: Vec<&str> = names.iter().map(|k| k.name.as_str()).collect();
        for expected in ["KeyA", "Digit0", "Space", "Enter", "ShiftLeft", "ArrowUp"] {
            assert!(
                listed.contains(&expected),
                "{expected} missing from {listed:?}"
            );
        }
        // Unique (ignoring case/underscores), and each entry matches its own name.
        let mut seen = std::collections::HashSet::new();
        for key in &names {
            assert!(
                seen.insert(adapter_api::normalize_key_name(&key.name)),
                "{}",
                key.name
            );
            assert!(key.matches(&key.name));
        }
        // The free aliases work: `a` finds KeyA.
        assert!(names.iter().any(|k| k.name == "KeyA" && k.matches("a")));
    }

    #[test]
    fn the_dot_key_and_the_shifted_symbols_are_named_and_typable() {
        // The ZX81 has 40 keys; the `.` key was missing from the list for a long time.
        assert_eq!(zx81_key_from_name("Period"), Some(Zx81Key::Dot));
        // Shift plus a key, per the ROM's shifted key table (0x00A5): `+` is Shift+K, `*` Shift+B, `"` Shift+P, ...
        for (name, key) in [
            ("Plus", Zx81Key::K),
            ("Asterisk", Zx81Key::B),
            ("DoubleQuote", Zx81Key::P),
            ("Colon", Zx81Key::Z),
            ("Equals", Zx81Key::L),
            ("Comma", Zx81Key::Dot),
        ] {
            assert_eq!(zx81_combo_from_name(Model::Zx81, name), Some(key), "{name}");
        }
        assert_eq!(
            zx81_combo_from_name(Model::Zx81, "Period"),
            None,
            "Period is a key, not a combo"
        );
        // Every combo and every typed character is a listed key, each character belongs to one key, and the
        // characters type what their names say.
        let names = key_names(Model::Zx81);
        for (name, _) in zx81_combo_table(Model::Zx81) {
            assert!(names.iter().any(|k| k.name == *name), "{name}");
        }
        let mut typed = std::collections::HashSet::new();
        for (name, chars) in ZX81_CHARS {
            assert!(names.iter().any(|k| k.name == *name), "{name}");
            assert!(typed.insert(*chars), "{chars:?} typed by two keys");
        }
        for symbol in "+-*/=()<>:;?,.\"$ ".chars() {
            assert!(
                typed.contains(symbol.to_string().as_str()),
                "{symbol:?} cannot be typed"
            );
        }
    }

    use super::*;

    fn payload(result: RcCallResult) -> Vec<u8> {
        assert_eq!(result.status.code, StatusCode::Ok as u32);
        // SAFETY: tests consume payload exactly once.
        result.payload.into_vec()
    }

    fn zx81_request() -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: "sinclair-zx81".to_string(),
            region: Some("pal".to_string()),
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: vec![0; zx81::ROM_SIZE],
            }],
            options: Vec::new(),
        }
    }

    #[test]
    fn list_profiles_returns_zx81_profile() {
        let req = adapter_api::ListProfilesRequest {
            include_experimental: false,
        };
        let req_bytes = adapter_api::encode_message(&req).expect("encode request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let result = { adapter_list_profiles_v1(RcSlice::from_bytes(&req_bytes)) };
        let bytes = payload(result);
        let response: adapter_api::ListProfilesResponse =
            adapter_api::decode_message(&bytes).expect("decode response");
        assert_eq!(response.profiles.len(), 2);
        assert_eq!(response.profiles[0].machine_id, "sinclair-zx81");
    }

    #[test]
    fn create_instance_and_get_pc_round_trip() {
        let create_req = adapter_api::encode_message(&zx81_request()).expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create_payload = payload(create_result);
        let create: MachineCreateResponse =
            adapter_api::decode_message(&create_payload).expect("decode create response");

        let call_req = MachineInstanceCallRequest {
            command: MachineCommand::GetPc,
        };
        let call_req_bytes = adapter_api::encode_message(&call_req).expect("encode call request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let call_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&call_req_bytes)) };
        let call_payload = payload(call_result);
        let call: MachineInstanceCallResponse =
            adapter_api::decode_message(&call_payload).expect("decode call response");

        assert_eq!(call.response, MachineResponse::Pc(0));

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }

    /// A banked/paged poke (`WriteMemory` with a `space` set) must be a
    /// clear error, not a silent flat write -- ZX81 has no banked memory
    /// at all, so silently ignoring `space` (as an earlier version of this
    /// handler did) would poke the wrong place without telling the caller.
    #[test]
    fn write_memory_with_a_space_is_a_clear_error() {
        let create_req = adapter_api::encode_message(&zx81_request()).expect("encode create req");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let create_result = { adapter_create_instance_v1(RcSlice::from_bytes(&create_req)) };
        let create: MachineCreateResponse =
            adapter_api::decode_message(&payload(create_result)).expect("decode create response");

        let write_req = MachineInstanceCallRequest {
            command: MachineCommand::WriteMemory {
                address: 0x4009,
                bytes: vec![0x42],
                space: Some("ram-bank:1".to_string()),
            },
        };
        let write_bytes = adapter_api::encode_message(&write_req).expect("encode write request");
        // SAFETY: test shim over `adapter_api::testkit`; the request bytes outlive the call.
        let write_result =
            { adapter_instance_call_v1(create.instance, RcSlice::from_bytes(&write_bytes)) };
        assert_ne!(write_result.status.code, StatusCode::Ok as u32);

        // SAFETY: instance handle came from create response above.
        let status = { adapter_destroy_instance_v1(create.instance) };
        assert!(status.is_ok());
    }

    /// `firmware.toml` (next to the adapter's `Cargo.toml`) tells `--firmware auto` which file fills which machine
    /// option. An entry naming an option this adapter does not declare as a file option can never apply: this is
    /// exactly how the C64/C128 manifest once matched nothing (`rom_kernal` against the declared `kernal`).
    #[test]
    fn firmware_toml_names_only_file_options_the_adapter_declares() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../firmware.toml");
        let text = std::fs::read_to_string(path).expect("the adapter's firmware.toml");
        let manifest: toml::Value = text.parse().expect("firmware.toml is valid TOML");
        let profiles = MACHINES.map(|(id, model)| machine_profile(id, model));
        let mut checked = 0;
        for entry in manifest["rom"].as_array().expect("[[rom]] entries") {
            let option = entry["option"].as_str().expect("option = \"..\"");
            for machine in entry["machines"].as_array().expect("machines = [..]") {
                let id = machine.as_str().expect("a machine id");
                // Another adapter of the adapter serves the machines this one does not.
                let Some(profile) = profiles.iter().find(|p| p.machine_id == id) else {
                    continue;
                };
                let declared: Vec<&str> = profile
                    .options
                    .iter()
                    .filter(|o| o.kind == adapter_api::MachineOptionKind::File)
                    .map(|o| o.key.as_str())
                    .collect();
                assert!(
                    declared.contains(&option),
                    "firmware.toml: \"{}\" names option \"{option}\" for {id}, which declares the file options {declared:?}",
                    entry["label"].as_str().unwrap_or("?")
                );
                checked += 1;
            }
        }
        assert!(
            checked > 0,
            "no firmware.toml entry applies to this adapter's machines"
        );
    }

    #[test]
    fn pulse_tapes_are_rescaled_to_the_zx81_clock() {
        // One second of signal in the clock each parser counts in: a .tzx in 3.5 MHz T-states (a pause block would use ms),
        // a .voc in seconds at 3.5469 MHz. Both must come out as one second of the ZX81's 3.25 MHz.
        let pulses = |hz: u32| {
            zx_tape::Tape::from_pulses([
                zx_tape::Pulse {
                    cycles: hz / 2,
                    level: true,
                },
                zx_tape::Pulse {
                    cycles: hz / 2,
                    level: false,
                },
            ])
        };
        let tzx = zx_tape::write_tzx(&pulses(3_500_000));
        let tape = pulse_tape_for_zx81("tzx", &tzx).unwrap();
        let cycles = tape.total_cycles() as i64;
        assert!((cycles - 3_250_000).abs() < 16_250, "tzx: {cycles}");

        let voc = zx_tape::write_voc(&pulses(3_546_900), 44_100).unwrap();
        let tape = pulse_tape_for_zx81("voc", &voc).unwrap();
        let cycles = tape.total_cycles() as i64;
        assert!((cycles - 3_250_000).abs() < 32_500, "voc: {cycles}");

        // A .wav of one second (a half second high, a half low at 10 kHz, 16-bit) is read in the same domain as a .voc.
        let samples: Vec<u8> = (0..10_000)
            .flat_map(|i| (if i < 5_000 { 20_000i16 } else { -20_000i16 }).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt      ");
        wav.extend_from_slice(&10_000u32.to_le_bytes());
        wav.extend_from_slice(&20_000u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
        wav.extend_from_slice(&samples);
        let cycles = pulse_tape_for_zx81("wav", &wav).unwrap().total_cycles() as i64;
        assert!((cycles - 3_250_000).abs() < 3_250, "wav: {cycles}");

        assert!(pulse_tape_for_zx81("mp3", &[]).is_err());
    }

    #[test]
    fn a_zx80_o_file_is_named_and_refused_rather_than_loaded_as_a_zx81_program() {
        let mut o = vec![0u8; 0x30];
        o[0x0A..0x0C].copy_from_slice(&0x4030u16.to_le_bytes());
        let message = zx80_refusal(&o);
        assert!(
            message.contains("ZX80 program") && message.contains("sinclair-zx80"),
            "{message}"
        );
        assert!(zx80_refusal(&[1, 2, 3]).contains("not a ZX80 .o file"));
    }
}
