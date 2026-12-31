use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(feature = "debug")]
use adapter_api::{BinaryBlob, ChipSnapshot};
#[cfg(feature = "debug")]
use adapter_api::{CpuFamily, DebugCommand, DebugResponse};
use adapter_api::{
    DebugValue, HostMouseButton, ListProfilesRequest, ListProfilesResponse,
    MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability, MachineCommand,
    MachineCreateRequest, MachineCreateResponse, MachineDebugCapability,
    MachineInstanceCallRequest, MachineInstanceCallResponse, MachineInstanceHandle,
    MachineMetadata, MachineProfile, MachineResponse, MediaKind, MediaSlot, NamedValue,
    PortHitInfo, PortWatchSpec, REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use machine::{AUDIO_SAMPLE_RATE, Addr, Machine};

#[cfg(feature = "debug")]
static REGISTER_LABELS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
static RUNTIME_CATALOG: OnceLock<Result<RuntimeCatalog, String>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeDebugSnapshot {
    pub machine: String,
    pub attached: bool,
    pub motor_on: Option<bool>,
    pub position: usize,
    pub events: usize,
    pub playing: bool,
    pub finished: bool,
    pub speed_multiplier: u32,
    pub ear_bit: Option<bool>,
    pub cycles_until_next_edge: Option<u64>,
    pub spin_down_cycles: Option<u32>,
}

/// Machine-agnostic overlay telemetry for the on-screen `--show-overlay`
/// GUI panel -- populated from the generic `chip_id: "overlay"`
/// `ChipSnapshot` every conformant machine adapter may expose (see each
/// `*-adapter`'s own `generic_overlay_chip_snapshot`). Every field is
/// `None`/empty rather than a placeholder when a machine/model has
/// nothing to report -- e.g. `zx81` never emits this chip at all, `c64`
/// only ever sets `memory_summary`. The `--debug` diagnostic log and
/// `get-paging-state` (ZRCP) instead read the same `"overlay"` chip's raw
/// `fields`/`blobs` directly via `overlay_diagnostic_snapshot` below --
/// no fixed struct shape, so a machine that adds a new overlay field (CPC's
/// richer PPI/keyboard/PSG/tape/disk counters included) needs no host
/// change to have it show up there too.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OverlayDebugSnapshot {
    pub memory_summary: Option<String>,
    pub fdc_phase: Option<String>,
    pub disk_motor: Option<bool>,
    pub tape_motor: Option<bool>,
    /// Tape playback position, in real `zx_tape::Tape` events (not
    /// bytes), and the tape's total event count -- lets the tape overlay
    /// panel show real progress (`pos/total`) and, more importantly for
    /// stall diagnosis, whether it's advancing at all between refreshes.
    pub tape_position: Option<u64>,
    pub tape_total: Option<u64>,
    /// T-states remaining until the EAR line's next level change -- a
    /// second, finer-grained stall signal than `tape_position` (position
    /// only advances once per whole tape *event*, this counts down every
    /// tick within one).
    pub tape_edge_cycles: Option<u64>,
    pub tape_waveform: Vec<u8>,
    /// Recent completed EAR-line pulse widths (T-states), oldest first --
    /// the actual "is this tape decoding real bits" signal: compare
    /// against the standard ROM protocol's known-good widths (pilot
    /// ~2168T, sync ~667/735T, bit0 ~855T, bit1 ~1710T, all cited in the
    /// producing crates' own doc comments).
    pub tape_pulse_widths: Vec<u16>,
}

#[derive(Debug, Clone)]
pub struct StartupAdapterReport {
    pub adapter_id: String,
    pub adapter_version: String,
    pub source: String,
    pub machine_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StartupReport {
    pub adapters: Vec<StartupAdapterReport>,
    pub profiles: Vec<MachineProfile>,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
struct HostedBackend {
    adapter: Arc<AdapterBackend>,
}

/// What to do with a modified disk image when the machine goes away.
///
/// Guest writes always land in the emulated medium; they only reach the
/// host filesystem through this policy, so a session can never overwrite a
/// user's disk file unless they asked for exactly that
/// (`--disk-save`/`--disk-writeback`).
#[derive(Debug, Clone, Default)]
pub struct DiskExitPolicy {
    /// Where to write the modified image; `None` means don't write, warn.
    pub save_to: Option<PathBuf>,
}

/// Where to write the cassette recording when the machine goes away (set by
/// `--tape-save`). The format is the file's extension: `cdt`/`tzx`/`voc` (CPC) or `tap` (C64).
#[derive(Debug, Clone)]
pub struct TapeExitPolicy {
    pub save_to: PathBuf,
    pub format: String,
}

/// Where to write a programmed EasyFlash cartridge (`--cartridge-save`) when
/// the machine goes away; `None` target means warn instead.
#[derive(Debug, Clone, Default)]
pub struct CartridgeExitPolicy {
    pub save_to: Option<PathBuf>,
}

pub struct HostedMachine {
    backend: HostedBackend,
    instance: MachineInstanceHandle,
    machine_id: String,
    metadata: MachineMetadata,
    /// Per drive (A, B): set once a disk is attached; acted on when the machine is dropped
    /// (end of a headless run, or when the GUI's emulation thread ends).
    /// Never cloned: a run-ahead clone must not write the user's file.
    disk_exit: [Option<DiskExitPolicy>; 2],
    /// Where each ACSI hard disk (target, file) goes at exit (`--acsi-save`); never cloned either.
    acsi_exit: Vec<(u8, PathBuf)>,
    /// Like `disk_exit`, for a cassette recording; never cloned either.
    tape_exit: Option<TapeExitPolicy>,
    /// Like `disk_exit`, for a flashed cartridge; never cloned either.
    cartridge_exit: Option<CartridgeExitPolicy>,
    /// Where the serial-bus printer's text is written at exit.
    printer_out: Option<PathBuf>,
    /// `--log-writes`; never cloned either.
    #[cfg(feature = "debug")]
    write_log: Option<crate::write_log::WriteLogSink>,
    /// The layers a debugger keeps out of the picture; told to the machine again after what may replace its video chip.
    #[cfg(feature = "debug")]
    hidden_layers: Vec<String>,
    /// False once the machine has not answered `GetFrameRate`: its frame is the metadata's, and it is not asked again.
    reports_frame: std::cell::Cell<bool>,
    /// The machine said a frame of its own ended in an instruction since `take_frame_end` (`MachineAdapter::step_frame`).
    frame_end: bool,
    /// It has said so at least once: the host's frames end there, the clock budget only a safety limit.
    ends_frames: bool,
}

impl Clone for HostedMachine {
    fn clone(&self) -> Self {
        let instance = self
            .backend
            .clone_instance(self.instance)
            .expect("cloning hosted machine instance should succeed");
        let clone = Self {
            backend: self.backend.clone(),
            instance,
            machine_id: self.machine_id.clone(),
            metadata: self.metadata.clone(),
            disk_exit: [None, None],
            acsi_exit: Vec::new(),
            tape_exit: None,
            cartridge_exit: None,
            printer_out: None,
            #[cfg(feature = "debug")]
            write_log: None,
            #[cfg(feature = "debug")]
            hidden_layers: self.hidden_layers.clone(),
            reports_frame: self.reports_frame.clone(),
            frame_end: false,
            ends_frames: self.ends_frames,
        };
        clone.hide_layers_again();
        clone
    }
}

impl Drop for HostedMachine {
    fn drop(&mut self) {
        self.finish_disk_on_exit();
        self.finish_tape_on_exit();
        self.finish_cartridge_on_exit();
        self.finish_printer_on_exit();
        let _ = self.backend.destroy_instance(self.instance);
    }
}

/// Where a disk image can go when `path` was asked for: a Commodore disk with raw tracks (`.g64`) and one with sectors
/// only cannot stand in for each other, so an image of the other kind gets its own extension added to the name.
pub fn disk_file_for(path: &Path, image: &[u8]) -> PathBuf {
    let extension = path.extension().map(|e| e.to_ascii_lowercase());
    let named = |name: &str| extension.as_deref().is_some_and(|e| e == name);
    let mut out = path.as_os_str().to_owned();
    match image.starts_with(b"GCR-1541") {
        true if !named("g64") => out.push(".g64"),
        false if named("g64") || named("nib") => out.push(".d64"),
        _ => {}
    }
    PathBuf::from(out)
}

/// Writes `bytes` to `path` via a sibling temp file and a rename, so an
/// interrupted write can never leave a truncated disk image behind.
pub fn write_file_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

#[cfg(feature = "debug")]
fn intern_register_label(label: &str) -> &'static str {
    let labels = REGISTER_LABELS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut labels = labels.lock().unwrap();
    if let Some(existing) = labels.get(label) {
        return existing;
    }
    let leaked: &'static str = Box::leak(label.to_string().into_boxed_str());
    labels.insert(leaked.to_string(), leaked);
    leaked
}

/// One machine adapter, linked into the program.
struct AdapterBackend {
    adapter: &'static dyn MachineAdapter,
    /// What each instance was created from (shared by its copies: the request holds the media).
    templates: Mutex<HashMap<MachineInstanceHandle, Arc<MachineCreateRequest>>>,
    adapter_id: String,
    adapter_version: String,
    source: String,
}

impl AdapterBackend {
    fn new(adapter: &'static dyn MachineAdapter) -> Self {
        Self {
            adapter,
            templates: Mutex::new(HashMap::new()),
            adapter_id: adapter.id().to_string(),
            adapter_version: adapter.version().to_string(),
            source: "built in".to_string(),
        }
    }

    fn list_profiles(&self, req: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
        self.adapter.list_profiles(req)
    }

    fn create_instance(&self, req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
        let response = self.adapter.create_instance(req.clone())?;
        let mut templates = self.templates.lock().unwrap();
        templates.insert(response.instance, Arc::new(req));
        Ok(response)
    }

    fn destroy_instance(&self, instance: MachineInstanceHandle) -> Result<(), String> {
        let mut templates = self.templates.lock().unwrap();
        templates.remove(&instance);
        self.adapter.destroy_instance(instance)
    }

    fn instance_call(
        &self,
        instance: MachineInstanceHandle,
        req: MachineInstanceCallRequest,
    ) -> Result<MachineInstanceCallResponse, String> {
        self.adapter.instance_call(instance, req)
    }

