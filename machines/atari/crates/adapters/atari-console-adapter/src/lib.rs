//! The Atari consoles with a 6502: the glue between the host's typed requests and the machine crates.
#![forbid(unsafe_code)]

mod lynx;
mod pro;
mod vcs;

#[cfg(feature = "debug")]
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, DisassemblyLine, RegisterField,
    RegisterSnapshot,
};
use adapter_api::{
    CartridgeStatus, DebugValue, FnAdapter, ListProfilesRequest, ListProfilesResponse,
    MachineAdapter, MachineCommand, MachineCreateRequest, MachineCreateResponse,
    MachineInstanceCallRequest, MachineInstanceCallResponse, MachineKeyInfo, MachineMetadata,
    MachineOptionInfo, MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSlot,
    MediaSnapshot, StepResult,
};
#[cfg(feature = "debug")]
use adapter_api::{CpuFamily, NamedValue};
use machine::Machine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

/// The keys that are down and the switches that are on.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Input {
    held: BTreeSet<String>,
    switches: BTreeSet<String>,
}

/// What a console gives the shared adapter.
#[cfg_attr(not(feature = "debug"), allow(dead_code))]
trait Console: Send {
    fn machine(&self) -> &dyn Machine;
    fn machine_mut(&mut self) -> &mut dyn Machine;
    /// Complete frames since power-on.
    fn frames(&self) -> u64;
    fn profile(&self) -> MachineProfile;
    /// Whether a press of `key` flips it, not holds it.
    fn is_switch(&self, key: &str) -> bool;
    fn apply(&mut self, input: &Input);
    /// Controls that move while a key is down.
    fn new_frame(&mut self, _input: &Input) {}
    fn input_state(&self) -> Vec<u16> {
        Vec::new()
    }
    fn restore_input(&mut self, _state: &[u16]) -> Result<(), String> {
        Ok(())
    }
    /// What the profile does not already say; the adapter adds the rates.
    fn metadata(&self) -> MachineMetadata;
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String>;
    fn stack(&self) -> u8;
    /// The layers of the picture a debugger can hide; the 7800's display lists and the Lynx's sprites are not layers.
    fn layers(&self) -> &'static [&'static str] {
        &[]
    }
    /// Hides these, a bit each.
    fn hide_layers(&mut self, _hidden: u32) {}
    /// The chips whose register writes can be logged.
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str];
    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> &mut write_log::WriteLog;
    /// Instruction text and length.
    fn disassemble(&self, bytes: &[u8], address: u16) -> (String, usize) {
        mos6502::disassemble::disassemble(bytes, address)
    }
    fn chips(&self) -> Vec<(&'static str, Vec<(String, u64)>)>;
    fn cartridge(&self) -> CartridgeStatus;
    /// Another cartridge and a power cycle.
    fn insert(&mut self, rom: Vec<u8>) -> Result<(), String>;
}

fn keys(names: &[String]) -> Vec<MachineKeyInfo> {
    adapter_api::key_infos(names.iter().map(String::as_str))
}

fn file(key: &str, required: bool, description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::File,
        default: None,
        required,
        description: description.to_string(),
    }
}

struct Instance {
    console: Box<dyn Console>,
    input: Input,
    breakpoints: BTreeSet<u64>,
    paused: bool,
}

#[derive(Serialize, Deserialize)]
struct State {
    magic: [u8; 4],
    machine: Vec<u8>,
    input: Input,
    extra: Vec<u16>,
}

const STATE_LIMIT: usize = 67_108_864;

