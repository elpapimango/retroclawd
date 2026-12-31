//! The generic adapter: one [`Shell`] a machine type, as a `static`.

use std::sync::{Mutex, MutexGuard, OnceLock};

use adapter_api::guard::{guarded, guarded_call, has_crashed};
#[cfg(feature = "debug")]
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, CpuFamily, DebugCommand, DebugResponse, DisassemblyLine,
    NamedValue, RegisterField, RegisterSnapshot,
};
use adapter_api::{
    BinaryBlob, DebugValue, HostMouseButton, InstanceMap, ListProfilesRequest,
    ListProfilesResponse, MachineAdapter, MachineCommand, MachineCreateRequest,
    MachineCreateResponse, MachineInstanceCallRequest, MachineInstanceCallResponse,
    MachineInstanceHandle, MachineMetadata, MachineOptionInfo, MachineOptionKind, MachineProfile,
    MachineResponse, StepResult,
};

/// A machine as the shell sees it. What has a default is what a machine need not have.
pub trait Emulated: Clone + Send + 'static {
    const ADAPTER_ID: &'static str;
    const VERSION: &'static str;

    fn profiles() -> Vec<MachineProfile>;
    fn create(request: &MachineCreateRequest) -> Result<Self, String>;
    /// The metadata; the frame rate in it is also what `GetClockHz` and `GetFrameRate` answer (clocks a second, clocks a frame).
    fn metadata(&self) -> MachineMetadata;

    /// One instruction: the clocks it took and whether a frame ended in it.
    fn step(&mut self) -> (u32, bool);
    fn pc(&self) -> u64;
    /// The processor stands still for good (a 6502 that jammed). A `HALT` that waits for an interrupt is not that.
    fn stopped(&self) -> bool {
        false
    }
    fn reset(&mut self);
    fn frame(&self) -> (u32, u32, Vec<u8>);
    fn audio(&mut self) -> Vec<f32>;
    fn save_state(&self) -> Vec<u8>;
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String>;
    /// A read of the processor's memory that changes nothing.
    fn peek(&self, address: u64) -> u8;
    /// Presses or releases a key by its name in the profile's `key_names`; false when there is none of that name.
    fn key(&mut self, name: &str, pressed: bool) -> bool;
    fn mouse_moved(&mut self, _dx: i32, _dy: i32) {}
    fn mouse_button(&mut self, _button: &HostMouseButton, _pressed: bool) {}
    /// The commands the shell has no answer to: media, printers, programs. `None`: this machine has not either.
    fn other(&mut self, _command: &MachineCommand) -> Option<Result<MachineResponse, String>> {
        None
    }
    /// The copy made for run-ahead must own no file.
    fn detach_files(&mut self) {}

    #[cfg(feature = "debug")]
    fn registers(&self) -> RegisterSnapshot;
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String>;
    #[cfg(feature = "debug")]
    fn disassemble(&self, address: u64) -> (String, usize);
    /// The memory spaces by name and address width. The first is the processor's.
    #[cfg(feature = "debug")]
    fn spaces(&self) -> Vec<(&'static str, u8)>;
    #[cfg(feature = "debug")]
    fn peek_space(&self, space: &str, address: u64) -> Option<u8>;
    /// Writes a memory space the way the debugger wants it: RAM only, without the side effects of registers.
    #[cfg(feature = "debug")]
    fn poke_space(&mut self, space: &str, address: u64, value: u8) -> bool;
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot>;
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &[]
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, _bits: u32) {}
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &[]
    }
    #[cfg(feature = "debug")]
    fn write_log(&mut self) -> Option<&mut write_log::WriteLog> {
        None
    }
}

struct Record<M> {
    machine: M,
    #[cfg(feature = "debug")]
    breakpoints: Vec<u64>,
}

struct State<M> {
    next: MachineInstanceHandle,
    instances: InstanceMap<Record<M>>,
}

impl<M> State<M> {
    fn insert(&mut self, record: Record<M>) -> MachineInstanceHandle {
        let handle = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.instances.insert(handle, record);
        handle
    }
}