    fn step_frame_fast(&self, instance: MachineInstanceHandle) -> (u32, bool) {
        self.adapter.step_frame(instance)
    }

    fn halted_fast(&self, instance: MachineInstanceHandle) -> bool {
        self.adapter.halted(instance)
    }

    fn pc_fast(&self, instance: MachineInstanceHandle) -> u64 {
        self.adapter.pc(instance)
    }

    fn clone_instance(
        &self,
        instance: MachineInstanceHandle,
    ) -> Result<MachineInstanceHandle, String> {
        if let Some(copy) = self.adapter.clone_instance(instance) {
            let copy = copy?;
            let mut templates = self.templates.lock().unwrap();
            if let Some(request) = templates.get(&instance).cloned() {
                templates.insert(copy, request);
            }
            return Ok(copy);
        }
        let request = {
            let templates = self.templates.lock().unwrap();
            templates
                .get(&instance)
                .map(|r| (**r).clone())
                .ok_or_else(|| format!("cannot clone unknown adapter instance handle {instance}"))?
        };

        let saved = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::SaveState,
            },
        )?;
        let bytes = match saved.response {
            MachineResponse::StateBlob(bytes) => bytes,
            other => {
                return Err(format!("clone requires state blob response, got {other:?}"));
            }
        };

        let created = self.create_instance(request)?;
        let new_instance = created.instance;
        match self.instance_call(
            new_instance,
            MachineInstanceCallRequest {
                command: MachineCommand::LoadState { bytes },
            },
        ) {
            Ok(MachineInstanceCallResponse {
                response: MachineResponse::Ack,
            }) => Ok(new_instance),
            Ok(other) => {
                let _ = self.destroy_instance(new_instance);
                Err(format!(
                    "clone restore expected Ack from LoadState, got {:?}",
                    other.response
                ))
            }
            Err(e) => {
                let _ = self.destroy_instance(new_instance);
                Err(format!("clone restore failed: {e}"))
            }
        }
    }
}

#[derive(Debug, Clone)]
struct LoadedAdapterSummary {
    adapter_id: String,
    adapter_version: String,
    source: String,
    machine_ids: Vec<String>,
}

struct RuntimeCatalog {
    adapters: Vec<LoadedAdapterSummary>,
    profiles: Vec<MachineProfile>,
    machine_backends: HashMap<String, Arc<AdapterBackend>>,
    warnings: Vec<String>,
}

fn debug_capability_label(capability: MachineDebugCapability) -> &'static str {
    match capability {
        MachineDebugCapability::PauseResume => "pause/resume",
        MachineDebugCapability::StepInstruction => "step instruction",
        MachineDebugCapability::Breakpoints => "breakpoints",
        MachineDebugCapability::Registers => "register snapshots",
        MachineDebugCapability::AddressSpaces => "address-space metadata",
        MachineDebugCapability::MemoryRead => "memory read",
        MachineDebugCapability::MemoryWrite => "memory write",
        MachineDebugCapability::Disassembly => "disassembly",
        MachineDebugCapability::MachineMetadata => "machine metadata",
        MachineDebugCapability::MediaSnapshot => "media snapshot",
        MachineDebugCapability::ChipSnapshots => "chip snapshots",
    }
}

#[cfg(feature = "debug")]
fn chip_snapshot<'a>(snapshots: &'a [ChipSnapshot], chip_id: &str) -> Option<&'a ChipSnapshot> {
    snapshots
        .iter()
        .find(|snap| snap.chip_id.eq_ignore_ascii_case(chip_id))
}

#[cfg(feature = "debug")]
fn chip_field<'a>(fields: &'a [NamedValue], key: &str) -> Option<&'a DebugValue> {
    fields
        .iter()
        .find(|field| field.key.eq_ignore_ascii_case(key))
        .map(|field| &field.value)
}

#[cfg(feature = "debug")]
fn chip_field_u64(fields: &[NamedValue], key: &str) -> Option<u64> {
    match chip_field(fields, key)? {
        DebugValue::U64(v) => Some(*v),
        DebugValue::I64(v) => u64::try_from(*v).ok(),
        _ => None,
    }
}

#[cfg(feature = "debug")]
fn chip_field_text(fields: &[NamedValue], key: &str) -> Option<String> {
    match chip_field(fields, key)? {
        DebugValue::Text(v) => Some(v.clone()),
        _ => None,
    }
}

#[cfg(feature = "debug")]
fn chip_field_bool(fields: &[NamedValue], key: &str) -> Option<bool> {
    match chip_field(fields, key)? {
        DebugValue::Bool(v) => Some(*v),
        _ => None,
    }
}

#[cfg(feature = "debug")]
fn chip_blob_bytes(blobs: &[BinaryBlob], key: &str) -> Option<Vec<u8>> {
    blobs
        .iter()
        .find(|blob| blob.key.eq_ignore_ascii_case(key))
        .map(|blob| blob.bytes.clone())
}

#[cfg(feature = "debug")]
/// Decodes a blob encoding a sequence of little-endian `u16` values (used
/// by `tape_pulse_widths` -- see each `*-adapter`'s own
/// `generic_overlay_chip_snapshot` for the producing side). A trailing
/// odd byte (malformed/truncated blob) is dropped rather than erroring --
/// this is diagnostic-only overlay data, not a protocol correctness
/// concern worth failing a whole snapshot fetch over.
fn chip_blob_u16_pairs(blobs: &[BinaryBlob], key: &str) -> Vec<u16> {
    let Some(bytes) = chip_blob_bytes(blobs, key) else {
        return Vec::new();
    };
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect()
}

fn validate_profile_contract_with_version(
    profile: &MachineProfile,
    adapter_id: &str,
    adapter_version: &str,
    source: &str,
    host_contract_version: u16,
) -> Result<Option<String>, String> {
    if profile.contract_version != host_contract_version {
        return Err(format!(
            "machine profile contract mismatch for {} from {} ({}@{}): host={}, adapter={}",
            profile.machine_id,
            source,
            adapter_id,
            adapter_version,
            host_contract_version,
            profile.contract_version
        ));
    }

    let has_debug = profile.capabilities.contains(&MachineCapability::Debug);
    if !has_debug {
        if profile.debug_capabilities.is_empty() {
            return Ok(None);
        }
        return Ok(Some(format!(
            "profile {} declares debug capability table but is missing MachineCapability::Debug",
            profile.machine_id
        )));
    }

    let supported: HashSet<MachineDebugCapability> =
        profile.debug_capabilities.iter().copied().collect();
    let missing: Vec<MachineDebugCapability> = REQUIRED_MACHINE_DEBUG_CAPABILITIES
        .iter()
        .copied()
        .filter(|required| !supported.contains(required))
        .collect();
    if missing.is_empty() {
        return Ok(None);
    }

    let missing_labels = missing
        .iter()
        .map(|capability| debug_capability_label(*capability))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "profile {} from {} ({}@{}) is missing required debug contract capabilities: {}",
        profile.machine_id, source, adapter_id, adapter_version, missing_labels
    ))
}

fn validate_profile_contract(
    profile: &MachineProfile,
    adapter_id: &str,
    adapter_version: &str,
    source: &str,
) -> Result<Option<String>, String> {
    validate_profile_contract_with_version(
        profile,
        adapter_id,
        adapter_version,
        source,
        MACHINE_PROFILE_CONTRACT_VERSION,
    )
}

/// The machine adapters linked into this program: the ones the build selected, plus the stub
/// machine in this program's own unit tests.
fn linked_adapters() -> Vec<&'static dyn MachineAdapter> {
    #[allow(unused_mut)]
    let mut adapters: Vec<&'static dyn MachineAdapter> = crate::adapters::all();
    #[cfg(test)]
    adapters.push(test_adapter_impl::adapter());
    adapters
}

type LoadedBackends = (
    Vec<LoadedAdapterSummary>,
    Vec<MachineProfile>,
    HashMap<String, Arc<AdapterBackend>>,
    Vec<String>,
);

fn load_backends(adapters: Vec<&'static dyn MachineAdapter>) -> Result<LoadedBackends, String> {
    let mut summaries = Vec::new();
    let mut profiles = Vec::new();
    let mut machine_backends: HashMap<String, Arc<AdapterBackend>> = HashMap::new();
    let mut warnings = Vec::new();

    for adapter in adapters {
        let backend = Arc::new(AdapterBackend::new(adapter));
        let adapter_id = backend.adapter_id.clone();
        let adapter_version = backend.adapter_version.clone();
        let source = backend.source.clone();

        let response = match backend.list_profiles(ListProfilesRequest {
            include_experimental: false,
        }) {
            Ok(response) => response,
            Err(error) => {
                warnings.push(format!(
                    "skip {adapter_id}@{adapter_version}: list_profiles failed: {error}"
                ));
                continue;
            }
        };

        let mut machine_ids = Vec::new();
        for profile in response.profiles {
            if !crate::adapters::offered(&profile.machine_id) {
                continue;
            }
            if let Some(warning) =
                validate_profile_contract(&profile, &adapter_id, &adapter_version, &source)?
            {
                warnings.push(warning);
            }
            let machine_id = profile.machine_id.clone();
            if let Some(existing) = machine_backends.get(&machine_id) {
                return Err(format!(
                    "duplicate machine id \"{machine_id}\": adapter {} also provides it",
                    existing.adapter_id
                ));
            }
            machine_ids.push(machine_id.clone());
            machine_backends.insert(machine_id, backend.clone());
            profiles.push(profile);
        }

        summaries.push(LoadedAdapterSummary {
            adapter_id,
            adapter_version,
            source,
            machine_ids,
        });
    }

    Ok((summaries, profiles, machine_backends, warnings))
}

fn discover_runtime_catalog() -> Result<RuntimeCatalog, String> {
    let (mut adapters, mut profiles, machine_backends, warnings) =
        load_backends(linked_adapters())?;

    if profiles.is_empty() {
        let mut message =
            "no machines are built into this program (build with at least one machine adapter feature)"
                .to_string();
        if !warnings.is_empty() {
            message.push_str("; probe errors:\n");
            message.push_str(&warnings.join("\n"));
        }
        return Err(message);
    }

    profiles.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
    adapters.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));

    Ok(RuntimeCatalog {
        adapters,
        profiles,
        machine_backends,
        warnings,
    })
}