impl Instance {
    fn create(request: MachineCreateRequest) -> Result<Self, String> {
        let mut options = BTreeMap::new();
        for option in request.options {
            let DebugValue::Text(value) = option.value else {
                return Err(format!("option {:?} takes text", option.key));
            };
            options.insert(option.key, value);
        }
        let mut roms = BTreeMap::new();
        for blob in request.roms {
            if roms.insert(blob.key.clone(), blob.bytes).is_some() {
                return Err(format!("duplicate ROM {:?}", blob.key));
            }
        }
        let rom = roms.remove("rom").ok_or("missing rom")?;
        let option = |key: &str| options.get(key).cloned();
        let console: Box<dyn Console> = match request.machine_id.as_str() {
            vcs::ID => Box::new(vcs::Vcs::new(rom, option)?),
            pro::ID => pro::create(rom, roms.remove("rom_bios"), option)?,
            lynx::ID => Box::new(lynx::create(rom, roms.remove("rom_bios"), option)?),
            other => return Err(format!("unknown Machine {other:?}")),
        };
        let profile = console.profile();
        if let Some(key) = options
            .keys()
            .chain(roms.keys())
            .find(|key| !profile.options.iter().any(|o| o.key == **key))
        {
            return Err(format!("unknown option {key:?}"));
        }
        let mut instance = Self {
            console,
            input: Input::default(),
            breakpoints: BTreeSet::new(),
            paused: false,
        };
        instance.console.apply(&instance.input);
        Ok(instance)
    }

    fn machine(&self) -> &dyn Machine {
        self.console.machine()
    }

    /// One instruction, and whether a frame ended in it.
    fn step(&mut self) -> (u32, bool) {
        if self.paused || self.breakpoints.contains(&self.machine().pc()) {
            self.paused = true;
            return (4, false);
        }
        let frame = self.console.frames();
        let cycles = self.console.machine_mut().step();
        let ended = self.console.frames() != frame;
        if ended {
            self.console.new_frame(&self.input);
        }
        (cycles, ended)
    }

    fn key(&mut self, name: &str, pressed: bool) -> Result<(), String> {
        let name = self
            .console
            .profile()
            .key_names
            .into_iter()
            .find(|key| key.matches(name))
            .ok_or_else(|| format!("unknown Machine key {name:?}"))?
            .name;
        if self.console.is_switch(&name) {
            // only the press moves a switch; a repeat of a held key does not
            if pressed && self.input.held.insert(name.clone()) {
                if !self.input.switches.remove(&name) {
                    self.input.switches.insert(name);
                }
            } else if !pressed {
                self.input.held.remove(&name);
            }
        } else if pressed {
            self.input.held.insert(name);
        } else {
            self.input.held.remove(&name);
        }
        self.console.apply(&self.input);
        Ok(())
    }

    fn metadata(&self) -> MachineMetadata {
        let rate = self.machine().frame_rate();
        MachineMetadata {
            frame_rate: (rate.num, rate.den),
            audio_channels: 1,
            audio_sample_rate: machine::AUDIO_SAMPLE_RATE,
            ..self.console.metadata()
        }
    }

    fn memory(&self, address: u64, len: u32, space: Option<&str>) -> Result<Vec<u8>, String> {
        check_memory(address, len as usize, space)?;
        Ok((0..len)
            .map(|i| {
                self.machine()
                    .read_memory((address + u64::from(i)) & 0xffff)
            })
            .collect())
    }

    fn write_memory(&mut self, address: u64, bytes: &[u8]) -> Result<u32, String> {
        check_memory(address, bytes.len(), None)?;
        Ok(self.console.machine_mut().load(address, bytes) as u32)
    }

    fn media(&self) -> MediaSnapshot {
        MediaSnapshot {
            tape: None,
            disks: Vec::new(),
            cartridge: Some(self.console.cartridge()),
        }
    }