/// The `MachineAdapter` of a machine type.
pub struct Shell<M> {
    state: OnceLock<Mutex<State<M>>>,
}

impl<M: Emulated> Default for Shell<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: Emulated> Shell<M> {
    pub const fn new() -> Self {
        Self {
            state: OnceLock::new(),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State<M>>, String> {
        self.state
            .get_or_init(|| {
                Mutex::new(State {
                    next: 1,
                    instances: InstanceMap::default(),
                })
            })
            .lock()
            .map_err(|_| "adapter state mutex poisoned".to_string())
    }

    /// The hot paths: `none` for a machine that crashed or is not there.
    fn with<T: Copy>(
        &self,
        handle: MachineInstanceHandle,
        none: T,
        f: impl FnOnce(&mut M) -> T,
    ) -> T {
        if has_crashed() {
            return none;
        }
        guarded("step", none, || {
            self.lock()
                .ok()
                .and_then(|mut s| s.instances.get_mut(&handle).map(|r| f(&mut r.machine)))
                .unwrap_or(none)
        })
    }
}

fn unknown(handle: MachineInstanceHandle) -> String {
    format!("unknown machine instance handle {handle}")
}

fn answer<M: Emulated>(
    record: &mut Record<M>,
    command: MachineCommand,
) -> Result<MachineResponse, String> {
    let m = &mut record.machine;
    Ok(match command {
        MachineCommand::GetClockHz => MachineResponse::ClockHz(m.metadata().frame_rate.0.into()),
        MachineCommand::GetFrameHz => {
            let (clock, frame) = m.metadata().frame_rate;
            MachineResponse::FrameHz(((clock + frame / 2) / frame.max(1)).into())
        }
        MachineCommand::GetFrameRate => {
            let (clock, frame) = m.metadata().frame_rate;
            MachineResponse::FrameRate(clock, frame)
        }
        // the machines raise their own
        MachineCommand::RequestInterrupt => MachineResponse::Ack,
        MachineCommand::Reset => {
            m.reset();
            MachineResponse::Ack
        }
        MachineCommand::Step => {
            let (cycles, _) = m.step();
            MachineResponse::Step(StepResult {
                cycles,
                pc: m.pc(),
                halted: m.stopped(),
            })
        }
        MachineCommand::IsHalted => MachineResponse::Halted(m.stopped()),
        MachineCommand::GetPc => MachineResponse::Pc(m.pc()),
        MachineCommand::ReadMemory { address, len, .. } => MachineResponse::Memory(
            (0..u64::from(len))
                .map(|i| m.peek(address.wrapping_add(i)))
                .collect(),
        ),
        MachineCommand::KeyEvent { key, pressed } => {
            let id = m.metadata().machine_id;
            // the profile's name for it: the host may send an alias
            let known = M::profiles()
                .into_iter()
                .find(|p| p.machine_id == id)
                .and_then(|p| p.key_names.into_iter().find(|k| k.matches(&key)))
                .map(|k| k.name);
            if !m.key(known.as_deref().unwrap_or(&key), pressed) {
                return Err(format!("unknown key \"{key}\" (try --list-keys)"));
            }
            MachineResponse::Ack
        }
        MachineCommand::MouseMotion { dx, dy } => {
            m.mouse_moved(dx.into(), dy.into());
            MachineResponse::Ack
        }
        MachineCommand::MouseButton { button, pressed } => {
            m.mouse_button(&button, pressed);
            MachineResponse::Ack
        }
        MachineCommand::RenderFrame => {
            let (width, height, rgb) = m.frame();
            MachineResponse::Frame { width, height, rgb }
        }
        MachineCommand::DrainAudio => {
            let meta = m.metadata();
            MachineResponse::AudioPcm {
                channels: meta.audio_channels,
                sample_rate: meta.audio_sample_rate,
                samples: m.audio(),
            }
        }
        MachineCommand::SaveState => MachineResponse::StateBlob(m.save_state()),
        MachineCommand::LoadState { bytes } => {
            m.load_state(&bytes)?;
            MachineResponse::Ack
        }
        #[cfg(feature = "debug")]
        MachineCommand::Debug(command) => MachineResponse::Debug(debug(record, command)?),
        other => {
            return m.other(&other).unwrap_or_else(|| {
                Err("unsupported: this machine has nothing that answers this command".to_string())
            });
        }
    })
}

#[cfg(feature = "debug")]
fn debug<M: Emulated>(
    record: &mut Record<M>,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    let m = &mut record.machine;
    let names =
        |list: &[&str]| DebugResponse::Names(list.iter().map(ToString::to_string).collect());
    let main = m.spaces()[0].0;
    Ok(match command {
        DebugCommand::Pause | DebugCommand::Resume => DebugResponse::Ack,
        DebugCommand::StepInstruction | DebugCommand::StepOver => {
            m.step();
            DebugResponse::Ack
        }
        DebugCommand::SetBreakpoint { address } => {
            if let Err(at) = record.breakpoints.binary_search(&address) {
                record.breakpoints.insert(at, address);
            }
            DebugResponse::Ack
        }
        DebugCommand::ClearBreakpoint { address } => {
            record.breakpoints.retain(|b| *b != address);
            DebugResponse::Ack
        }
        DebugCommand::ClearAllBreakpoints => {
            record.breakpoints.clear();
            DebugResponse::Ack
        }
        DebugCommand::ListBreakpoints => DebugResponse::Breakpoints(record.breakpoints.clone()),
        DebugCommand::GetRegisters => DebugResponse::Registers(m.registers()),
        DebugCommand::SetRegister { name, value } => {
            m.set_register(&name, value)?;
            DebugResponse::Ack
        }
        DebugCommand::GetAddressSpaces => DebugResponse::AddressSpaces(
            m.spaces()
                .into_iter()
                .map(|(name, bits)| AddressSpaceInfo {
                    name: name.to_string(),
                    addr_width_bits: bits,
                    bank_context: Vec::new(),
                })
                .collect(),
        ),
        DebugCommand::ReadMemory {
            address,
            len,
            space,
        } => {
            let space = space.as_deref().unwrap_or(main);
            (0..u64::from(len))
                .map(|i| m.peek_space(space, address.wrapping_add(i)))
                .collect::<Option<Vec<u8>>>()
                .map(DebugResponse::Memory)
                .ok_or_else(|| no_space(m, space))?
        }
        DebugCommand::WriteMemory {
            address,
            bytes,
            space,
        } => {
            let space = space.as_deref().unwrap_or(main);
            for (i, b) in bytes.iter().enumerate() {
                let at = address.wrapping_add(i as u64);
                if m.peek_space(space, at).is_none() {
                    return Err(no_space(m, space));
                }
                if !m.poke_space(space, at, *b) {
                    return Err(format!("{at:#X} in \"{space}\" is not RAM"));
                }
            }
            DebugResponse::Ack
        }
        DebugCommand::GetDisassembly { start, lines } => {
            let mut at = start.unwrap_or_else(|| m.pc());
            let mask = (1u64 << m.spaces()[0].1) - 1;
            let mut out = Vec::new();
            for _ in 0..lines {
                let (text, len) = m.disassemble(at);
                let bytes = (0..len as u64)
                    .map(|i| m.peek(at.wrapping_add(i) & mask))
                    .collect();
                out.push(DisassemblyLine {
                    address: at,
                    bytes,
                    text,
                });
                at = at.wrapping_add(len.max(1) as u64) & mask;
            }
            DebugResponse::Disassembly(out)
        }
        DebugCommand::GetChipSnapshots => DebugResponse::ChipSnapshots(m.chips()),
        DebugCommand::GetMachineMetadata => DebugResponse::MachineMetadata(m.metadata()),
        DebugCommand::GetMediaSnapshot => match m.other(&MachineCommand::GetMediaSnapshot) {
            Some(Ok(MachineResponse::MediaSnapshot(s))) => DebugResponse::MediaSnapshot(s),
            _ => return Err("unsupported: this machine has no media to describe".to_string()),
        },
        DebugCommand::Layers => names(m.layers()),
        DebugCommand::HideLayers { hidden } => {
            let bits = adapter_api::layer_bits(m.layers(), &hidden)?;
            m.hide_layers(bits);
            DebugResponse::Ack
        }
        DebugCommand::WriteLogChips => names(m.log_chips()),
        DebugCommand::SetWriteLog { chips } => {
            let known = m.log_chips();
            m.write_log()
                .ok_or("this machine keeps no write log")?
                .enable(known, &chips)?;
            DebugResponse::Ack
        }
        DebugCommand::TakeWriteLog => {
            DebugResponse::WriteLog(m.write_log().map(|l| l.take()).unwrap_or_default())
        }
        DebugCommand::OnCpu { command, .. } => debug(record, *command)?,
    })
}

#[cfg(feature = "debug")]
fn no_space<M: Emulated>(m: &M, space: &str) -> String {
    let known: Vec<_> = m.spaces().iter().map(|s| s.0).collect();
    format!("unknown memory space \"{space}\" ({})", known.join(", "))
}

impl<M: Emulated> MachineAdapter for Shell<M> {
    fn id(&self) -> &'static str {
        M::ADAPTER_ID
    }

    fn version(&self) -> &'static str {
        M::VERSION
    }