fn runtime_catalog() -> Result<&'static RuntimeCatalog, String> {
    match RUNTIME_CATALOG.get_or_init(discover_runtime_catalog) {
        Ok(catalog) => Ok(catalog),
        Err(error) => Err(error.clone()),
    }
}

pub fn startup_report() -> Result<StartupReport, String> {
    let catalog = runtime_catalog()?;
    Ok(StartupReport {
        adapters: catalog
            .adapters
            .iter()
            .map(|p| StartupAdapterReport {
                adapter_id: p.adapter_id.clone(),
                adapter_version: p.adapter_version.clone(),
                source: p.source.clone(),
                machine_ids: p.machine_ids.clone(),
            })
            .collect(),
        profiles: catalog.profiles.clone(),
        warnings: catalog.warnings.clone(),
    })
}

pub fn create_hosted_machine(request: MachineCreateRequest) -> Result<HostedMachine, String> {
    let catalog = runtime_catalog()?;
    let backend = catalog
        .machine_backends
        .get(&request.machine_id)
        .cloned()
        .ok_or_else(|| {
            let mut ids: Vec<&str> = catalog
                .profiles
                .iter()
                .map(|p| p.machine_id.as_str())
                .collect();
            ids.sort_unstable();
            format!(
                "unknown machine id \"{}\". available: {}",
                request.machine_id,
                ids.join(", ")
            )
        })?;

    let machine_id = request.machine_id.clone();
    let create = backend.create_instance(request)?;
    Ok(HostedMachine {
        backend: HostedBackend { adapter: backend },
        instance: create.instance,
        machine_id,
        metadata: create.metadata,
        disk_exit: [None, None],
        acsi_exit: Vec::new(),
        tape_exit: None,
        cartridge_exit: None,
        printer_out: None,
        #[cfg(feature = "debug")]
        write_log: None,
        #[cfg(feature = "debug")]
        hidden_layers: Vec::new(),
        reports_frame: std::cell::Cell::new(true),
        frame_end: false,
        ends_frames: false,
    })
}

impl HostedBackend {
    fn destroy_instance(&self, instance: MachineInstanceHandle) -> Result<(), String> {
        self.adapter.destroy_instance(instance)
    }

    fn clone_instance(
        &self,
        instance: MachineInstanceHandle,
    ) -> Result<MachineInstanceHandle, String> {
        self.adapter.clone_instance(instance)
    }

    fn instance_call(
        &self,
        instance: MachineInstanceHandle,
        req: MachineInstanceCallRequest,
    ) -> Result<MachineInstanceCallResponse, String> {
        self.adapter.instance_call(instance, req)
    }

    fn step_frame_fast(&self, instance: MachineInstanceHandle) -> (u32, bool) {
        self.adapter.step_frame_fast(instance)
    }

    fn halted_fast(&self, instance: MachineInstanceHandle) -> bool {
        self.adapter.halted_fast(instance)
    }

    fn pc_fast(&self, instance: MachineInstanceHandle) -> u64 {
        self.adapter.pc_fast(instance)
    }

    fn expect_ack(
        &self,
        instance: MachineInstanceHandle,
        command: MachineCommand,
        context: &str,
    ) -> Result<(), String> {
        let response = self.instance_call(instance, MachineInstanceCallRequest { command })?;
        match response.response {
            MachineResponse::Ack => Ok(()),
            other => Err(format!("{context} expected Ack, got {other:?}")),
        }
    }

    #[cfg(feature = "debug")]
    fn registers(
        &self,
        instance: MachineInstanceHandle,
    ) -> Result<Vec<(&'static str, u64)>, String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::Debug(DebugCommand::GetRegisters),
            },
        )?;
        match response.response {
            MachineResponse::Debug(DebugResponse::Registers(snapshot)) => Ok(snapshot
                .registers
                .into_iter()
                .map(|reg| (intern_register_label(&reg.name), reg.value))
                .collect()),
            other => Err(format!(
                "register snapshot expected Debug::Registers, got {other:?}"
            )),
        }
    }
    #[cfg(feature = "debug")]
    fn set_register(
        &self,
        instance: MachineInstanceHandle,
        name: &str,
        value: u64,
    ) -> Result<(), String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::Debug(DebugCommand::SetRegister {
                    name: name.to_string(),
                    value,
                }),
            },
        )?;
        match response.response {
            MachineResponse::Debug(DebugResponse::Ack) => Ok(()),
            other => Err(format!("set register expected Debug::Ack, got {other:?}")),
        }
    }

    fn key_event(
        &self,
        instance: MachineInstanceHandle,
        key: &str,
        pressed: bool,
    ) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::KeyEvent {
                key: key.to_string(),
                pressed,
            },
            "key event",
        )
    }

    fn mouse_event(
        &self,
        instance: MachineInstanceHandle,
        event: crate::emu_thread::MouseEvent,
    ) -> Result<(), String> {
        let command = match event {
            crate::emu_thread::MouseEvent::Motion { dx, dy } => {
                MachineCommand::MouseMotion { dx, dy }
            }
            crate::emu_thread::MouseEvent::Button { button, pressed } => {
                let button = match button {
                    crate::input::MouseButton::Left => HostMouseButton::Left,
                    crate::input::MouseButton::Right => HostMouseButton::Right,
                    crate::input::MouseButton::Middle => HostMouseButton::Middle,
                    crate::input::MouseButton::Other(code) => HostMouseButton::Other(code),
                    _ => HostMouseButton::Other(u16::MAX),
                };
                MachineCommand::MouseButton { button, pressed }
            }
            crate::emu_thread::MouseEvent::Scroll { delta } => MachineCommand::MouseWheel { delta },
            crate::emu_thread::MouseEvent::Axis { axis, value } => {
                MachineCommand::AxisEvent { axis, value }
            }
        };
        self.expect_ack(instance, command, "mouse event")
    }

    fn tape_debug_snapshot(
        &self,
        instance: MachineInstanceHandle,
        machine_id: &str,
    ) -> Result<Option<TapeDebugSnapshot>, String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::GetMediaSnapshot,
            },
        )?;
        match response.response {
            MachineResponse::MediaSnapshot(snapshot) => {
                Ok(snapshot.tape.map(|t| TapeDebugSnapshot {
                    machine: machine_id.to_string(),
                    attached: t.attached,
                    motor_on: t.motor_on,
                    position: t.position.unwrap_or(0) as usize,
                    events: t.total.unwrap_or(0) as usize,
                    playing: t.playing,
                    finished: t.finished,
                    speed_multiplier: t.speed_multiplier,
                    ear_bit: t.ear_bit,
                    cycles_until_next_edge: t.cycles_until_next_edge,
                    spin_down_cycles: t.spin_down_cycles,
                }))
            }
            _ => Ok(None),
        }
    }

    #[cfg(feature = "debug")]
    /// Returns the machine's generic `chip_id: "overlay"` snapshot verbatim
    /// (whatever `fields`/`blobs` it happens to carry), with no knowledge of
    /// which specific field names to expect and no `machine_id` gating --
    /// replaces the old `cpc_overlay_debug_snapshot`, which required 5
    /// specific CPC-only field names to all be present (returning `None`,
    /// silently dropping the *entire* snapshot, if even one was missing --
    /// a real "typo'd/renamed field silently degrades" trap) and was only
    /// ever called for a machine id starting with `"cpc"`. Every consumer
    /// (`--debug`'s diagnostic log, ZRCP's `get-paging-state`) now formats
    /// whatever fields are actually present generically instead.
    fn overlay_chip_snapshot(
        &self,
        instance: MachineInstanceHandle,
    ) -> Result<Option<ChipSnapshot>, String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::Debug(DebugCommand::GetChipSnapshots),
            },
        )?;
        let MachineResponse::Debug(DebugResponse::ChipSnapshots(snapshots)) = response.response
        else {
            return Ok(None);
        };
        Ok(chip_snapshot(&snapshots, "overlay").cloned())
    }

    #[cfg(feature = "debug")]
    /// Decodes the same `"overlay"` chip snapshot `overlay_chip_snapshot`
    /// returns verbatim into the small, fixed `OverlayDebugSnapshot` shape
    /// the GUI's `--show-overlay` panel wants -- every field here is
    /// independently optional (no single missing field drops the whole
    /// result) since most machines only populate a subset. This one still
    /// reads specific field names by design (the GUI panel has a fixed
    /// layout to fill), unlike `overlay_chip_snapshot`'s callers, which want
    /// the raw, unopinionated field list instead.
    fn overlay_debug_snapshot(
        &self,
        instance: MachineInstanceHandle,
    ) -> Result<OverlayDebugSnapshot, String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::Debug(DebugCommand::GetChipSnapshots),
            },
        )?;
        let MachineResponse::Debug(DebugResponse::ChipSnapshots(snapshots)) = response.response
        else {
            return Ok(OverlayDebugSnapshot::default());
        };
        let Some(snapshot) = chip_snapshot(&snapshots, "overlay") else {
            return Ok(OverlayDebugSnapshot::default());
        };
        let fields = &snapshot.fields;
        Ok(OverlayDebugSnapshot {
            memory_summary: chip_field_text(fields, "memory_summary"),
            fdc_phase: chip_field_text(fields, "fdc_phase"),
            disk_motor: chip_field_bool(fields, "disk_motor"),
            tape_motor: chip_field_bool(fields, "tape_motor"),
            tape_position: chip_field_u64(fields, "tape_position"),
            tape_total: chip_field_u64(fields, "tape_total"),
            tape_edge_cycles: chip_field_u64(fields, "tape_edge_cycles"),
            tape_waveform: chip_blob_bytes(&snapshot.blobs, "tape_waveform").unwrap_or_default(),
            tape_pulse_widths: chip_blob_u16_pairs(&snapshot.blobs, "tape_pulse_widths"),
        })
    }

    fn set_border(&self, instance: MachineInstanceHandle, enabled: bool) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::SetBorder { enabled },
            "set border",
        )
    }

    fn apply_snapshot(
        &self,
        instance: MachineInstanceHandle,
        extension: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Snapshot,
                kind: MediaKind::Snapshot,
                name: Some(format!("snapshot.{extension}")),
                bytes: bytes.to_vec(),
                options: Vec::new(),
            },
            "snapshot attach",
        )
    }

    fn save_snapshot(
        &self,
        instance: MachineInstanceHandle,
        extension: &str,
    ) -> Result<Vec<u8>, String> {
        let response = self.instance_call(
            instance,
            MachineInstanceCallRequest {
                command: MachineCommand::SaveSnapshot {
                    extension: extension.to_string(),
                },
            },
        )?;
        match response.response {
            MachineResponse::SnapshotBlob(bytes) => Ok(bytes),
            other => Err(format!(
                "save snapshot expected SnapshotBlob, got {other:?}"
            )),
        }
    }

    fn apply_tape(
        &self,
        instance: MachineInstanceHandle,
        extension: &str,
        bytes: &[u8],
        speed: u32,
    ) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Tape,
                kind: MediaKind::Tape,
                name: Some(format!("tape.{extension}")),
                bytes: bytes.to_vec(),
                options: vec![NamedValue {
                    key: "tape_speed".to_string(),
                    value: DebugValue::U64(speed as u64),
                }],
            },
            "tape attach",
        )
    }

    fn apply_disk(
        &self,
        instance: MachineInstanceHandle,
        drive: u8,
        extension: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Disk { drive },
                kind: MediaKind::Disk,
                name: Some(format!("disk.{extension}")),
                bytes: bytes.to_vec(),
                options: Vec::new(),
            },
            "disk attach",
        )
    }

    fn apply_cartridge(
        &self,
        instance: MachineInstanceHandle,
        extension: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.expect_ack(
            instance,
            MachineCommand::AttachMedia {
                slot: MediaSlot::Cartridge { slot: 0 },
                kind: MediaKind::Cartridge,
                name: Some(format!("cartridge.{}", extension.to_ascii_lowercase())),
                bytes: bytes.to_vec(),
                options: Vec::new(),
            },
            "cartridge attach",
        )
    }

    /// Loads a file into the slot its extension names.
    fn apply_media(
        &self,
        instance: MachineInstanceHandle,
        extension: &str,
        bytes: &[u8],
        tape_speed: u32,
    ) -> Result<(), String> {
        let lower = extension.to_ascii_lowercase();
        if [
            "tap", "tzx", "cdt", "pzx", "csw", "voc", "wav", "t64", "cas",
        ]
        .contains(&lower.as_str())
        {
            self.apply_tape(instance, &lower, bytes, tape_speed)
        } else if lower == "dsk"
            || lower == "edsk"
            || lower == "d64"
            || lower == "d71"
            || lower == "d81"
            || lower == "g64"
            || lower == "x64"
            || lower == "nib"
            || lower == "atr"
            || lower == "xfd"
            || lower == "st"
            || lower == "msa"
            || lower == "adf"
            || lower == "adz"
            || ["xdf", "dim", "hdm", "2hd", "d88"].contains(&lower.as_str())
            // The disk interfaces of a ZX Spectrum, and Microdrive cartridges.
            || ["trd", "scl", "mgt", "opd", "opu", "d40", "d80", "mdr"].contains(&lower.as_str())
        {
            self.apply_disk(instance, 0, &lower, bytes)
        } else if lower == "xex" {
            self.expect_ack(
                instance,
                MachineCommand::AttachMedia {
                    slot: MediaSlot::Other("program".to_string()),
                    kind: MediaKind::Program,
                    name: Some("program.xex".to_string()),
                    bytes: bytes.to_vec(),
                    options: Vec::new(),
                },
                "formatted program attach",
            )
        } else if [
            "cpr", "crt", "stc", "car", "a52", "a26", "a78", "lnx", "lyx", "20", "40", "60", "a0",
            "b0", "bin", "rom",
        ]
        .contains(&lower.as_str())
        {
            self.apply_cartridge(instance, &lower, bytes)
        } else {
            self.apply_snapshot(instance, &lower, bytes)
        }
    }
}