    #[cfg(feature = "debug")]
    fn debug(&mut self, mut command: DebugCommand) -> Result<DebugResponse, String> {
        while let DebugCommand::OnCpu {
            cpu,
            command: nested,
        } = command
        {
            if cpu != "main" {
                return Err(format!("unknown CPU {cpu:?}"));
            }
            command = *nested;
        }
        Ok(match command {
            DebugCommand::Pause => {
                self.paused = true;
                DebugResponse::Ack
            }
            DebugCommand::Resume => {
                self.paused = false;
                DebugResponse::Ack
            }
            DebugCommand::StepInstruction => {
                self.console.machine_mut().step();
                DebugResponse::Ack
            }
            DebugCommand::StepOver => {
                let pc = self.machine().pc();
                let stack = self.console.stack();
                let call = self.machine().read_memory(pc) == 0x20;
                self.console.machine_mut().step();
                if call {
                    let mut left = 100_000;
                    while self.machine().pc() != (pc + 3) & 0xffff || self.console.stack() != stack
                    {
                        if self.breakpoints.contains(&self.machine().pc()) {
                            self.paused = true;
                            break;
                        }
                        if self.machine().halted() || left == 0 {
                            return Err("step-over did not return".to_string());
                        }
                        left -= 1;
                        self.console.machine_mut().step();
                    }
                }
                DebugResponse::Ack
            }
            DebugCommand::SetBreakpoint { address } => {
                check_memory(address, 0, None)?;
                self.breakpoints.insert(address);
                DebugResponse::Ack
            }
            DebugCommand::ClearBreakpoint { address } => {
                self.breakpoints.remove(&address);
                DebugResponse::Ack
            }
            DebugCommand::ClearAllBreakpoints => {
                self.breakpoints.clear();
                DebugResponse::Ack
            }
            DebugCommand::ListBreakpoints => {
                DebugResponse::Breakpoints(self.breakpoints.iter().copied().collect())
            }
            DebugCommand::GetRegisters => {
                let registers = self.machine().registers();
                let p = registers
                    .iter()
                    .find(|(name, _)| *name == "P")
                    .map_or(0, |&(_, value)| value);
                DebugResponse::Registers(RegisterSnapshot {
                    cpu_family: CpuFamily::Mos6502,
                    registers: registers
                        .into_iter()
                        .map(|(name, value)| RegisterField {
                            bank: "main".to_string(),
                            name: name.to_string(),
                            value,
                            width_bits: if name == "PC" { 16 } else { 8 },
                        })
                        .collect(),
                    flags: [
                        ("N", 7),
                        ("V", 6),
                        ("B", 4),
                        ("D", 3),
                        ("I", 2),
                        ("Z", 1),
                        ("C", 0),
                    ]
                    .into_iter()
                    .map(|(name, bit)| NamedValue {
                        key: name.to_string(),
                        value: DebugValue::Bool(p & (1 << bit) != 0),
                    })
                    .collect(),
                })
            }
            DebugCommand::SetRegister { name, value } => {
                self.console.set_register(&name, value)?;
                DebugResponse::Ack
            }
            DebugCommand::GetAddressSpaces => {
                DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                    name: "cpu".to_string(),
                    addr_width_bits: 16,
                    bank_context: Vec::new(),
                }])
            }
            DebugCommand::ReadMemory {
                address,
                len,
                space,
            } => DebugResponse::Memory(self.memory(address, len, space.as_deref())?),
            DebugCommand::WriteMemory {
                address,
                bytes,
                space,
            } => {
                check_memory(address, bytes.len(), space.as_deref())?;
                if (self.write_memory(address, &bytes)? as usize) < bytes.len() {
                    return Err("only RAM can be written".to_string());
                }
                DebugResponse::Ack
            }
            DebugCommand::GetDisassembly { start, lines } => {
                let mut address = start.unwrap_or(self.machine().pc());
                check_memory(address, lines as usize, None)?;
                let mut output = Vec::new();
                for _ in 0..lines {
                    let raw = self.memory(address, 3, None)?;
                    let (text, len) = self.console.disassemble(&raw, address as u16);
                    output.push(DisassemblyLine {
                        address,
                        bytes: raw[..len].to_vec(),
                        text,
                    });
                    address = (address + len as u64) & 0xffff;
                }
                DebugResponse::Disassembly(output)
            }
            DebugCommand::GetMachineMetadata => DebugResponse::MachineMetadata(self.metadata()),
            DebugCommand::GetChipSnapshots => DebugResponse::ChipSnapshots(
                self.console
                    .chips()
                    .into_iter()
                    .map(|(chip, fields)| ChipSnapshot {
                        chip_id: chip.to_string(),
                        fields: fields
                            .into_iter()
                            .map(|(key, value)| NamedValue {
                                key,
                                value: DebugValue::U64(value),
                            })
                            .collect(),
                        blobs: Vec::new(),
                    })
                    .collect(),
            ),
            DebugCommand::GetMediaSnapshot => DebugResponse::MediaSnapshot(self.media()),
            DebugCommand::Layers => DebugResponse::Names(
                self.console
                    .layers()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            ),
            DebugCommand::HideLayers { hidden } => {
                let bits = adapter_api::layer_bits(self.console.layers(), &hidden)?;
                self.console.hide_layers(bits);
                DebugResponse::Ack
            }
            DebugCommand::WriteLogChips => DebugResponse::Names(
                self.console
                    .log_chips()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            ),
            DebugCommand::SetWriteLog { chips } => {
                let known = self.console.log_chips();
                self.console.write_log_mut().enable(known, &chips)?;
                DebugResponse::Ack
            }
            DebugCommand::TakeWriteLog => {
                DebugResponse::WriteLog(self.console.write_log_mut().take())
            }
            DebugCommand::OnCpu { .. } => unreachable!("CPU selector removed"),
        })
    }

    fn command(&mut self, command: MachineCommand) -> Result<MachineResponse, String> {
        use MachineCommand as C;
        use MachineResponse as R;
        Ok(match command {
            C::GetClockHz => R::ClockHz(self.machine().clock_hz()),
            C::GetFrameHz => R::FrameHz(self.machine().frame_hz()),
            C::GetKeyNames => return Err("unsupported: GetKeyNames".to_string()),
            C::GetFrameRate => {
                let rate = self.machine().frame_rate();
                R::FrameRate(rate.num, rate.den)
            }
            C::RequestInterrupt | C::SetBorder { .. } => R::Ack,
            C::Step => {
                let (cycles, _) = self.step();
                R::Step(StepResult {
                    cycles,
                    pc: self.machine().pc(),
                    halted: self.machine().halted(),
                })
            }
            C::GetPc => R::Pc(self.machine().pc()),
            C::IsHalted => R::Halted(self.machine().halted()),
            C::Reset => {
                #[cfg(feature = "debug")]
                let log = std::mem::take(self.console.write_log_mut());
                self.console.machine_mut().reset();
                #[cfg(feature = "debug")]
                {
                    *self.console.write_log_mut() = log;
                }
                self.console.apply(&self.input);
                R::Ack
            }
            C::ReadMemory {
                address,
                len,
                space,
            } => R::Memory(self.memory(address, len, space.as_deref())?),
            C::WriteMemory {
                address,
                bytes,
                space,
            } => {
                check_memory(address, bytes.len(), space.as_deref())?;
                R::BytesWritten(self.write_memory(address, &bytes)?)
            }
            C::LoadBytes { address, bytes } => R::BytesWritten(self.write_memory(address, &bytes)?),
            C::SetPc { address } => {
                check_memory(address, 0, None)?;
                self.console.machine_mut().set_pc(address);
                R::Ack
            }
            C::AttachMedia {
                slot: MediaSlot::Cartridge { slot: 0 },
                kind: MediaKind::Cartridge,
                bytes,
                options,
                ..
            } => {
                if !options.is_empty() {
                    return Err("cartridges take no options here".to_string());
                }
                #[cfg(feature = "debug")]
                let log = self.console.write_log_mut().clone();
                self.console.insert(bytes)?;
                #[cfg(feature = "debug")]
                {
                    *self.console.write_log_mut() = log;
                }
                self.console.apply(&self.input);
                R::Ack
            }
            C::AttachMedia { .. } => return Err("this console takes cartridges only".to_string()),
            C::KeyEvent { key, pressed } => {
                self.key(&key, pressed)?;
                R::Ack
            }
            C::RenderFrame => {
                let (width, height, rgb) = self.machine().render_frame().ok_or("no picture yet")?;
                R::Frame { width, height, rgb }
            }
            C::DrainAudio => R::AudioPcm {
                channels: 1,
                sample_rate: machine::AUDIO_SAMPLE_RATE,
                samples: self.console.machine_mut().drain_audio(),
            },
            C::SaveState => R::StateBlob(
                bincode::serde::encode_to_vec(
                    State {
                        magic: *b"A2CN",
                        machine: self.machine().save_state(),
                        input: self.input.clone(),
                        extra: self.console.input_state(),
                    },
                    bincode::config::standard(),
                )
                .map_err(|e| format!("cannot encode the state: {e}"))?,
            ),
            C::LoadState { bytes } => {
                let (state, used): (State, usize) = bincode::serde::decode_from_slice(
                    &bytes,
                    bincode::config::standard().with_limit::<STATE_LIMIT>(),
                )
                .map_err(|e| format!("invalid state: {e}"))?;
                let names = self.console.profile().key_names;
                if used != bytes.len()
                    || state.magic != *b"A2CN"
                    || state
                        .input
                        .held
                        .iter()
                        .chain(&state.input.switches)
                        .any(|name| !names.iter().any(|key| key.name == *name))
                {
                    return Err("invalid state header, keys or trailing bytes".to_string());
                }
                let before = self.console.input_state();
                self.console.restore_input(&state.extra)?;
                if let Err(e) = self.console.machine_mut().load_state(&state.machine) {
                    self.console.restore_input(&before)?;
                    return Err(e);
                }
                self.input = state.input;
                // the controllers are inputs that the machine does not save
                self.console.apply(&self.input);
                R::Ack
            }
            C::GetMediaSnapshot => R::MediaSnapshot(self.media()),
            #[cfg(feature = "debug")]
            C::Debug(command) => R::Debug(self.debug(command)?),
            C::TakePortHit => R::PortHit(None),
            _ => return Err("unsupported operation for an Atari console".to_string()),
        })
    }
}