    fn list_profiles(&self, _: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
        guarded_call("list_profiles", || {
            Ok(ListProfilesResponse {
                profiles: M::profiles(),
            })
        })
    }

    fn create_instance(
        &self,
        request: MachineCreateRequest,
    ) -> Result<MachineCreateResponse, String> {
        guarded_call("create_instance", || {
            let machine = M::create(&request)?;
            let metadata = machine.metadata();
            let instance = self.lock()?.insert(Record {
                machine,
                #[cfg(feature = "debug")]
                breakpoints: Vec::new(),
            });
            Ok(MachineCreateResponse { instance, metadata })
        })
    }

    fn destroy_instance(&self, handle: MachineInstanceHandle) -> Result<(), String> {
        guarded_call("destroy_instance", || {
            self.lock()?
                .instances
                .remove(&handle)
                .map(drop)
                .ok_or_else(|| unknown(handle))
        })
    }

    fn instance_call(
        &self,
        handle: MachineInstanceHandle,
        request: MachineInstanceCallRequest,
    ) -> Result<MachineInstanceCallResponse, String> {
        guarded_call("instance_call", || {
            let mut state = self.lock()?;
            let record = state
                .instances
                .get_mut(&handle)
                .ok_or_else(|| unknown(handle))?;
            answer(record, request.command).map(|response| MachineInstanceCallResponse { response })
        })
    }