/// Whether a call's error is an adapter's own crash report (`adapter_api::guard`: "panic in <site>: <text>" for the call that
/// panicked, "the adapter crashed earlier (panic in ...)" for every call after it).
fn is_crash_error(error: &str) -> bool {
    error.contains("panic in ") || error.contains("crashed earlier")
}

#[cfg_attr(not(feature = "debug"), allow(dead_code))]
/// The hidden layers of `names` after `change` (`HostedMachine::change_layers`).
#[cfg(feature = "debug")]
fn layers_after(names: &[String], hidden: &[String], change: &str) -> Result<Vec<String>, String> {
    let without = |shown: usize| {
        let others = names.iter().enumerate().filter(|(n, _)| *n != shown);
        others.map(|(_, name)| name.clone()).collect::<Vec<_>>()
    };
    let find = |wanted: &str| {
        let found = names.iter().position(|n| n.eq_ignore_ascii_case(wanted));
        found.ok_or_else(|| {
            format!(
                "no layer {wanted:?} (this machine has {})",
                names.join(", ")
            )
        })
    };
    match change {
        "all" => Ok(Vec::new()),
        "next" => {
            let alone = (0..names.len()).find(|&n| without(n) == hidden);
            let next = match alone {
                Some(n) if !hidden.is_empty() => n + 1,
                _ => 0,
            };
            Ok(if next < names.len() {
                without(next)
            } else {
                Vec::new()
            })
        }
        _ => {
            if let Some(name) = change.strip_prefix("only:") {
                return find(name).map(without);
            }
            let name = &names[find(change)?];
            // in the order of `names`, so that `next` recognises a layer that is alone
            Ok(names
                .iter()
                .filter(|n| hidden.contains(n) != (*n == name))
                .cloned()
                .collect())
        }
    }
}

impl HostedMachine {
    pub fn machine_id(&self) -> &str {
        &self.machine_id
    }

    /// The machine's name for people, as its adapter gives it.
    pub fn display_name(&self) -> String {
        runtime_catalog()
            .ok()
            .and_then(|c| c.profiles.iter().find(|p| p.machine_id == self.machine_id))
            .map_or_else(|| self.machine_id.clone(), |p| p.display_name.clone())
    }

    fn call_machine(&self, command: MachineCommand) -> Result<MachineResponse, String> {
        self.backend
            .instance_call(self.instance, MachineInstanceCallRequest { command })
            .map(|resp| resp.response)
    }

    /// The keys and the characters they type, from a machine that learns them from what it was given (an Atari ST's ROM);
    /// `None` when the profile's names stand.
    pub fn key_names(&self) -> Option<Vec<adapter_api::MachineKeyInfo>> {
        match self.call_machine(MachineCommand::GetKeyNames) {
            Ok(MachineResponse::KeyNames(names)) => Some(names),
            _ => None,
        }
    }

    /// The text of the panic that killed the machine's adapter, if it has crashed: a crashed adapter answers every call with an error
    /// naming the panic (`adapter_api::guard`), so one cheap call is the probe. `None` while it is healthy (or when the failure is
    /// some other error, which the caller of that call reports itself).
    pub fn crash_message(&self) -> Option<String> {
        match self.call_machine(MachineCommand::GetFrameHz) {
            Err(error) if is_crash_error(&error) => Some(error),
            _ => None,
        }
    }

    pub fn metadata(&self) -> &MachineMetadata {
        &self.metadata
    }

    #[cfg(feature = "debug")]
    /// `lines` instructions of the machine's own disassembly starting at `start` (the program
    /// counter when `None`). The machine adapter decodes them, because only it knows which CPU is
    /// running (a C128 switches between an 8502 and a Z80), so the host stays CPU-agnostic.
    pub fn disassemble(
        &self,
        start: Option<Addr>,
        lines: u16,
    ) -> Result<Vec<adapter_api::DisassemblyLine>, String> {
        match self.call_machine(MachineCommand::Debug(DebugCommand::GetDisassembly {
            start,
            lines: lines.into(),
        }))? {
            MachineResponse::Debug(DebugResponse::Disassembly(lines)) => Ok(lines),
            other => Err(format!(
                "disassembly expected Debug::Disassembly, got {other:?}"
            )),
        }
    }

    #[cfg(feature = "debug")]
    /// Width in bits of the primary CPU address space, 16 when the machine does not say.
    pub fn address_bits(&self) -> u8 {
        match self.call_machine(MachineCommand::Debug(DebugCommand::GetAddressSpaces)) {
            Ok(MachineResponse::Debug(DebugResponse::AddressSpaces(spaces))) => spaces
                .first()
                .map_or(16, |space| space.addr_width_bits.clamp(1, 64)),
            _ => 16,
        }
    }

    #[cfg(feature = "debug")]
    /// The CPU family that is running right now, from the machine's register snapshot.
    pub fn cpu_family(&self) -> CpuFamily {
        match self.call_machine(MachineCommand::Debug(DebugCommand::GetRegisters)) {
            Ok(MachineResponse::Debug(DebugResponse::Registers(snapshot))) => snapshot.cpu_family,
            _ => CpuFamily::Z80,
        }
    }

    pub fn write_memory_space(
        &mut self,
        address: Addr,
        bytes: &[u8],
        space: Option<String>,
    ) -> Result<(), String> {
        match self.call_machine(MachineCommand::WriteMemory {
            address,
            bytes: bytes.to_vec(),
            space,
        })? {
            MachineResponse::BytesWritten(written) if written == bytes.len() as u32 => Ok(()),
            MachineResponse::BytesWritten(written) => Err(format!(
                "banked poke wrote {written} of {} byte(s)",
                bytes.len()
            )),
            other => Err(format!(
                "bridge returned wrong response for banked poke: {other:?}"
            )),
        }
    }