fn check_memory(address: u64, len: usize, space: Option<&str>) -> Result<(), String> {
    if address > 0xffff || len > 65536 || space.is_some_and(|s| s != "cpu") {
        return Err(
            "a memory request takes a 16-bit address, at most 65536 bytes and the cpu space"
                .to_string(),
        );
    }
    Ok(())
}

struct Registry {
    next: u64,
    instances: BTreeMap<u64, Instance>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            next: 1,
            instances: BTreeMap::new(),
        })
    })
}

fn with_instance<T>(
    id: u64,
    f: impl FnOnce(&mut Instance) -> Result<T, String>,
) -> Result<T, String> {
    let mut registry = registry().lock().map_err(|_| "registry poisoned")?;
    f(registry
        .instances
        .get_mut(&id)
        .ok_or_else(|| format!("unknown Machine instance {id}"))?)
}

fn list_profiles(_request: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: vec![vcs::profile(), pro::profile(), lynx::profile()],
        })
    })
}

fn create_instance(request: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || {
        let instance = Instance::create(request)?;
        let metadata = instance.metadata();
        let mut registry = registry().lock().map_err(|_| "registry poisoned")?;
        let id = registry.next;
        registry.next = id.checked_add(1).ok_or("instance handles exhausted")?;
        registry.instances.insert(id, instance);
        Ok(MachineCreateResponse {
            instance: id,
            metadata,
        })
    })
}