    fn step(&self, handle: MachineInstanceHandle) -> u32 {
        self.step_frame(handle).0
    }

    fn step_frame(&self, handle: MachineInstanceHandle) -> (u32, bool) {
        self.with(handle, (if has_crashed() { 4 } else { 0 }, false), M::step)
    }

    fn halted(&self, handle: MachineInstanceHandle) -> bool {
        self.with(handle, true, |m| m.stopped())
    }

    fn pc(&self, handle: MachineInstanceHandle) -> u64 {
        self.with(handle, 0, |m| m.pc())
    }

    fn clone_instance(
        &self,
        handle: MachineInstanceHandle,
    ) -> Option<Result<MachineInstanceHandle, String>> {
        let mut state = self.lock().ok()?;
        let mut machine = state.instances.get(&handle)?.machine.clone();
        machine.detach_files();
        Some(Ok(state.insert(Record {
            machine,
            #[cfg(feature = "debug")]
            breakpoints: Vec::new(),
        })))
    }
}

/// A named blob of the request.
pub fn blob<'a>(request: &'a MachineCreateRequest, key: &str) -> Option<&'a [u8]> {
    let found = |b: &&BinaryBlob| b.key.eq_ignore_ascii_case(key);
    request.roms.iter().find(found).map(|b| b.bytes.as_slice())
}