    /// Replaces the machine's watched I/O ports (the debugger's port
    /// breakpoints); an error for a machine with no I/O-port space.
    pub fn set_port_watches(&self, watches: &[PortWatchSpec]) -> Result<(), String> {
        match self.call_machine(MachineCommand::SetPortWatches {
            watches: watches.to_vec(),
        })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!(
                "bridge returned wrong response for port watches: {other:?}"
            )),
        }
    }

    /// The first watched port access since the last call, if any.
    pub fn take_port_hit(&self) -> Option<PortHitInfo> {
        match self.call_machine(MachineCommand::TakePortHit) {
            Ok(MachineResponse::PortHit(hit)) => hit,
            _ => None,
        }
    }

    /// `OUT (port),value` on the machine's I/O bus; an error for a machine
    /// with no I/O-port space.
    pub fn write_port(&mut self, port: u16, value: u8) -> Result<(), String> {
        match self.call_machine(MachineCommand::WriteIo { port, value })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!(
                "bridge returned wrong response for port write: {other:?}"
            )),
        }
    }

    pub fn clock_hz(&self) -> u64 {
        <Self as Machine>::clock_hz(self)
    }

    pub fn frame_hz(&self) -> u64 {
        <Self as Machine>::frame_hz(self)
    }

    pub fn frame_rate(&self) -> machine::FrameRate {
        <Self as Machine>::frame_rate(self)
    }

    /// Whether the machine said one of its frames ended since the last call (`MachineAdapter::step_frame`).
    pub fn take_frame_end(&mut self) -> bool {
        std::mem::take(&mut self.frame_end)
    }

    /// Whether the machine says where its frames end: then the host's frames end there.
    pub fn ends_frames(&self) -> bool {
        self.ends_frames
    }

    pub fn step(&mut self) -> u32 {
        <Self as Machine>::step(self)
    }

    pub fn halted(&self) -> bool {
        <Self as Machine>::halted(self)
    }

    pub fn pc(&self) -> Addr {
        <Self as Machine>::pc(self)
    }

    pub fn render_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        <Self as Machine>::render_frame(self)
    }

    pub fn read_memory(&self, addr: Addr) -> u8 {
        <Self as Machine>::read_memory(self, addr)
    }

    pub fn load(&mut self, addr: Addr, bytes: &[u8]) -> usize {
        <Self as Machine>::load(self, addr, bytes)
    }

    pub fn set_pc(&mut self, addr: Addr) {
        <Self as Machine>::set_pc(self, addr);
    }
    #[cfg(feature = "debug")]
    pub fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.backend.set_register(self.instance, name, value)
    }

    pub fn drain_audio(&mut self) -> Vec<f32> {
        <Self as Machine>::drain_audio(self)
    }

    pub fn save_state(&self) -> Vec<u8> {
        <Self as Machine>::save_state(self)
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        <Self as Machine>::load_state(self, bytes)
    }

    pub fn reset(&mut self) {
        <Self as Machine>::reset(self);
    }

    pub fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> machine::RunStats {
        machine::Clock::new(self.frame_hz()).run(self, running)
    }

    /// Starts `--log-writes` for these chips; `end_log_frame` writes them out.
    #[cfg(feature = "debug")]
    pub fn start_write_log(
        &mut self,
        chips: &[String],
        out: Box<dyn std::io::Write + Send>,
    ) -> Result<(), String> {
        self.write_log = Some(crate::write_log::WriteLogSink::start(self, chips, out)?);
        Ok(())
    }

    /// The layers of the machine's picture and whether each is shown.
    #[cfg(feature = "debug")]
    pub fn layers(&self) -> Result<Vec<(String, bool)>, String> {
        match self.debug(DebugCommand::Layers)? {
            DebugResponse::Names(names) => Ok(names
                .into_iter()
                .map(|name| {
                    let shown = !self.hidden_layers.contains(&name);
                    (name, shown)
                })
                .collect()),
            other => Err(format!("expected layer names, got {other:?}")),
        }
    }

    /// Changes what of the picture is shown: `all` layers, `next` (each one alone in turn, then all), `only:NAME`, or a layer's name to
    /// hide or show it. Answers with the layers that are shown now.
    #[cfg(feature = "debug")]
    pub fn change_layers(&mut self, change: &str) -> Result<String, String> {
        let names: Vec<String> = self.layers()?.into_iter().map(|(name, _)| name).collect();
        if names.is_empty() {
            return Err("this machine's picture has no layers to hide".to_string());
        }
        self.hidden_layers = layers_after(&names, &self.hidden_layers, change)?;
        self.hide_layers()?;
        let shown: Vec<&str> = names
            .iter()
            .filter(|name| !self.hidden_layers.contains(name))
            .map(String::as_str)
            .collect();
        Ok(match shown.as_slice() {
            [] => "Layers: none".to_string(),
            _ if self.hidden_layers.is_empty() => "Layers: all".to_string(),
            _ => format!("Layers: {}", shown.join(", ")),
        })
    }

    #[cfg(feature = "debug")]
    fn hide_layers(&self) -> Result<(), String> {
        self.debug(DebugCommand::HideLayers {
            hidden: self.hidden_layers.clone(),
        })
        .map(|_| ())
    }

    /// A state or a reset may have replaced the chip that hides layers.
    fn hide_layers_again(&self) {
        #[cfg(feature = "debug")]
        if !self.hidden_layers.is_empty()
            && let Err(e) = self.hide_layers()
        {
            eprintln!("the layers could not be hidden again: {e}");
        }
    }

    /// Stops `--log-writes`.
    #[cfg(feature = "debug")]
    pub fn stop_write_log(&mut self) -> Result<(), String> {
        if self.write_log.take().is_some() {
            self.debug(adapter_api::DebugCommand::SetWriteLog { chips: Vec::new() })?;
        }
        Ok(())
    }

    /// A frame has ended: writes out what it logged. A log that cannot be written is reported once and stopped.
    #[cfg(feature = "debug")]
    pub fn end_log_frame(&mut self) {
        if let Some(mut sink) = self.write_log.take() {
            match sink.end_frame(self) {
                Ok(()) => self.write_log = Some(sink),
                Err(e) => eprintln!("{e}"),
            }
        }
    }

    #[cfg(feature = "debug")]
    /// One debug command, answered by the adapter.
    pub fn debug(&self, command: DebugCommand) -> Result<DebugResponse, String> {
        match self.call_machine(MachineCommand::Debug(command))? {
            MachineResponse::Debug(response) => Ok(response),
            other => Err(format!("expected a debug answer, got {other:?}")),
        }
    }

    #[cfg(feature = "debug")]
    /// The machine's CPUs as its profile lists them; empty for a machine that lists none (it has one).
    pub fn cpus(&self) -> Vec<adapter_api::CpuInfo> {
        self.backend
            .adapter
            .list_profiles(ListProfilesRequest {
                include_experimental: true,
            })
            .ok()
            .and_then(|response| {
                response
                    .profiles
                    .into_iter()
                    .find(|p| p.machine_id == self.machine_id)
            })
            .map(|p| p.cpus)
            .unwrap_or_default()
    }

    #[cfg(feature = "debug")]
    pub fn registers(&self) -> Vec<(&'static str, u64)> {
        self.backend.registers(self.instance).unwrap_or_default()
    }

    pub fn key_event(&mut self, key: crate::input::KeyCode, pressed: bool) {
        self.key_event_name(&format!("{key:?}"), pressed);
    }

    /// `key_event_name`, but the adapter's refusal (an unknown key name) is returned instead of logged.
    pub fn try_key_event(&mut self, key: &str, pressed: bool) -> Result<(), String> {
        self.backend.key_event(self.instance, key, pressed)
    }

    /// A mouse event with the adapter's answer (`mouse_event` drops it, for the window's input path).
    pub fn try_mouse_event(&mut self, event: crate::emu_thread::MouseEvent) -> Result<(), String> {
        self.backend.mouse_event(self.instance, event)
    }

    pub fn key_event_name(&mut self, key: &str, pressed: bool) {
        match self.backend.key_event(self.instance, key, pressed) {
            Ok(()) => {
                tracing::info!(key, pressed, "hosted key event delivered");
            }
            Err(e) => {
                tracing::warn!(key, pressed, error = %e, "hosted key event rejected");
            }
        }
    }

    pub fn mouse_event(&mut self, event: crate::emu_thread::MouseEvent) {
        let _ = self.backend.mouse_event(self.instance, event);
    }

    pub fn tape_debug_snapshot(&self) -> Option<TapeDebugSnapshot> {
        self.backend
            .tape_debug_snapshot(self.instance, &self.machine_id)
            .ok()
            .flatten()
    }

    #[cfg(feature = "debug")]
    /// Returns whatever the adapter's own generic `"overlay"` chip snapshot
    /// contains, verbatim -- no `machine_id` gate (any adapter, `zx81`
    /// included, may safely be asked; one with nothing to report just
    /// returns `None`, same as `chip_snapshot` finding no matching chip at
    /// all) and no fixed field-name expectations, unlike the old CPC-only
    /// `cpc_overlay_debug_snapshot` this replaces. Feeds `--debug`'s
    /// diagnostic log (`emu_thread.rs`) and ZRCP's `get-paging-state`
    /// (`DebuggerCommand::GetOverlaySnapshot`) -- both format whichever
    /// fields are actually present rather than requiring specific ones.
    pub fn overlay_diagnostic_snapshot(&self) -> Option<ChipSnapshot> {
        self.backend
            .overlay_chip_snapshot(self.instance)
            .ok()
            .flatten()
    }

    #[cfg(feature = "debug")]
    /// Machine-agnostic counterpart to `overlay_diagnostic_snapshot` above,
    /// for the on-screen `--show-overlay` GUI panel -- decodes the same
    /// chip into the small, fixed `OverlayDebugSnapshot` shape that panel's
    /// layout wants, rather than returning the raw field list.
    pub fn overlay_debug_snapshot(&self) -> OverlayDebugSnapshot {
        self.backend
            .overlay_debug_snapshot(self.instance)
            .unwrap_or_default()
    }

    pub fn set_border(&mut self, enabled: bool) {
        let _ = self.backend.set_border(self.instance, enabled);
    }

    pub fn apply_snapshot(&mut self, extension: &str, bytes: &[u8]) -> Result<(), String> {
        self.backend.apply_snapshot(self.instance, extension, bytes)
    }

    pub fn save_snapshot(&self, extension: &str) -> Result<Vec<u8>, String> {
        self.backend.save_snapshot(self.instance, extension)
    }

    pub fn apply_tape(&mut self, extension: &str, bytes: &[u8], speed: u32) -> Result<(), String> {
        self.backend
            .apply_tape(self.instance, extension, bytes, speed)
    }

    pub fn apply_disk(&mut self, extension: &str, bytes: &[u8]) -> Result<(), String> {
        self.apply_disk_in(0, extension, bytes)
    }

    /// Puts a disk image in `drive` (0 = A, 1 = B); a machine without that drive refuses with its own message.
    pub fn apply_disk_in(
        &mut self,
        drive: u8,
        extension: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.backend
            .apply_disk(self.instance, drive, extension, bytes)
    }

    /// Takes the tape or disk out of its slot (`DetachMedia`). Unsaved disk
    /// writes are lost with it: export them first.
    pub fn detach_media(&self, slot: MediaSlot) -> Result<(), String> {
        match self.call_machine(MachineCommand::DetachMedia { slot })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!(
                "bridge returned wrong response for DetachMedia: {other:?}"
            )),
        }
    }

    /// Chooses what happens to a modified disk image when this machine is
    /// dropped. Call after attaching the disk.
    pub fn set_disk_exit_policy(&mut self, policy: DiskExitPolicy) {
        self.set_disk_exit_policy_for(0, policy);
    }

    /// `set_disk_exit_policy` for `drive` (0 = A, 1 = B).
    pub fn set_disk_exit_policy_for(&mut self, drive: u8, policy: DiskExitPolicy) {
        if let Some(slot) = self.disk_exit.get_mut(usize::from(drive)) {
            *slot = Some(policy);
        }
    }

    /// The drive's current disk image (guest writes applied) in the format
    /// it was attached as. With `only_if_modified`, `None` when nothing was
    /// written since it was attached or last marked saved.
    pub fn export_disk(
        &self,
        drive: u8,
        only_if_modified: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        match self.call_machine(MachineCommand::ExportDisk {
            drive,
            only_if_modified,
        })? {
            MachineResponse::DiskImage(image) => Ok(image),
            other => Err(format!(
                "bridge returned wrong response for ExportDisk: {other:?}"
            )),
        }
    }

    pub fn mark_disk_saved(&self, drive: u8) -> Result<(), String> {
        match self.call_machine(MachineCommand::MarkDiskSaved { drive })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!(
                "bridge returned wrong response for MarkDiskSaved: {other:?}"
            )),
        }
    }

    /// Applies the exit policy: writes a modified image to its target, or
    /// warns that changes are being discarded. Silent when nothing was
    /// written to the disk. Reports on stderr -- it runs from `Drop`, where
    /// there is nobody to return an error to.
    fn finish_disk_on_exit(&mut self) {
        for drive in 0..2u8 {
            self.finish_drive_on_exit(drive);
        }
        self.finish_acsi_on_exit();
    }

    /// The drive number the machine adapter gives the ACSI hard disk behind `target` (`ExportDisk`, `MarkDiskSaved`).
    pub const ACSI_DRIVE_BASE: u8 = 8;

    /// `--acsi-save N=FILE`: a hard disk the guest wrote to is written to `file` when the session ends.
    pub fn set_acsi_save(&mut self, target: u8, path: PathBuf) {
        self.acsi_exit.retain(|(t, _)| *t != target);
        self.acsi_exit.push((target, path));
    }

    /// Writes the hard disks that were modified; silent for one that was not.
    pub fn finish_acsi_on_exit(&mut self) {
        for (target, path) in std::mem::take(&mut self.acsi_exit) {
            let drive = Self::ACSI_DRIVE_BASE + target;
            let image = match self.export_disk(drive, true) {
                Ok(Some(image)) => image,
                Ok(None) => continue,
                Err(e) => {
                    eprintln!("could not read back the ACSI {target} hard disk image: {e}");
                    continue;
                }
            };
            match write_file_atomically(&path, &image) {
                Ok(()) => {
                    let _ = self.mark_disk_saved(drive);
                    eprintln!(
                        "saved modified ACSI {target} hard disk image to {}",
                        path.display()
                    );
                }
                Err(e) => eprintln!(
                    "FAILED to save the modified ACSI {target} hard disk image to {}: {e}",
                    path.display()
                ),
            }
        }
    }

    fn finish_drive_on_exit(&mut self, drive: u8) {
        let Some(policy) = self.disk_exit[usize::from(drive)].take() else {
            return;
        };
        let name = if drive == 0 { "disk" } else { "drive B disk" };
        let image = match self.export_disk(drive, true) {
            Ok(Some(image)) => image,
            Ok(None) => return,
            Err(e) => {
                eprintln!("could not read back the {name} image: {e}");
                return;
            }
        };
        match policy.save_to.map(|path| disk_file_for(&path, &image)) {
            Some(path) => match write_file_atomically(&path, &image) {
                Ok(()) => {
                    let _ = self.mark_disk_saved(drive);
                    eprintln!("saved modified {name} image to {}", path.display());
                }
                Err(e) => eprintln!(
                    "FAILED to save the modified {name} image to {}: {e}",
                    path.display()
                ),
            },
            None if drive == 0 => eprintln!(
                "the disk image was modified but not saved -- run with --disk-save <path> \
                 (or --disk-writeback to overwrite the --disk file) to keep changes"
            ),
            None => eprintln!(
                "the drive B disk image was modified but not saved -- run with --disk-b-save <path> \
                 (or --disk-writeback to overwrite the --disk-b file) to keep changes"
            ),
        }
    }

    /// Changes the CD in the drive for the next or previous of the machine's list; the disc's number and the count.
    pub fn step_disc(&self, forward: bool) -> Result<(u32, u32), String> {
        match self.call_machine(MachineCommand::StepDisc { forward })? {
            MachineResponse::DiscChanged { number, count } => Ok((number, count)),
            other => Err(format!(
                "bridge returned wrong response for StepDisc: {other:?}"
            )),
        }
    }

    /// Presses the cartridge's freeze button.
    pub fn freeze(&self) -> Result<(), String> {
        match self.call_machine(MachineCommand::Freeze)? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!(
                "bridge returned wrong response for Freeze: {other:?}"
            )),
        }
    }

    /// The cartridge as a `.crt` file when its flash was programmed.
    pub fn export_cartridge(&self) -> Result<Option<Vec<u8>>, String> {
        match self.call_machine(MachineCommand::ExportCartridge)? {
            MachineResponse::CartridgeImage(image) => Ok(image),
            other => Err(format!(
                "bridge returned wrong response for ExportCartridge: {other:?}"
            )),
        }
    }

    /// What a serial-bus printer printed, as text; `None` if nothing was.
    pub fn export_printer(&self) -> Result<Option<Vec<u8>>, String> {
        match self.call_machine(MachineCommand::ExportPrinter)? {
            MachineResponse::PrinterText(text) => Ok(text),
            other => Err(format!(
                "bridge returned wrong response for ExportPrinter: {other:?}"
            )),
        }
    }

    /// Where the printer's text goes when this machine is dropped
    /// (`--printer-out`).
    pub fn set_printer_out(&mut self, path: PathBuf) {
        self.printer_out = Some(path);
    }

    fn finish_printer_on_exit(&mut self) {
        let Some(path) = self.printer_out.take() else {
            return;
        };
        match self.export_printer() {
            Ok(Some(text)) => match write_file_atomically(&path, &text) {
                Ok(()) => eprintln!("saved the printer output to {}", path.display()),
                Err(e) => eprintln!(
                    "FAILED to save the printer output to {}: {e}",
                    path.display()
                ),
            },
            Ok(None) => eprintln!("nothing was printed, so {} was not written", path.display()),
            Err(e) => eprintln!("could not read back the printer output: {e}"),
        }
    }

    /// Chooses where a programmed cartridge goes when this machine is
    /// dropped (`--cartridge-save`).
    pub fn set_cartridge_exit_policy(&mut self, policy: CartridgeExitPolicy) {
        self.cartridge_exit = Some(policy);
    }

    /// Writes a programmed EasyFlash to its `--cartridge-save` target, or
    /// warns that the changes are being discarded. Silent for every machine
    /// and cartridge whose flash was never written.
    fn finish_cartridge_on_exit(&mut self) {
        let Some(policy) = self.cartridge_exit.take() else {
            return;
        };
        let Ok(Some(image)) = self.export_cartridge() else {
            return;
        };
        match policy.save_to {
            Some(path) => match write_file_atomically(&path, &image) {
                Ok(()) => eprintln!("saved the programmed cartridge to {}", path.display()),
                Err(e) => eprintln!(
                    "FAILED to save the programmed cartridge to {}: {e}",
                    path.display()
                ),
            },
            None => eprintln!(
                "the cartridge's flash was programmed but not saved -- run with \
                 --cartridge-save <file.crt> to keep the changes"
            ),
        }
    }

    /// Chooses where the cassette recording goes when this machine is
    /// dropped (`--tape-save`).
    pub fn set_tape_exit_policy(&mut self, policy: TapeExitPolicy) {
        self.tape_exit = Some(policy);
    }

    /// Everything the program wrote to the cassette output line, as a tape
    /// file of the given format (`cdt`, `tzx` or `voc`); `None` when it wrote
    /// nothing.
    pub fn export_tape(&self, format: &str) -> Result<Option<Vec<u8>>, String> {
        match self.call_machine(MachineCommand::ExportTape {
            format: format.to_string(),
        })? {
            MachineResponse::TapeImage(image) => Ok(image),
            other => Err(format!(
                "bridge returned wrong response for ExportTape: {other:?}"
            )),
        }
    }

    /// Writes the cassette recording to its `--tape-save` target. Unlike a
    /// modified disk, a missing recording is reported too: asking for a tape
    /// file and silently getting none would look like a lost save. Reports
    /// on stderr -- it runs from `Drop`.
    fn finish_tape_on_exit(&mut self) {
        let Some(policy) = self.tape_exit.take() else {
            return;
        };
        match self.export_tape(&policy.format) {
            Ok(Some(image)) => match write_file_atomically(&policy.save_to, &image) {
                Ok(()) => eprintln!(
                    "saved the cassette recording to {} ({} bytes)",
                    policy.save_to.display(),
                    image.len()
                ),
                Err(e) => eprintln!(
                    "FAILED to save the cassette recording to {}: {e}",
                    policy.save_to.display()
                ),
            },
            Ok(None) => eprintln!(
                "nothing was recorded to the cassette output, so {} was not written",
                policy.save_to.display()
            ),
            Err(e) => eprintln!("could not read back the cassette recording: {e}"),
        }
    }

    /// Hands a program file to a machine adapter that declares `MediaKind::Program` and runs executables itself (the
    /// Atari ST builds a boot floppy around a GEMDOS `.PRG`); `name` is the file's own, for the name on that floppy.
    pub fn attach_program_file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        match self.call_machine(MachineCommand::AttachMedia {
            slot: MediaSlot::Other("program".to_string()),
            kind: MediaKind::Program,
            name: Some(name.to_string()),
            bytes: bytes.to_vec(),
            options: Vec::new(),
        })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!("program attach: unexpected response {other:?}")),
        }
    }

    /// Hands a program to the machine adapter as `MediaKind::Program` (the
    /// adapter decides how to start it -- e.g. a BASIC program is injected
    /// once the machine has booted) instead of poking it and jumping to it.
    pub fn attach_program(&mut self, org: Addr, bytes: &[u8]) -> Result<(), String> {
        match self.call_machine(MachineCommand::AttachMedia {
            slot: MediaSlot::Other("program".to_string()),
            kind: MediaKind::Program,
            name: None,
            bytes: bytes.to_vec(),
            options: vec![NamedValue {
                key: "org".to_string(),
                value: DebugValue::U64(org),
            }],
        })? {
            MachineResponse::Ack => Ok(()),
            other => Err(format!("program attach: unexpected response {other:?}")),
        }
    }

    pub fn apply_cartridge(&mut self, extension: &str, bytes: &[u8]) -> Result<(), String> {
        self.backend
            .apply_cartridge(self.instance, extension, bytes)
    }

    pub fn apply_media(
        &mut self,
        extension: &str,
        bytes: &[u8],
        tape_speed: u32,
    ) -> Result<(), String> {
        self.backend
            .apply_media(self.instance, extension, bytes, tape_speed)
    }
}