fn destroy_instance(id: u64) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        let mut registry = registry().lock().map_err(|_| "registry poisoned")?;
        registry
            .instances
            .remove(&id)
            .map(drop)
            .ok_or_else(|| format!("unknown Machine instance {id}"))
    })
}

fn instance_call(
    id: u64,
    request: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    adapter_api::guard::guarded_call("instance_call", || {
        with_instance(id, |instance| {
            Ok(MachineInstanceCallResponse {
                response: instance.command(request.command)?,
            })
        })
    })
}

fn step_frame(id: u64) -> (u32, bool) {
    if adapter_api::guard::has_crashed() {
        return (4, false);
    }
    adapter_api::guard::guarded("step", (4, false), || {
        with_instance(id, |instance| Ok(instance.step())).expect("Atari console step failed")
    })
}

fn step(id: u64) -> u32 {
    step_frame(id).0
}

fn halted(id: u64) -> bool {
    adapter_api::guard::has_crashed()
        || adapter_api::guard::guarded("halted", 1u8, || {
            with_instance(id, |instance| Ok(u8::from(instance.machine().halted())))
                .expect("Atari console halted query failed")
        }) != 0
}

fn pc(id: u64) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || {
        with_instance(id, |instance| Ok(instance.machine().pc()))
            .expect("Atari console PC query failed")
    })
}