/// The value of an enum or text option, or what it is without one.
pub fn choice<'a>(request: &'a MachineCreateRequest, key: &str, default: &'a str) -> &'a str {
    match request
        .options
        .iter()
        .find(|o| o.key == key)
        .map(|o| &o.value)
    {
        Some(DebugValue::Text(v)) => v,
        _ => default,
    }
}

/// Whether a yes or no option is on.
pub fn flag(request: &MachineCreateRequest, key: &str) -> bool {
    request
        .options
        .iter()
        .any(|o| o.key == key && o.value == DebugValue::Bool(true))
}

fn option(
    key: &str,
    kind: MachineOptionKind,
    default: Option<&str>,
    required: bool,
    description: &str,
) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind,
        default: default.map(|d| DebugValue::Text(d.to_string())),
        required,
        description: description.to_string(),
    }
}

pub fn file_option(key: &str, required: bool, description: &str) -> MachineOptionInfo {
    option(key, MachineOptionKind::File, None, required, description)
}

pub fn text_option(key: &str, default: Option<&str>, description: &str) -> MachineOptionInfo {
    option(key, MachineOptionKind::Text, default, false, description)
}

/// A yes or no option, off unless given. [`flag`] reads it.
pub fn bool_option(key: &str, description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        default: Some(DebugValue::Bool(false)),
        ..option(key, MachineOptionKind::Bool, None, false, description)
    }
}

/// An option with a fixed set of values, the first being the default.
pub fn enum_option(key: &str, choices: &[&str], description: &str) -> MachineOptionInfo {
    let kind = MachineOptionKind::Enum {
        choices: choices.iter().map(ToString::to_string).collect(),
    };
    option(key, kind, Some(choices[0]), false, description)
}

#[cfg(feature = "debug")]
pub fn register(name: &str, value: u64, width_bits: u16) -> RegisterField {
    RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value,
        width_bits,
    }
}

/// The registers and flags of a Z80, from the core's own list.
#[cfg(feature = "debug")]
pub fn z80_registers(list: Vec<(&'static str, u64)>) -> RegisterSnapshot {
    let f = list
        .iter()
        .find(|(n, _)| *n == "AF")
        .map_or(0, |(_, v)| *v as u8);
    let fields = list
        .into_iter()
        .map(|(name, value)| {
            register(
                name,
                value,
                if matches!(name, "I" | "R" | "IM" | "IFF1" | "IFF2") {
                    8
                } else {
                    16
                },
            )
        })
        .collect();
    snapshot(
        CpuFamily::Z80,
        fields,
        f,
        &[
            ("S", 0x80),
            ("Z", 0x40),
            ("H", 0x10),
            ("P/V", 0x04),
            ("N", 0x02),
            ("C", 0x01),
        ],
    )
}

/// The registers and flags of a 6502, from the core's own list; `p` is the status byte.
#[cfg(feature = "debug")]
pub fn mos6502_registers(list: Vec<(&'static str, u64)>, p: u8) -> RegisterSnapshot {
    let fields = list
        .into_iter()
        .map(|(name, value)| register(name, value, if name == "PC" { 16 } else { 8 }))
        .collect();
    snapshot(
        CpuFamily::Mos6502,
        fields,
        p,
        &[
            ("N", 0x80),
            ("V", 0x40),
            ("D", 0x08),
            ("I", 0x04),
            ("Z", 0x02),
            ("C", 0x01),
        ],
    )
}

/// A register view with its flags as (name, bit of `status`).
#[cfg(feature = "debug")]
pub fn snapshot(
    family: CpuFamily,
    registers: Vec<RegisterField>,
    status: u8,
    flags: &[(&str, u8)],
) -> RegisterSnapshot {
    RegisterSnapshot {
        cpu_family: family,
        registers,
        flags: flags
            .iter()
            .map(|(name, bit)| NamedValue {
                key: name.to_string(),
                value: DebugValue::Bool(status & bit != 0),
            })
            .collect(),
    }
}