impl Machine for HostedMachine {
    fn clock_hz(&self) -> u64 {
        match self.call_machine(MachineCommand::GetClockHz) {
            Ok(MachineResponse::ClockHz(v)) => v,
            Ok(_) => panic!("bridge returned wrong response for GetClockHz"),
            Err(e) => panic!("bridge GetClockHz failed: {e}"),
        }
    }

    fn frame_hz(&self) -> u64 {
        match self.call_machine(MachineCommand::GetFrameHz) {
            Ok(MachineResponse::FrameHz(v)) => v,
            Ok(_) => panic!("bridge returned wrong response for GetFrameHz"),
            Err(e) => panic!("bridge GetFrameHz failed: {e}"),
        }
    }

    fn frame_rate(&self) -> machine::FrameRate {
        // a machine whose frame changes as it runs says so each time it is asked (`GetFrameRate`)
        if self.reports_frame.get() {
            match self.call_machine(MachineCommand::GetFrameRate) {
                Ok(MachineResponse::FrameRate(num, den)) if num != 0 && den != 0 => {
                    return machine::FrameRate { num, den };
                }
                _ => self.reports_frame.set(false),
            }
        }
        match self.metadata.frame_rate {
            (num, den) if num != 0 && den != 0 => machine::FrameRate { num, den },
            _ => machine::FrameRate::whole(u32::try_from(self.frame_hz()).unwrap_or(u32::MAX)),
        }
    }