static ADAPTER: FnAdapter = FnAdapter {
    id: "retroclawd.atariconsole.machine",
    version: build_info::version_tag!(),
    list_profiles,
    create_instance,
    destroy_instance,
    instance_call,
    step,
    halted,
    pc,
    step_frame: Some(step_frame),
    clone_instance: None,
};

/// The consoles, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: &str) -> MachineCreateRequest {
        let mut rom = vec![0xea; 4096];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xf0]);
        rom[0xffc..0xffe].copy_from_slice(&[0, 0xf0]);
        MachineCreateRequest {
            machine_id: id.to_string(),
            region: None,
            options: Vec::new(),
            roms: vec![adapter_api::BinaryBlob {
                key: "rom".to_string(),
                bytes: rom,
            }],
        }
    }

    #[test]
    fn every_key_is_accepted_and_switches_flip_on_a_press() {
        let mut instance = Instance::create(request(vcs::ID)).unwrap();
        for key in vcs::profile().key_names {
            instance.key(&key.name, true).unwrap();
            instance.key(&key.name, false).unwrap();
        }
        assert_eq!(instance.input.switches.len(), 3);
        instance.key("ColorSwitch", true).unwrap();
        instance.key("ColorSwitch", true).unwrap();
        assert!(!instance.input.switches.contains("ColorSwitch"));
        assert!(instance.key("Joy3Up", true).is_err());
    }

    #[test]
    fn a_state_keeps_the_controls_and_a_bad_one_changes_nothing() {
        let mut instance = Instance::create(request(vcs::ID)).unwrap();
        instance.key("Reset", true).unwrap();
        let MachineResponse::StateBlob(saved) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        instance.key("Reset", false).unwrap();
        for _ in 0..100 {
            instance.step();
        }
        let mut bad = saved.clone();
        bad.push(0);
        assert!(
            instance
                .command(MachineCommand::LoadState { bytes: bad })
                .is_err()
        );
        instance
            .command(MachineCommand::LoadState {
                bytes: saved.clone(),
            })
            .unwrap();
        assert!(instance.input.held.contains("Reset"));
        let MachineResponse::StateBlob(again) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        assert_eq!(again, saved);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn the_log_of_register_writes_goes_on_after_a_reset_and_a_loaded_state() {
        let mut create = request(vcs::ID);
        // LDA #$42, STA COLUBK, JMP to it
        create.roms[0].bytes[..7].copy_from_slice(&[0xA9, 0x42, 0x85, 0x09, 0x4C, 0, 0xF0]);
        let mut instance = Instance::create(create).unwrap();
        let logged = |instance: &mut Instance| {
            for _ in 0..30 {
                instance.step();
            }
            match instance.debug(DebugCommand::TakeWriteLog).unwrap() {
                DebugResponse::WriteLog(entries) => entries,
                other => panic!("{other:?}"),
            }
        };
        assert!(logged(&mut instance).is_empty());
        let all = vec!["all".to_string()];
        instance
            .debug(DebugCommand::SetWriteLog { chips: all })
            .unwrap();
        let entries = logged(&mut instance);
        assert_eq!(entries.len(), 10);
        assert!(entries.iter().all(|e| (e.chip, e.value) == (0, 0x42)));
        // the loop takes 8 cycles of 3 colour clocks
        let at: Vec<u32> = entries.iter().map(|e| e.cycle.unwrap()).collect();
        assert_eq!((at[1] + 228 - at[0]) % 228, 24);
        let MachineResponse::StateBlob(bytes) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        instance
            .command(MachineCommand::LoadState { bytes })
            .unwrap();
        assert!(!logged(&mut instance).is_empty());
        instance.command(MachineCommand::Reset).unwrap();
        assert!(!logged(&mut instance).is_empty());
    }

    #[test]
    fn options_are_checked() {
        let mut wrong = request(vcs::ID);
        wrong.options.push(adapter_api::NamedValue {
            key: "speed".to_string(),
            value: DebugValue::Text("fast".to_string()),
        });
        assert!(Instance::create(wrong).is_err());
        assert!(Instance::create(request("atari-9999")).is_err());
    }
}