    fn pixel_aspect(&self) -> (u16, u16) {
        match self.metadata.pixel_aspect {
            (0, _) | (_, 0) => (1, 1),
            aspect => aspect,
        }
    }

    fn audio_format(&self) -> machine::AudioFormat {
        machine::AudioFormat {
            channels: self.metadata.audio_channels.max(1),
            sample_rate: match self.metadata.audio_sample_rate {
                0 => AUDIO_SAMPLE_RATE,
                rate => rate,
            },
        }
    }

    fn run(&mut self, running: &mut dyn FnMut(&dyn Machine) -> bool) -> machine::RunStats {
        machine::Clock::new(self.frame_hz()).run(self, running)
    }

    fn step(&mut self) -> u32 {
        // Fast path -- see `step_frame_fast`'s own doc comment. No
        // `MachineCommand`/bincode round trip: this is the dominant cost
        // this project's own architecture investigation found (every
        // emulated CPU instruction was paying a full heap-allocating
        // serialize+deserialize round trip even in bundled mode, where no
        // real process/address-space boundary exists to justify one).
        let (cycles, end) = self.backend.step_frame_fast(self.instance);
        if end {
            self.frame_end = true;
            self.ends_frames = true;
        }
        cycles
    }

    fn halted(&self) -> bool {
        self.backend.halted_fast(self.instance)
    }

    fn pc(&self) -> u64 {
        self.backend.pc_fast(self.instance)
    }

    /// Registers are a debugger's business: `rcdd` answers, the players have none to show.
    fn registers(&self) -> Vec<(&'static str, u64)> {
        #[cfg(feature = "debug")]
        {
            HostedMachine::registers(self)
        }
        #[cfg(not(feature = "debug"))]
        {
            Vec::new()
        }
    }

    fn render_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        match self.call_machine(MachineCommand::RenderFrame) {
            Ok(MachineResponse::Frame { width, height, rgb }) => Some((width, height, rgb)),
            Ok(_) => None,
            Err(_) => None,
        }
    }

    fn read_memory(&self, addr: u64) -> u8 {
        match self.call_machine(MachineCommand::ReadMemory {
            address: addr,
            len: 1,
            space: None,
        }) {
            Ok(MachineResponse::Memory(bytes)) => bytes.first().copied().unwrap_or(0xFF),
            Ok(_) => 0xFF,
            Err(_) => 0xFF,
        }
    }

    fn load(&mut self, addr: u64, bytes: &[u8]) -> usize {
        match self.call_machine(MachineCommand::LoadBytes {
            address: addr,
            bytes: bytes.to_vec(),
        }) {
            Ok(MachineResponse::BytesWritten(w)) => w as usize,
            Ok(_) => 0,
            Err(_) => 0,
        }
    }

    fn set_pc(&mut self, addr: u64) {
        let _ = self.call_machine(MachineCommand::SetPc { address: addr });
    }

    fn request_interrupt(&mut self) {
        let _ = self.call_machine(MachineCommand::RequestInterrupt);
    }

    fn drain_audio(&mut self) -> Vec<f32> {
        match self.call_machine(MachineCommand::DrainAudio) {
            // Interleaved in the layout `audio_format` reports; the GUI's
            // decoder and `--dump-audio` read it in that layout.
            Ok(MachineResponse::AudioPcm { samples, .. }) => samples,
            Ok(_) => Vec::new(),
            Err(_) => Vec::new(),
        }
    }

    fn save_state(&self) -> Vec<u8> {
        match self.call_machine(MachineCommand::SaveState) {
            Ok(MachineResponse::StateBlob(bytes)) => bytes,
            _ => Vec::new(),
        }
    }

    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self.call_machine(MachineCommand::LoadState {
            bytes: bytes.to_vec(),
        })? {
            MachineResponse::Ack => {
                self.hide_layers_again();
                Ok(())
            }
            _ => Err("bridge returned wrong response for LoadState".to_string()),
        }
    }

    fn reset(&mut self) {
        let _ = self.call_machine(MachineCommand::Reset);
        self.hide_layers_again();
    }
}

#[cfg(test)]
mod tests {
    use adapter_api::{
        CpuFamily, MACHINE_PROFILE_CONTRACT_VERSION, MachineCapability, MachineDebugCapability,
        MachineProfile, MediaKind,
    };

    #[cfg(feature = "debug")]
    use super::chip_blob_u16_pairs;
    use super::{validate_profile_contract, validate_profile_contract_with_version};

    #[cfg(feature = "debug")]
    #[test]
    fn layers_go_round_one_at_a_time_and_toggle_by_name() {
        let names = ["back", "front", "sprites"].map(String::from);
        let after = |hidden: &[&str], change: &str| {
            let hidden: Vec<String> = hidden.iter().map(ToString::to_string).collect();
            super::layers_after(&names, &hidden, change).map(|h| h.join(" "))
        };
        // each alone in turn, then all, then round again
        assert_eq!(after(&[], "next").unwrap(), "front sprites");
        assert_eq!(
            after(&["front", "sprites"], "next").unwrap(),
            "back sprites"
        );
        assert_eq!(after(&["back", "front"], "next").unwrap(), "");
        assert_eq!(after(&["front"], "next").unwrap(), "front sprites");
        // hiding by name keeps the order, so `next` goes on from there
        assert_eq!(after(&["sprites"], "BACK").unwrap(), "back sprites");
        assert_eq!(after(&["back", "sprites"], "back").unwrap(), "sprites");
        assert_eq!(after(&["back"], "only:sprites").unwrap(), "back front");
        assert_eq!(after(&["back"], "all").unwrap(), "");
        assert!(
            after(&[], "window")
                .unwrap_err()
                .contains("back, front, sprites")
        );
        // one layer: `next` has nothing to hide
        assert_eq!(
            super::layers_after(&names[..1], &[], "next").unwrap(),
            [""; 0]
        );
    }

    #[test]
    fn write_file_atomically_replaces_the_target_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("retroclawd-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("disk.dsk");
        std::fs::write(&target, b"old contents").unwrap();

        super::write_file_atomically(&target, b"new contents").unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"new contents");
        assert!(
            !dir.join("disk.dsk.tmp").exists(),
            "temp file must be renamed away"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn raw_tracks_and_sectors_never_replace_each_other() {
        let file = |path: &str, image: &[u8]| {
            super::disk_file_for(std::path::Path::new(path), image)
                .display()
                .to_string()
        };
        assert_eq!(file("a.G64", b"GCR-1541"), "a.G64");
        assert_eq!(file("a.d64", b"GCR-1541"), "a.d64.g64");
        assert_eq!(file("a.nib", b"GCR-1541"), "a.nib.g64");
        assert_eq!(file("a.g64", b"sectors"), "a.g64.d64");
        assert_eq!(file("a.dsk", b"sectors"), "a.dsk");
    }

    #[test]
    fn write_file_atomically_fails_cleanly_into_a_missing_directory() {
        let target = std::env::temp_dir()
            .join(format!("retroclawd-missing-{}", std::process::id()))
            .join("nope")
            .join("disk.dsk");
        assert!(super::write_file_atomically(&target, b"x").is_err());
    }

    #[cfg(feature = "debug")]
    fn chip_blob_u16_pairs_decodes_little_endian_pairs() {
        let widths: [u16; 4] = [2168, 855, 1710, 65535];
        let bytes: Vec<u8> = widths.iter().flat_map(|w| w.to_le_bytes()).collect();
        let blobs = vec![adapter_api::BinaryBlob {
            key: "tape_pulse_widths".to_string(),
            bytes,
        }];

        assert_eq!(chip_blob_u16_pairs(&blobs, "tape_pulse_widths"), widths);
    }

    #[cfg(feature = "debug")]
    fn chip_blob_u16_pairs_returns_empty_for_missing_key() {
        assert_eq!(
            chip_blob_u16_pairs(&[], "tape_pulse_widths"),
            Vec::<u16>::new()
        );
    }

    #[cfg(feature = "debug")]
    fn chip_blob_u16_pairs_drops_a_trailing_odd_byte() {
        let blobs = vec![adapter_api::BinaryBlob {
            key: "tape_pulse_widths".to_string(),
            bytes: vec![0x78, 0x08, 0xFF], // one full pair (0x0878 = 2168) + a stray byte
        }];

        assert_eq!(chip_blob_u16_pairs(&blobs, "tape_pulse_widths"), vec![2168]);
    }
    #[cfg(feature = "debug")]
    /// Merged (every check kept): `chip_blob_u16_pairs_decodes_little_endian_pairs`, `chip_blob_u16_pairs_returns_empty_for_missing_key`, `chip_blob_u16_pairs_drops_a_trailing_odd_byte`.
    #[test]
    fn chip_blob_u16_pairs_decode_cases() {
        chip_blob_u16_pairs_decodes_little_endian_pairs();
        chip_blob_u16_pairs_returns_empty_for_missing_key();
        chip_blob_u16_pairs_drops_a_trailing_odd_byte();
    }

    fn profile_with_debug_contract() -> MachineProfile {
        MachineProfile {
            machine_id: "sinclair-zx81".to_string(),
            display_name: "sinclair-zx81".to_string(),
            cpu_family: CpuFamily::Z80,
            default_region: Some("pal".to_string()),
            contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
            debug_capabilities: vec![
                MachineDebugCapability::PauseResume,
                MachineDebugCapability::StepInstruction,
                MachineDebugCapability::Breakpoints,
                MachineDebugCapability::Registers,
                MachineDebugCapability::AddressSpaces,
                MachineDebugCapability::MemoryRead,
                MachineDebugCapability::MemoryWrite,
                MachineDebugCapability::Disassembly,
                MachineDebugCapability::MachineMetadata,
                MachineDebugCapability::MediaSnapshot,
                MachineDebugCapability::ChipSnapshots,
            ],
            capabilities: vec![MachineCapability::Video, MachineCapability::Debug],
            media_kinds: vec![MediaKind::Snapshot],
            options: Vec::new(),
            key_names: Vec::new(),
            cpus: Vec::new(),
            axis_names: Vec::new(),
            typing_ms: None,
        }
    }

    #[test]
    fn validate_profile_contract_accepts_full_debug_contract() {
        let profile = profile_with_debug_contract();
        let warning =
            validate_profile_contract(&profile, "retroclawd.test.machine", "0.1.0", "adapter.dll")
                .expect("validation should pass");
        assert!(warning.is_none());
    }

    fn validate_profile_contract_rejects_newer_adapter_contract_for_old_host() {
        let mut profile = profile_with_debug_contract();
        profile.contract_version = MACHINE_PROFILE_CONTRACT_VERSION + 1;

        let err =
            validate_profile_contract(&profile, "retroclawd.test.machine", "0.1.0", "adapter.dll")
                .expect_err("newer adapter contract must fail against old host");
        assert_eq!(
            err,
            "machine profile contract mismatch for sinclair-zx81 from adapter.dll (retroclawd.test.machine@0.1.0): host=2, adapter=3"
        );
    }

    fn validate_profile_contract_rejects_older_adapter_contract_for_new_host() {
        let profile = profile_with_debug_contract();
        let err = validate_profile_contract_with_version(
            &profile,
            "retroclawd.test.machine",
            "0.1.0",
            "adapter.dll",
            MACHINE_PROFILE_CONTRACT_VERSION + 1,
        )
        .expect_err("older adapter contract must fail against newer host");
        assert_eq!(
            err,
            "machine profile contract mismatch for sinclair-zx81 from adapter.dll (retroclawd.test.machine@0.1.0): host=3, adapter=2"
        );
    }
    /// Merged (every check kept): `validate_profile_contract_rejects_newer_adapter_contract_for_old_host`, `validate_profile_contract_rejects_older_adapter_contract_for_new_host`.
    #[test]
    fn validate_profile_contract_rejects_other_contract_versions() {
        validate_profile_contract_rejects_newer_adapter_contract_for_old_host();
        validate_profile_contract_rejects_older_adapter_contract_for_new_host();
    }

    #[test]
    fn validate_profile_contract_warns_when_debug_table_without_debug_capability() {
        let mut profile = profile_with_debug_contract();
        profile
            .capabilities
            .retain(|cap| *cap != MachineCapability::Debug);
        profile.debug_capabilities = vec![MachineDebugCapability::PauseResume];

        let warning =
            validate_profile_contract(&profile, "retroclawd.test.machine", "0.1.0", "adapter.dll")
                .expect("validation should emit warning, not error");
        assert_eq!(
            warning,
            Some(
                "profile sinclair-zx81 declares debug capability table but is missing MachineCapability::Debug"
                    .to_string()
            )
        );
    }

    #[test]
    fn validate_profile_contract_rejects_missing_required_debug_capability() {
        let mut profile = profile_with_debug_contract();
        profile
            .debug_capabilities
            .retain(|cap| *cap != MachineDebugCapability::Disassembly);

        let err =
            validate_profile_contract(&profile, "retroclawd.test.machine", "0.1.0", "adapter.dll")
                .expect_err("missing required debug capability must fail");
        assert_eq!(
            err,
            "profile sinclair-zx81 from adapter.dll (retroclawd.test.machine@0.1.0) is missing required debug contract capabilities: disassembly"
        );
    }

    #[test]
    fn an_axis_event_reaches_the_adapter_under_the_name_its_profile_reports() {
        use adapter_api::MachineCreateRequest;
        let machine = super::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let axis = |name: &str| crate::emu_thread::MouseEvent::Axis {
            axis: name.to_string(),
            value: -12_000,
        };
        assert_eq!(
            machine.backend.mouse_event(machine.instance, axis("Joy1X")),
            Ok(())
        );
        let error = machine
            .backend
            .mouse_event(machine.instance, axis("Paddle9"))
            .unwrap_err();
        assert!(error.contains("Paddle9"), "{error}");
    }

    #[test]
    fn an_adapter_error_message_reaches_the_host_instead_of_a_bare_status_code() {
        use adapter_api::MachineCreateRequest;
        let mut machine = super::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let error = machine.apply_disk("nib", b"anything").unwrap_err();
        assert!(
            error.contains(".nib"),
            "the adapter's own explanation: {error}"
        );
        assert!(!error.contains("machine adapter call failed"), "{error}");
    }

    /// An Atari ST `.st` image is a disk: `--game-config` media and the extension routing hand it to the disk slot.
    #[test]
    fn st_extension_is_a_disk() {
        use adapter_api::MachineCreateRequest;
        let mut machine = super::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let error = machine.apply_media("st", b"anything", 1).unwrap_err();
        assert!(
            error.contains("not a disk image"),
            "went to the disk slot: {error}"
        );
    }

    #[test]
    fn msa_extension_is_a_disk() {
        use adapter_api::MachineCreateRequest;
        let mut machine = super::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let error = machine.apply_media("msa", b"anything", 1).unwrap_err();
        assert!(
            error.contains("not a disk image"),
            "went to the disk slot: {error}"
        );
    }

    #[test]
    fn stc_extension_is_a_cartridge() {
        use adapter_api::MachineCreateRequest;
        let mut machine = super::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine");
        let error = machine.apply_media("stc", b"anything", 1).unwrap_err();
        assert!(
            error.contains("Cartridge"),
            "went to the cartridge slot: {error}"
        );
        let error = machine.apply_media("xyz", b"anything", 1).unwrap_err();
        assert!(!error.contains("Cartridge"), "not a cartridge: {error}");
    }

    #[test]
    fn cartridge_routing_preserves_the_explicit_kind_and_effective_extension() {
        let mut machine = super::create_hosted_machine(adapter_api::MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .unwrap();
        // The stub rejects cartridges, so its error proves the selected command and name.
        for extension in ["prg", "A0", "crt", "cpr"] {
            let error = machine.apply_cartridge(extension, &[0; 16]).unwrap_err();
            assert!(
                error.contains(&format!("Cartridge .{}", extension.to_ascii_lowercase())),
                "{error}"
            );
        }
        for extension in [
            "20", "40", "60", "A0", "b0", "bin", "rom", "crt", "cpr", "CAR",
        ] {
            let error = machine.apply_media(extension, &[0; 16], 1).unwrap_err();
            assert!(
                error.contains(&format!("Cartridge .{}", extension.to_ascii_lowercase())),
                "{error}"
            );
        }
        let error = machine.apply_media("prg", &[0; 16], 1).unwrap_err();
        assert!(
            !error.contains("Cartridge"),
            "implicit PRG must not be reclassified: {error}"
        );
    }

    #[test]
    fn atari_media_routes_to_disk_tape_and_program_not_snapshot() {
        let mut machine = super::create_hosted_machine(adapter_api::MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .unwrap();
        for extension in ["ATR", "XFD"] {
            let error = machine
                .apply_media(extension, b"not a disk", 1)
                .unwrap_err();
            assert!(error.contains("not a disk image"), "{error}");
        }
        let error = machine.apply_media("CAS", b"not a tape", 1).unwrap_err();
        assert!(
            error.contains("unsupported tape format \".cas\""),
            "{error}"
        );
        let error = machine
            .apply_media("XEX", &[0xff, 0xff, 0, 0x20, 0, 0x20, 0xea], 1)
            .unwrap_err();
        assert!(error.contains("Program .xex"), "{error}");
    }

    #[test]
    fn an_adapter_crash_report_is_told_apart_from_an_ordinary_error() {
        assert!(super::is_crash_error(
            "the adapter crashed earlier (panic in step: index out of bounds)"
        ));
        assert!(super::is_crash_error("panic in instance_call: boom"));
        assert!(!super::is_crash_error(
            "unsupported media kind for zx81 adapter"
        ));
        // A healthy adapter has no crash message.
        let machine =
            crate::adapter_bridge::create_hosted_machine(adapter_api::MachineCreateRequest {
                machine_id: "stub-machine".to_string(),
                region: Some("pal".to_string()),
                roms: Vec::new(),
                options: Vec::new(),
            })
            .unwrap();
        assert_eq!(machine.crash_message(), None);
    }
}
