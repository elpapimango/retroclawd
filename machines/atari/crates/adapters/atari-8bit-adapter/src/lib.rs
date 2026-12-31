//! Atari 8-bit machine adapter: the glue between the host's typed requests and the machine crates.
#[cfg(feature = "debug")]
use adapter_api::{
    AddressSpaceInfo, ChipSnapshot, DebugCommand, DebugResponse, DisassemblyLine, RegisterField,
    RegisterSnapshot,
};
use adapter_api::{
    BitmapExplorerDefaults, BitmapPaletteColor, CartridgeStatus, CpuFamily, CpuInfo, DebugValue,
    DiskStatus, ExecutionMode, FnAdapter, HostMouseButton, ListProfilesRequest,
    ListProfilesResponse, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCommand, MachineCreateRequest, MachineCreateResponse, MachineInstanceCallRequest,
    MachineInstanceCallResponse, MachineKeyInfo, MachineMetadata, MachineOptionInfo,
    MachineOptionKind, MachineProfile, MachineResponse, MediaKind, MediaSlot, MediaSnapshot,
    NamedValue, REQUIRED_MACHINE_DEBUG_CAPABILITIES, StepResult, TapeStatus,
};
use atari_8bit::console::{self, ConsolePorts};
use atari_8bit::{Artifacts, Atari800, Profile, Roms, Timing};
use machine::Machine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

const PROFILES: [Profile; 5] = [
    Profile::Atari800,
    Profile::Atari800Xl,
    Profile::Atari65Xe,
    Profile::Atari130Xe,
    Profile::Atari5200,
];
const COMBOS: &[(&str, &str)] = &[
    ("Exclamation", "Digit1"),
    ("DoubleQuote", "Digit2"),
    ("Hash", "Digit3"),
    ("Dollar", "Digit4"),
    ("Percent", "Digit5"),
    ("Ampersand", "Digit6"),
    ("Apostrophe", "Digit7"),
    ("At", "Digit8"),
    ("LeftParen", "Digit9"),
    ("RightParen", "Digit0"),
    ("Colon", "Semicolon"),
    ("Underscore", "Minus"),
    ("Pipe", "Equals"),
    ("Backslash", "Plus"),
    ("Caret", "Asterisk"),
    ("LeftBracket", "Comma"),
    ("RightBracket", "Period"),
    ("Question", "Slash"),
];
/// The 5200's four controllers: stick, two buttons, the keypad and Start/Pause/Reset.
fn console_key_names() -> Vec<MachineKeyInfo> {
    let all: Vec<_> = (1..=4)
        .flat_map(|port| {
            ["Up", "Down", "Left", "Right", "Fire1", "Fire2"]
                .into_iter()
                .chain(console::KEYPAD.iter().map(|&(name, _)| name))
                .map(move |key| format!("Joy{port}{}", pad_name(key)))
        })
        .collect();
    let mut names = adapter_api::key_infos(all.iter().map(String::as_str));
    let chars: Vec<(String, String)> = console::KEYPAD
        .iter()
        .filter_map(|&(name, _)| match name {
            "Star" => Some((name, "*")),
            "Hash" => Some((name, "#")),
            digit if digit.len() == 1 => Some((name, digit)),
            _ => None,
        })
        .map(|(name, text)| (format!("Joy1{}", pad_name(name)), text.to_string()))
        .collect();
    let chars: Vec<(&str, &str)> = chars
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_str()))
        .collect();
    adapter_api::set_key_chars(&mut names, &chars);
    names
}
/// A keypad digit's key is `Key0`..`Key9`, so that `Joy1Key1` is not mistaken for port 11.
fn pad_name(key: &str) -> String {
    if key.len() == 1 {
        format!("Key{key}")
    } else {
        key.to_string()
    }
}
/// Paddles with keys and a place on the mouse: the four of ports 1 and 2.
const PADDLES: usize = 4;
/// CPU cycles in which a held paddle key turns the knob by one step: the whole range in a second.
const PADDLE_STEP: u32 = 7_800;

fn key_names(model: Profile) -> Vec<MachineKeyInfo> {
    if model == Profile::Atari5200 {
        return console_key_names();
    }
    let mut names = adapter_api::key_infos(
        atari_8bit::KEYS
            .iter()
            .map(|&(name, _)| name)
            .chain([
                "ShiftLeft",
                "ShiftRight",
                "Control",
                "Break",
                "Start",
                "Select",
                "Option",
            ])
            .chain(COMBOS.iter().map(|&(name, _)| name)),
    );
    if model.is_xl_xe() {
        names.extend(adapter_api::key_infos(["Help"]));
    }
    let joysticks: Vec<_> = (1..=if model.is_xl_xe() { 2 } else { 4 })
        .flat_map(|port| {
            ["Up", "Down", "Left", "Right", "Fire1"].map(move |key| format!("Joy{port}{key}"))
        })
        .chain((1..=PADDLES).flat_map(|paddle| {
            ["Left", "Right", "Fire"].map(move |key| format!("Paddle{paddle}{key}"))
        }))
        .collect();
    names.extend(adapter_api::key_infos(joysticks.iter().map(String::as_str)));
    for key in &mut names {
        key.aliases = match key.name.as_str() {
            "Return" => vec!["Enter".to_string()],
            "Escape" => vec!["Esc".to_string()],
            "Control" => vec!["ControlLeft".to_string(), "ControlRight".to_string()],
            _ => Vec::new(),
        };
    }
    adapter_api::set_key_chars(
        &mut names,
        &[
            ("Space", " "),
            ("Semicolon", ";"),
            ("Plus", "+"),
            ("Asterisk", "*"),
            ("Minus", "-"),
            ("Equals", "="),
            ("Comma", ","),
            ("Period", "."),
            ("Slash", "/"),
            ("LessThan", "<"),
            ("GreaterThan", ">"),
            ("Exclamation", "!"),
            ("DoubleQuote", "\""),
            ("Hash", "#"),
            ("Dollar", "$"),
            ("Percent", "%"),
            ("Ampersand", "&"),
            ("Apostrophe", "'"),
            ("At", "@"),
            ("LeftParen", "("),
            ("RightParen", ")"),
            ("Colon", ":"),
            ("Underscore", "_"),
            ("Pipe", "|"),
            ("Backslash", "\\"),
            ("Caret", "^"),
            ("LeftBracket", "["),
            ("RightBracket", "]"),
            ("Question", "?"),
        ],
    );
    names
}
fn profile(model: Profile) -> MachineProfile {
    let file = |key: &str, required: bool, description: &str| MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::File,
        default: None,
        required,
        description: description.to_string(),
    };
    let choice = |key: &str, choices: &[&str], description: &str| MachineOptionInfo {
        key: key.to_string(),
        flag: key.replace('_', "-"),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: choices.iter().map(|c| c.to_string()).collect(),
        },
        default: Some(DebugValue::Text(choices[0].to_string())),
        required: false,
        description: description.to_string(),
    };
    let mut profile = MachineProfile {
        machine_id: model.id().to_string(),
        display_name: match model {
            Profile::Atari800 => "Atari 800",
            Profile::Atari800Xl => "Atari 800XL",
            Profile::Atari65Xe => "Atari 65XE",
            Profile::Atari130Xe => "Atari 130XE",
            Profile::Atari5200 => "Atari 5200",
        }
        .to_string(),
        cpu_family: CpuFamily::Mos6502,
        default_region: Some("pal".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::SaveState,
            MachineCapability::Debug,
            MachineCapability::Disk,
            MachineCapability::Tape,
            MachineCapability::Cartridge,
        ],
        media_kinds: vec![
            MediaKind::Program,
            MediaKind::Disk,
            MediaKind::Tape,
            MediaKind::Cartridge,
        ],
        options: vec![
            file(
                "rom_os",
                true,
                if model.is_xl_xe() {
                    "XL/XE OS ROM, exactly 16384 bytes; explicit original or replacement ROM"
                } else {
                    "Atari 800 OS ROM, exactly 10240 bytes; explicit original or replacement ROM"
                },
            ),
            file("rom_basic", false, "Optional 8192-byte BASIC ROM cartridge"),
            ExecutionMode::option_defaulting(
                ExecutionMode::Fast,
                "fast (default): instruction-batched accesses, not raster-exact; accurate: per-bus-cycle Chip clocks, DMA HALT, WSYNC and interrupt polling",
            ),
            choice(
                "mouse",
                &["off", "paddles"],
                "Paddles in place of the joysticks, two on each port: paddle 1 on the mouse across, 2 up and down, the buttons their triggers, and the keys Paddle1Left, Paddle1Right, Paddle1Fire to Paddle4Fire",
            ),
            choice(
                "artifacts",
                &["off", "gtia", "ctia"],
                "Colours a composite television makes of hires patterns, NTSC only: gtia (even pixels green, odd ones purple) or ctia (the other way round)",
            ),
        ],
        key_names: key_names(model),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "MOS 6502".to_string(),
            family: CpuFamily::Mos6502,
            address_space: "cpu".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    };
    if model == Profile::Atari5200 {
        // a console: a cartridge is all it takes
        profile.default_region = Some("ntsc".to_string());
        profile
            .capabilities
            .retain(|c| !matches!(c, MachineCapability::Disk | MachineCapability::Tape));
        profile.media_kinds = vec![MediaKind::Cartridge];
        profile.options = vec![
            file("rom", false, "ROM image (.a52, .bin or .car cartridge)"),
            file("rom_os", true, "5200 BIOS ROM, 2048 bytes"),
            profile.options.swap_remove(2),
        ];
    }
    profile
}
struct Instance {
    machine: Atari800,
    held: BTreeSet<String>,
    breakpoints: BTreeSet<u64>,
    paused: bool,
    border: bool,
    /// The knobs as POKEY reads them (228 left, 1 right) and the triggers the mouse holds, when there are paddles.
    paddles: Option<Paddles>,
}
struct Paddles {
    knobs: [u8; PADDLES],
    mouse_fire: [bool; 2],
    cycles: u32,
}
impl Default for Paddles {
    fn default() -> Self {
        Self {
            knobs: [114; PADDLES],
            mouse_fire: [false; 2],
            cycles: 0,
        }
    }
}
#[derive(Serialize, Deserialize)]
struct InputState {
    magic: [u8; 4],
    machine: Vec<u8>,
    held: BTreeSet<String>,
}
impl Instance {
    fn create(request: MachineCreateRequest) -> Result<Self, String> {
        let model = PROFILES
            .into_iter()
            .find(|model| model.id() == request.machine_id)
            .ok_or_else(|| format!("unknown Machine {:?}", request.machine_id))?;
        let console = model == Profile::Atari5200;
        let pal = match request.region.as_deref() {
            // The 5200 is an NTSC console: the player's global default (pal) changes nothing.
            Some("pal") | None if console => false,
            None | Some("pal") => true,
            Some("ntsc") => false,
            Some(region) => {
                return Err(format!(
                    "unsupported Atari 800 Region {region:?}; expected pal or ntsc"
                ));
            }
        };
        let execution = ExecutionMode::from_options(&request.options)?.unwrap_or_default();
        let mut seen = BTreeSet::new();
        let (mut paddles, mut artifacts) = (None, None);
        for option in &request.options {
            match (option.key.as_str(), &option.value) {
                ("execution_mode", _) => {}
                ("mouse", DebugValue::Text(value)) if !console => {
                    paddles = match value.as_str() {
                        "off" => None,
                        "paddles" => Some(Paddles::default()),
                        other => {
                            return Err(format!("unknown mouse {other:?}: off or paddles"));
                        }
                    }
                }
                ("artifacts", DebugValue::Text(value)) if !console => {
                    artifacts = match value.as_str() {
                        "off" => None,
                        "gtia" => Some(Artifacts::Gtia),
                        "ctia" => Some(Artifacts::Ctia),
                        other => {
                            return Err(format!("unknown artifacts {other:?}: off, gtia or ctia"));
                        }
                    }
                }
                _ => {
                    return Err(format!(
                        "unknown or invalid Atari 800 Option {:?}",
                        option.key
                    ));
                }
            }
            if !seen.insert(&option.key) {
                return Err(format!(
                    "unknown or duplicate Atari 800 Option {:?}",
                    option.key
                ));
            }
        }
        let mut roms = BTreeMap::new();
        for blob in request.roms {
            if !["rom_os", "rom_basic", "rom"].contains(&blob.key.as_str())
                || (!console && blob.key == "rom")
                || (console && blob.key == "rom_basic")
                || roms.insert(blob.key.clone(), blob.bytes).is_some()
            {
                return Err(format!("unknown or duplicate ROM {:?}", blob.key));
            }
        }
        let cartridge = roms.remove("rom");
        let mut instance = Self {
            machine: Atari800::with_profile(
                model,
                Roms {
                    os: roms.remove("rom_os").ok_or("missing rom_os")?,
                    basic: roms.remove("rom_basic"),
                },
                pal,
                match execution {
                    ExecutionMode::Fast => Timing::Fast,
                    ExecutionMode::Accurate => Timing::Accurate,
                },
            )?,
            held: BTreeSet::new(),
            breakpoints: BTreeSet::new(),
            paused: false,
            border: true,
            paddles,
        };
        instance.machine.set_artifacts(artifacts)?;
        instance.apply_keys()?;
        if let Some(bytes) = cartridge {
            let extension = if bytes.starts_with(b"CART") {
                "car"
            } else {
                "a52"
            };
            instance.machine.attach_cartridge(extension, &bytes)?;
        }
        Ok(instance)
    }
    fn step(&mut self) -> u32 {
        if self.paused || self.breakpoints.contains(&self.machine.pc()) {
            self.paused = true;
            4
        } else {
            let cycles = self.machine.step();
            self.turn_paddles(cycles);
            cycles
        }
    }
    /// Turns the knobs whose keys are held.
    fn turn_paddles(&mut self, cycles: u32) {
        let Some(paddles) = &mut self.paddles else {
            return;
        };
        paddles.cycles += cycles;
        if paddles.cycles < PADDLE_STEP {
            return;
        }
        paddles.cycles -= PADDLE_STEP;
        for (n, knob) in paddles.knobs.iter_mut().enumerate() {
            let held = |key: &str| i32::from(self.held.contains(&format!("Paddle{}{key}", n + 1)));
            *knob = (i32::from(*knob) + held("Left") - held("Right")).clamp(1, 228) as u8;
        }
        self.apply_paddles();
    }
    fn apply_paddles(&mut self) {
        let mut pots = [228; 8];
        if let Some(paddles) = &self.paddles {
            pots[..PADDLES].copy_from_slice(&paddles.knobs);
        }
        self.machine.set_paddles(pots);
    }
    fn mouse(&mut self, dx: i32, dy: i32) {
        if let Some(paddles) = &mut self.paddles {
            for (knob, by) in paddles.knobs.iter_mut().zip([dx, dy]) {
                *knob = i32::from(*knob).saturating_sub(by).clamp(1, 228) as u8;
            }
            self.apply_paddles();
        }
    }
    fn key(&mut self, name: &str, pressed: bool) -> Result<(), String> {
        let name = key_names(self.machine.profile())
            .into_iter()
            .find(|key| key.matches(name))
            .ok_or_else(|| format!("unknown Atari 800 Machine key {name:?}"))?
            .name;
        if pressed {
            self.held.insert(name);
        } else {
            self.held.remove(&name);
        }
        self.apply_keys()
    }
    fn apply_console_keys(&mut self) -> Result<(), String> {
        let mut ports = ConsolePorts::default();
        let mut fire = [false; 4];
        for port in 0..4 {
            let held = |key: &str| self.held.contains(&format!("Joy{}{key}", port + 1));
            for &(name, code) in console::KEYPAD {
                ports.keypad[port] |= u16::from(held(&pad_name(name))) << code;
            }
            fire[port] = held("Fire1");
            ports.top[port] = held("Fire2");
            for (axis, (low, high)) in [("Left", "Right"), ("Up", "Down")].iter().enumerate() {
                ports.stick[port][axis] = match (held(low), held(high)) {
                    (true, false) => console::STICK_LOW,
                    (false, true) => console::STICK_HIGH,
                    _ => console::STICK_CENTRE,
                };
            }
        }
        self.machine.set_console_ports(ports, fire)
    }
    fn apply_keys(&mut self) -> Result<(), String> {
        if self.machine.profile() == Profile::Atari5200 {
            return self.apply_console_keys();
        }
        let mut keys = 0u64;
        let mut shift = self.held.contains("ShiftLeft") || self.held.contains("ShiftRight");
        for name in &self.held {
            if name == "Help" {
                keys |= 1u64 << 0x11;
            }
            let physical = if let Some(&(_, base)) = COMBOS.iter().find(|&&(key, _)| key == name) {
                shift = true;
                base
            } else {
                name
            };
            if let Some(&(_, code)) = atari_8bit::KEYS.iter().find(|&&(key, _)| key == physical) {
                keys |= 1u64 << code;
            }
        }
        self.machine.set_keyboard(
            keys,
            shift,
            self.held.contains("Control"),
            self.held.contains("Break"),
        );
        for (bit, name) in ["Start", "Select", "Option"].iter().enumerate() {
            self.machine
                .set_console(bit as u8, self.held.contains(*name))?;
        }
        // paddles are plugged in where the joysticks were
        let joysticks = self.paddles.is_none();
        for port in 1..=self.machine.joystick_count() {
            let mut directions =
                ["Up", "Down", "Left", "Right"]
                    .iter()
                    .enumerate()
                    .fold(0, |bits, (bit, name)| {
                        let held = joysticks && self.held.contains(&format!("Joy{port}{name}"));
                        bits | (u8::from(held) << bit)
                    });
            // a paddle's trigger is on the port's left line, the second one's on the right
            if let Some(paddles) = &self.paddles {
                for second in 0..2 {
                    let paddle = (port - 1) * 2 + second;
                    let mouse = paddles.mouse_fire.get(paddle).copied().unwrap_or(false);
                    if mouse || self.held.contains(&format!("Paddle{}Fire", paddle + 1)) {
                        directions |= 4 << second;
                    }
                }
            }
            self.machine.set_joystick(
                port - 1,
                directions,
                joysticks && self.held.contains(&format!("Joy{port}Fire1")),
            )?;
        }
        self.apply_paddles();
        Ok(())
    }
    fn metadata(&self) -> MachineMetadata {
        let rate = self.machine.frame_rate();
        let mut metadata = MachineMetadata {
            machine_id:self.machine.profile().id().to_string(),model:Some(self.machine.profile().id().to_string()),region:Some(if self.machine.pal() {"pal"} else {"ntsc"}.to_string()),
            frame_rate:(rate.num,rate.den),audio_channels:1,audio_sample_rate:machine::AUDIO_SAMPLE_RATE,
            bitmap_palette:gtia::Gtia::palette().into_iter().enumerate().map(|(i,rgb)| BitmapPaletteColor {name:format!("GTIA {i:02x}"),rgb}).collect(),
            bitmap_defaults:Some(BitmapExplorerDefaults {address:0x3000,bytes_width:40,bitplanes:1,zoom:2}),
            notes:vec![
                format!("{} KiB RAM; explicit OS and optional BASIC ROMs", self.machine.profile().ram_size()/1024),
                "ANTIC scrolling/DMA, GTIA P/M and modes 9/10/11; no overlapping abnormal character-DMA model".to_string(),
                "Read/write ATR/XFD on D1:/D2: via PIA/POKEY serial pins; sector peripherals, not emulated 810 CPUs/FDCs or protected disks".to_string(),
                "Standard CAS playback and standard/XEGS CAR cartridges; no turbo cassette, recording or advanced mappers".to_string(),
                "POKEY digital timers/noise and a saturating mixer. CPU clock rounded down by 0.5 Hz".to_string(),
            ],
            ..MachineMetadata::default()
        };
        if self.machine.profile() == Profile::Atari5200 {
            metadata.notes = vec![
                "16 KiB RAM; 2 KiB BIOS; 4, 8, 16 and 32 KiB cartridges, no bank-switched ones"
                    .to_string(),
                "Digital inputs move the analog sticks to their ends; no trackball".to_string(),
            ];
        }
        metadata
    }
    fn memory(&self, address: u64, len: u32, space: Option<&str>) -> Result<Vec<u8>, String> {
        check_memory(address, len as usize, space)?;
        Ok((0..len)
            .map(|i| self.machine.read_memory((address + u64::from(i)) & 0xffff))
            .collect())
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let mut chips: Vec<_> = ["antic", "gtia", "pokey", "pia"]
            .into_iter()
            .map(|name| ChipSnapshot {
                chip_id: name.to_string(),
                fields: self
                    .machine
                    .chip_registers(name)
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| NamedValue {
                        key: format!("r{i:02x}"),
                        value: DebugValue::U64(u64::from(value)),
                    })
                    .collect(),
                blobs: Vec::new(),
            })
            .collect();
        chips.push(ChipSnapshot {
            chip_id: "overlay".to_string(),
            fields: vec![
                NamedValue {
                    key: "memory_summary".to_string(),
                    value: DebugValue::Text(format!(
                        "{} KiB; {:?}; raster {:?}",
                        self.machine.profile().ram_size() / 1024,
                        self.machine.timing(),
                        self.machine.position()
                    )),
                },
                NamedValue {
                    key: "cycles".to_string(),
                    value: DebugValue::U64(self.machine.cycles()),
                },
            ],
            blobs: Vec::new(),
        });
        chips
    }
    fn media(&self) -> MediaSnapshot {
        MediaSnapshot {
            tape: self.machine.tape().map(|tape| TapeStatus {
                attached: true,
                playing: self.machine.tape_motor() && !tape.finished(),
                finished: tape.finished(),
                speed_multiplier: 1,
                position: Some(u64::from(tape.position().record)),
                total: None,
                motor_on: Some(self.machine.tape_motor()),
                ear_bit: Some(tape.input()),
                cycles_until_next_edge: None,
                spin_down_cycles: None,
            }),
            disks: (0..if self.machine.profile() == Profile::Atari5200 {
                0
            } else {
                2
            })
                .map(|drive| DiskStatus {
                    attached: self.machine.disk_attached_in(drive),
                    image_id: None,
                    drive: Some(drive),
                    head: None,
                    track: None,
                    sector: Some(self.machine.disk_sector()),
                    controller_phase: Some(format!(
                        "SIO {}; {} reads; {}",
                        if self.machine.disk_dirty_in(drive) {
                            "modified"
                        } else {
                            "saved"
                        },
                        self.machine.disk_reads(),
                        if self.machine.disk_busy() {
                            "busy"
                        } else {
                            "idle"
                        }
                    )),
                })
                .collect(),
            cartridge: self.machine.cartridge().map(|cart| CartridgeStatus {
                attached: true,
                mapper: Some(format!("CAR type {}", cart.car_type())),
                active_banks: vec![NamedValue {
                    key: "bank".to_string(),
                    value: DebugValue::U64(u64::from(cart.bank())),
                }],
            }),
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
                return Err(format!("unknown Atari 800 CPU {cpu:?}"));
            }
            command = *nested;
        }
        match command {
            #[cfg(feature = "debug")]
            DebugCommand::Layers => Ok(DebugResponse::Names(
                atari_8bit::LAYERS.iter().map(ToString::to_string).collect(),
            )),
            #[cfg(feature = "debug")]
            DebugCommand::HideLayers { hidden } => {
                self.machine
                    .hide_layers(adapter_api::layer_bits(&atari_8bit::LAYERS, &hidden)?);
                Ok(DebugResponse::Ack)
            }
            #[cfg(feature = "debug")]
            DebugCommand::SetWriteLog { chips } => {
                self.machine
                    .write_log_mut()
                    .enable(&atari_8bit::LOG_CHIPS, &chips)?;
                Ok(DebugResponse::Ack)
            }
            #[cfg(feature = "debug")]
            DebugCommand::TakeWriteLog => {
                Ok(DebugResponse::WriteLog(self.machine.write_log_mut().take()))
            }
            #[cfg(feature = "debug")]
            DebugCommand::WriteLogChips => Ok(DebugResponse::Names(
                atari_8bit::LOG_CHIPS.map(str::to_string).to_vec(),
            )),
            #[cfg(not(feature = "debug"))]
            DebugCommand::SetWriteLog { .. }
            | DebugCommand::TakeWriteLog
            | DebugCommand::Layers
            | DebugCommand::HideLayers { .. }
            | DebugCommand::WriteLogChips => {
                Err("no write log or layers in this build".to_string())
            }
            DebugCommand::Pause => {
                self.paused = true;
                Ok(DebugResponse::Ack)
            }
            DebugCommand::Resume => {
                self.paused = false;
                Ok(DebugResponse::Ack)
            }
            DebugCommand::StepInstruction => {
                self.machine.step();
                Ok(DebugResponse::Ack)
            }
            DebugCommand::StepOver => {
                let pc = self.machine.pc();
                let stack = self.machine.cpu.sp;
                let call = self.machine.read_memory(pc) == 0x20;
                self.machine.step();
                if call {
                    for _ in 0..100_000 {
                        if self.machine.pc() == (pc + 3) & 0xffff && self.machine.cpu.sp == stack {
                            return Ok(DebugResponse::Ack);
                        }
                        if self.machine.halted() {
                            return Err("Atari 800 jammed during step-over".to_string());
                        }
                        if self.breakpoints.contains(&self.machine.pc()) {
                            self.paused = true;
                            return Ok(DebugResponse::Ack);
                        }
                        self.machine.step();
                    }
                    return Err("Atari 800 step-over exceeded 100000 instructions".to_string());
                }
                Ok(DebugResponse::Ack)
            }
            DebugCommand::SetBreakpoint { address } => {
                check_memory(address, 0, None)?;
                self.breakpoints.insert(address);
                Ok(DebugResponse::Ack)
            }
            DebugCommand::ClearBreakpoint { address } => {
                check_memory(address, 0, None)?;
                self.breakpoints.remove(&address);
                Ok(DebugResponse::Ack)
            }
            DebugCommand::ClearAllBreakpoints => {
                self.breakpoints.clear();
                Ok(DebugResponse::Ack)
            }
            DebugCommand::ListBreakpoints => Ok(DebugResponse::Breakpoints(
                self.breakpoints.iter().copied().collect(),
            )),
            DebugCommand::GetRegisters => Ok(DebugResponse::Registers(RegisterSnapshot {
                cpu_family: CpuFamily::Mos6502,
                registers: self
                    .machine
                    .registers()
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
                    value: DebugValue::Bool(self.machine.cpu.p & (1 << bit) != 0),
                })
                .collect(),
            })),
            DebugCommand::SetRegister { name, value } => {
                self.machine.cpu.set_register(&name, value)?;
                Ok(DebugResponse::Ack)
            }
            DebugCommand::GetAddressSpaces => {
                Ok(DebugResponse::AddressSpaces(vec![AddressSpaceInfo {
                    name: "cpu".to_string(),
                    addr_width_bits: 16,
                    bank_context: Vec::new(),
                }]))
            }
            DebugCommand::ReadMemory {
                address,
                len,
                space,
            } => Ok(DebugResponse::Memory(self.memory(
                address,
                len,
                space.as_deref(),
            )?)),
            DebugCommand::WriteMemory {
                address,
                bytes,
                space,
            } => {
                check_memory(address, bytes.len(), space.as_deref())?;
                self.machine.load_program(address as u16, &bytes)?;
                Ok(DebugResponse::Ack)
            }
            DebugCommand::GetDisassembly { start, lines } => {
                let mut address = start.unwrap_or(self.machine.pc());
                check_memory(address, lines as usize, None)?;
                let mut output = Vec::new();
                for _ in 0..lines {
                    let raw = self.memory(address, 3, None)?;
                    let (text, len) = mos6502::disassemble::disassemble(&raw, address as u16);
                    output.push(DisassemblyLine {
                        address,
                        bytes: raw[..len].to_vec(),
                        text,
                    });
                    address = (address + len as u64) & 0xffff;
                }
                Ok(DebugResponse::Disassembly(output))
            }
            DebugCommand::GetMachineMetadata => Ok(DebugResponse::MachineMetadata(self.metadata())),
            DebugCommand::GetChipSnapshots => Ok(DebugResponse::ChipSnapshots(self.chips())),
            DebugCommand::GetMediaSnapshot => Ok(DebugResponse::MediaSnapshot(self.media())),
            DebugCommand::OnCpu { .. } => unreachable!("CPU selector removed"),
        }
    }
    fn command(&mut self, command: MachineCommand) -> Result<MachineResponse, String> {
        if self.machine.profile() == Profile::Atari5200
            && let MachineCommand::AttachMedia { kind, .. } = &command
            && *kind != MediaKind::Cartridge
        {
            return Err("the Atari 5200 takes cartridges only".to_string());
        }
        match command {
            MachineCommand::GetClockHz=>Ok(MachineResponse::ClockHz(self.machine.clock_hz())),
            MachineCommand::GetFrameHz=>Ok(MachineResponse::FrameHz(self.machine.frame_hz())),
            MachineCommand::RequestInterrupt=>Ok(MachineResponse::Ack),
            MachineCommand::Step=>{let cycles=self.step();Ok(MachineResponse::Step(StepResult{cycles,pc:self.machine.pc(),halted:self.machine.halted()}))}
            MachineCommand::GetPc=>Ok(MachineResponse::Pc(self.machine.pc())),
            MachineCommand::IsHalted=>Ok(MachineResponse::Halted(self.machine.halted())),
            MachineCommand::Reset=>{self.machine.reset();Ok(MachineResponse::Ack)}
            MachineCommand::ReadMemory{address,len,space}=>Ok(MachineResponse::Memory(self.memory(address,len,space.as_deref())?)),
            MachineCommand::WriteMemory{address,bytes,space}=>{
                check_memory(address,bytes.len(),space.as_deref())?;
                Ok(MachineResponse::BytesWritten(self.machine.load(address,&bytes) as u32))
            }
            MachineCommand::LoadBytes{address,bytes}=>{
                check_memory(address,bytes.len(),None)?;
                Ok(MachineResponse::BytesWritten(self.machine.load(address,&bytes) as u32))
            }
            MachineCommand::SetPc{address}=>{check_memory(address,0,None)?;self.machine.set_pc(address);Ok(MachineResponse::Ack)}
            MachineCommand::AttachMedia{slot:MediaSlot::Other(slot),kind:MediaKind::Program,name,bytes,options} if slot=="program" && name.as_deref().is_some_and(|name|name.to_ascii_lowercase().ends_with(".xex"))=>{
                if !options.is_empty() {return Err("Atari XEX uses its own segment addresses and accepts no org Option".to_string());}
                self.machine.load_xex(&bytes)?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::AttachMedia{slot:MediaSlot::Other(slot),kind:MediaKind::Program,bytes,options,..} if slot=="program"=>{
                let address=match options.as_slice(){
                    [NamedValue{key,value:DebugValue::U64(address)}] if key=="org"=>*address,
                    _=>return Err("Atari 800 Program requires exactly one unsigned org Option".to_string()),
                };
                check_memory(address,bytes.len(),None)?;
                self.machine.load_program(address as u16,&bytes)?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::AttachMedia{slot:MediaSlot::Disk{drive},kind:MediaKind::Disk,name,bytes,options}=>{
                if !options.is_empty() {
                    return Err("Atari disks accept no Options".to_string());
                }
                self.machine.attach_disk_in(drive, media_extension(name.as_deref())?, &bytes)?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::DetachMedia{slot:MediaSlot::Disk{drive}}=>{self.machine.eject_disk_in(drive)?;Ok(MachineResponse::Ack)}
            MachineCommand::ExportDisk{drive,only_if_modified}=>{
                if drive>1 {return Err("Atari SIO supports only D1:/D2:".to_string());}
                Ok(MachineResponse::DiskImage(if only_if_modified && !self.machine.disk_dirty_in(drive) {None} else {self.machine.export_disk_in(drive)}))
            }
            MachineCommand::MarkDiskSaved{drive}=>{self.machine.mark_disk_saved_in(drive)?;Ok(MachineResponse::Ack)}
            MachineCommand::AttachMedia{slot:MediaSlot::Cartridge{slot:0},kind:MediaKind::Cartridge,name,bytes,options}=>{
                if !options.is_empty() {return Err("Atari cartridges accept no Options; banked dumps require CAR headers".to_string());}
                self.machine.attach_cartridge(media_extension(name.as_deref())?,&bytes)?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::DetachMedia{slot:MediaSlot::Cartridge{slot:0}}=>{self.machine.eject_cartridge();Ok(MachineResponse::Ack)}
            MachineCommand::AttachMedia{slot:MediaSlot::Tape,kind:MediaKind::Tape,name,bytes,options}=>{
                if !media_extension(name.as_deref())?.eq_ignore_ascii_case("cas") ||
                    (!options.is_empty() && !matches!(options.as_slice(), [NamedValue {key, value:DebugValue::U64(1)}] if key=="tape_speed")) {
                    return Err("Atari cassette accepts standard CAS at tape_speed=1 only".to_string());
                }
                self.machine.attach_tape(&bytes)?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::DetachMedia{slot:MediaSlot::Tape}=>{self.machine.eject_tape();Ok(MachineResponse::Ack)}
            MachineCommand::KeyEvent{key,pressed}=>{self.key(&key,pressed)?;Ok(MachineResponse::Ack)}
            MachineCommand::MouseMotion{dx,dy} if self.paddles.is_some()=>{self.mouse(dx.into(),dy.into());Ok(MachineResponse::Ack)}
            MachineCommand::MouseButton{button,pressed} if self.paddles.is_some()=>{
                let index=match button {HostMouseButton::Left=>0,HostMouseButton::Right=>1,_=>return Ok(MachineResponse::Ack)};
                if let Some(paddles)=&mut self.paddles {paddles.mouse_fire[index]=pressed;}
                self.apply_keys()?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::SetBorder{enabled}=>{self.border=enabled;Ok(MachineResponse::Ack)}
            MachineCommand::RenderFrame=>{
                let (mut width,mut height,mut rgb)=self.machine.render_frame().expect("ANTIC frame");
                if !self.border {
                    let mut cropped=Vec::with_capacity(320*192*3);
                    for row in 24..216 {let start=(row*384+32)*3;cropped.extend_from_slice(&rgb[start..start+320*3]);}
                    width=320;height=192;rgb=cropped;
                }
                Ok(MachineResponse::Frame{width,height,rgb})
            }
            MachineCommand::DrainAudio=>Ok(MachineResponse::AudioPcm{channels:1,sample_rate:machine::AUDIO_SAMPLE_RATE,samples:self.machine.drain_audio()}),
            MachineCommand::SaveState=>{
                let bytes=bincode::serde::encode_to_vec(InputState{magic:*b"A8IN",machine:self.machine.save_state(),held:self.held.clone()},bincode::config::standard())
                    .map_err(|e|format!("cannot encode Atari 800 input state: {e}"))?;
                Ok(MachineResponse::StateBlob(bytes))
            }
            MachineCommand::LoadState{bytes}=>{
                if bytes.len()>67_108_864{return Err("Atari 800 state exceeds 64 MiB".to_string());}
                let (state,used):(InputState,usize)=bincode::serde::decode_from_slice(&bytes,bincode::config::standard().with_limit::<67_108_864>())
                    .map_err(|e|format!("invalid Atari 800 input state: {e}"))?;
                let names=key_names(self.machine.profile());
                if used!=bytes.len() || state.magic!=*b"A8IN" || state.held.iter().any(|name|!names.iter().any(|key|key.name==*name)){
                    return Err("invalid Atari 800 input state header, keys or trailing bytes".to_string());
                }
                self.machine.load_state(&state.machine)?;
                self.held=state.held;
                // controllers are inputs that the machine does not save
                self.apply_keys()?;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::GetMediaSnapshot=>Ok(MachineResponse::MediaSnapshot(self.media())),
            #[cfg(feature = "debug")]
            MachineCommand::Debug(command)=>Ok(MachineResponse::Debug(self.debug(command)?)),
            // the frame length is the metadata's, fixed
            MachineCommand::GetKeyNames => Err("unsupported: GetKeyNames".to_string()),
            MachineCommand::StepDisc { .. } => Err("this machine has no list of discs to change".to_string()),
            MachineCommand::GetFrameRate => Err("unsupported: GetFrameRate".to_string()),
            MachineCommand::TakePortHit=>Ok(MachineResponse::PortHit(None)),
            _=>Err("unsupported Atari operation: raw/XEX Program, ATR/XFD on D1:/D2:, CAS playback, standard/XEGS cartridges, keyboard, digital joysticks, State and the debug contract are implemented".to_string()),
        }
    }
}
fn media_extension(name: Option<&str>) -> Result<&str, String> {
    name.and_then(|name| name.rsplit_once('.').map(|(_, extension)| extension))
        .filter(|extension| !extension.is_empty())
        .ok_or_else(|| "Atari Media requires a filename extension".to_string())
}
fn check_memory(address: u64, len: usize, space: Option<&str>) -> Result<(), String> {
    if address > 0xffff || len > 65536 || space.is_some_and(|s| s != "cpu") {
        return Err(
            "Atari 800 memory request requires 16-bit address, at most 65536 bytes and cpu space"
                .to_string(),
        );
    }
    Ok(())
}
struct Registry {
    next: u64,
    instances: BTreeMap<u64, Instance>,
}
static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
fn registry() -> &'static Mutex<Registry> {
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
    let mut registry = registry()
        .lock()
        .map_err(|_| "Atari 800 registry poisoned")?;
    f(registry
        .instances
        .get_mut(&id)
        .ok_or_else(|| format!("unknown Machine instance {id}"))?)
}
fn profiles(console: bool) -> Result<ListProfilesResponse, String> {
    adapter_api::guard::guarded_call("list_profiles", || {
        Ok(ListProfilesResponse {
            profiles: PROFILES
                .into_iter()
                .filter(|&model| (model == Profile::Atari5200) == console)
                .map(profile)
                .collect(),
        })
    })
}
fn list_profiles(_request: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    profiles(false)
}
fn list_console_profiles(_request: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    profiles(true)
}
fn create_instance(request: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    adapter_api::guard::guarded_call("create_instance", || {
        let instance = Instance::create(request)?;
        let metadata = instance.metadata();
        let mut registry = registry()
            .lock()
            .map_err(|_| "Atari 800 registry poisoned")?;
        let id = registry.next;
        registry.next = id
            .checked_add(1)
            .ok_or("Atari 800 instance handles exhausted")?;
        registry.instances.insert(id, instance);
        Ok(MachineCreateResponse {
            instance: id,
            metadata,
        })
    })
}
fn destroy_instance(id: u64) -> Result<(), String> {
    adapter_api::guard::guarded_call("destroy_instance", || {
        let mut registry = registry()
            .lock()
            .map_err(|_| "registry poisoned".to_string())?;
        if registry.instances.remove(&id).is_some() {
            Ok(())
        } else {
            Err(format!("unknown Machine instance {id}"))
        }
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
fn step(id: u64) -> u32 {
    if adapter_api::guard::has_crashed() {
        return 4;
    }
    adapter_api::guard::guarded("step", 4, || {
        with_instance(id, |instance| Ok(instance.step())).expect("Atari 800 fast step failed")
    })
}
fn halted_raw(id: u64) -> u8 {
    if adapter_api::guard::has_crashed() {
        return 1;
    }
    adapter_api::guard::guarded("halted", 1, || {
        with_instance(id, |instance| Ok(u8::from(instance.machine.halted())))
            .expect("Atari 800 halted query failed")
    })
}
fn halted(id: u64) -> bool {
    halted_raw(id) != 0
}
fn pc_wide(id: u64) -> u64 {
    adapter_api::guard::guarded("pc_wide", 0, || {
        with_instance(id, |instance| Ok(instance.machine.pc())).expect("Atari 800 PC query failed")
    })
}

static ADAPTER: FnAdapter = FnAdapter {
    id: "retroclawd.atari8.machine",
    version: build_info::version_tag!(),
    list_profiles,
    create_instance,
    destroy_instance,
    instance_call,
    step,
    halted,
    pc: pc_wide,
    step_frame: None,
    clone_instance: None,
};

static CONSOLE_ADAPTER: FnAdapter = FnAdapter {
    id: "retroclawd.atari5200.machine",
    version: build_info::version_tag!(),
    list_profiles: list_console_profiles,
    create_instance,
    destroy_instance,
    instance_call,
    step,
    halted,
    pc: pc_wide,
    step_frame: None,
    clone_instance: None,
};

/// The 5200, for a program that links consoles.
#[must_use]
pub fn console_adapter() -> &'static dyn MachineAdapter {
    &CONSOLE_ADAPTER
}

/// The 8-bit computers, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> MachineCreateRequest {
        let mut os = vec![0xea; 10240];
        os[10236..10238].copy_from_slice(&[0, 0xe0]);
        MachineCreateRequest {
            machine_id: Profile::Atari800.id().to_string(),
            region: None,
            options: Vec::new(),
            roms: vec![adapter_api::BinaryBlob {
                key: "rom_os".to_string(),
                bytes: os,
            }],
        }
    }
    #[test]
    fn names_are_canonical_unique_and_all_accepted() {
        let mut instance = Instance::create(request()).unwrap();
        let mut names = BTreeSet::new();
        for key in key_names(Profile::Atari800) {
            assert!(names.insert(adapter_api::normalize_key_name(&key.name)));
            instance.key(&key.name, true).unwrap();
            instance.key(&key.name, false).unwrap();
        }
        assert!(instance.key("Help", true).is_err(), "800 has no Help key");
    }
    #[test]
    fn each_profile_creates_with_its_own_rom_and_input_contract() {
        for model in PROFILES {
            let mut args = request();
            args.machine_id = model.id().to_string();
            args.roms[0].bytes = vec![0xea; model.os_size()];
            let mut instance = Instance::create(args).unwrap();
            assert_eq!(instance.machine.profile(), model);
            for key in key_names(model) {
                instance.key(&key.name, true).unwrap();
                instance.key(&key.name, false).unwrap();
            }
            assert_eq!(instance.key("Help", true).is_ok(), model.is_xl_xe());
            assert_eq!(instance.key("Joy3Fire1", true).is_ok(), !model.is_xl_xe());
            let mut wrong = request();
            wrong.machine_id = model.id().to_string();
            wrong.roms[0].bytes = vec![0; if model.is_xl_xe() { 10240 } else { 16384 }];
            assert!(Instance::create(wrong).is_err());
        }
    }

    #[test]
    fn the_mouse_and_the_keys_turn_the_paddles() {
        let option = |key: &str, value: &str| NamedValue {
            key: key.to_string(),
            value: DebugValue::Text(value.to_string()),
        };
        let mut args = request();
        args.options = vec![option("mouse", "paddles")];
        let mut instance = Instance::create(args).unwrap();
        let pots = |instance: &mut Instance| {
            // PACTL: the port; SKCTL, POTGO, then a scan of 228 lines
            let program = [
                0xa9, 4, 0x8d, 2, 0xd3, 0xa9, 3, 0x8d, 0x0f, 0xd2, 0x8d, 0x0b, 0xd2, 0x4c, 0x0d, 6,
            ];
            instance.machine.load(0x600, &program);
            instance.machine.set_pc(0x600);
            let end = instance.machine.cycles() + 114 * 230;
            while instance.machine.cycles() < end {
                instance.step();
            }
            [0, 1, 2].map(|n| instance.machine.read_memory(0xd200 + n))
        };
        assert_eq!(pots(&mut instance), [114, 114, 114]);
        for command in [
            MachineCommand::MouseMotion { dx: 14, dy: -20 },
            MachineCommand::MouseButton {
                button: HostMouseButton::Right,
                pressed: true,
            },
        ] {
            instance.command(command).unwrap();
        }
        assert_eq!(pots(&mut instance), [100, 134, 114]);
        // the second paddle's trigger is the joystick's right line
        assert_eq!(instance.machine.read_memory(0xd300), 0xf7);
        // the pad presses the joystick's key too, which is not plugged in
        instance.key("Joy1Left", true).unwrap();
        assert_eq!(instance.machine.read_memory(0xd300), 0xf7);
        instance.key("Paddle1Right", true).unwrap();
        for _ in 0..4 {
            pots(&mut instance);
        }
        instance.key("Paddle1Right", false).unwrap();
        let [turned, ..] = pots(&mut instance);
        assert!((80..100).contains(&turned), "{turned}");

        let mut args = request();
        args.options = vec![option("artifacts", "gtia")];
        assert!(Instance::create(args.clone()).is_err(), "PAL has none");
        args.region = Some("ntsc".to_string());
        assert!(Instance::create(args).is_ok());
    }

    #[test]
    fn tape_cartridge_and_second_disk_dispatch_restore_and_reject_atomically() {
        let mut instance = Instance::create(request()).unwrap();
        let attach = |slot, kind, name: &str, bytes| MachineCommand::AttachMedia {
            slot,
            kind,
            name: Some(name.into()),
            bytes,
            options: Vec::new(),
        };
        let xfd = vec![0xa5; 92160];
        instance
            .command(attach(
                MediaSlot::Disk { drive: 1 },
                MediaKind::Disk,
                "D2.XFD",
                xfd.clone(),
            ))
            .unwrap();
        instance
            .command(attach(
                MediaSlot::Cartridge { slot: 0 },
                MediaKind::Cartridge,
                "game.rom",
                vec![0x42; 8192],
            ))
            .unwrap();
        instance
            .command(attach(
                MediaSlot::Tape,
                MediaKind::Tape,
                "tape.cas",
                b"FUJI\0\0\0\0data\x01\0\0\0\x55".to_vec(),
            ))
            .unwrap();
        assert_eq!(instance.machine.read_memory(0xa000), 0x42);
        let saved = instance.machine.save_state();
        let MachineResponse::StateBlob(envelope) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        for (slot, kind, name) in [
            (MediaSlot::Disk { drive: 1 }, MediaKind::Disk, "bad.xfd"),
            (
                MediaSlot::Cartridge { slot: 0 },
                MediaKind::Cartridge,
                "bad.car",
            ),
            (MediaSlot::Tape, MediaKind::Tape, "bad.cas"),
        ] {
            assert!(instance.command(attach(slot, kind, name, vec![0])).is_err());
            assert_eq!(instance.machine.save_state(), saved);
        }
        for slot in [
            MediaSlot::Disk { drive: 1 },
            MediaSlot::Cartridge { slot: 0 },
            MediaSlot::Tape,
        ] {
            instance
                .command(MachineCommand::DetachMedia { slot })
                .unwrap();
        }
        instance
            .command(MachineCommand::LoadState { bytes: envelope })
            .unwrap();
        assert_eq!(instance.machine.read_memory(0xa000), 0x42);
        assert!(instance.machine.tape().is_some());
        assert!(matches!(
            instance.command(MachineCommand::ExportDisk { drive: 1, only_if_modified: false }).unwrap(),
            MachineResponse::DiskImage(Some(bytes)) if bytes == xfd
        ));
    }
    #[cfg(feature = "debug")]
    #[test]
    fn state_and_memory_failures_are_atomic_and_no_unimplemented_media_claimed() {
        let mut instance = Instance::create(request()).unwrap();
        instance.key("KeyA", true).unwrap();
        let MachineResponse::StateBlob(saved) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        instance.key("KeyA", false).unwrap();
        instance
            .command(MachineCommand::LoadState {
                bytes: saved.clone(),
            })
            .unwrap();
        assert!(instance.held.contains("KeyA"));
        let mut invalid = saved.clone();
        invalid.push(0);
        assert!(
            instance
                .command(MachineCommand::LoadState { bytes: invalid })
                .is_err()
        );
        let MachineResponse::StateBlob(after) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        assert_eq!(after, saved);
        assert!(
            instance
                .debug(DebugCommand::WriteMemory {
                    address: 0xbfff,
                    bytes: vec![1, 2],
                    space: None
                })
                .is_err()
        );
        assert_eq!(instance.machine.read_memory(0xbfff), 0);
        assert_eq!(
            profile(Profile::Atari800).media_kinds,
            vec![
                MediaKind::Program,
                MediaKind::Disk,
                MediaKind::Tape,
                MediaKind::Cartridge
            ]
        );
    }
    #[test]
    fn formatted_media_is_atomic_and_disk_survives_state_restore() {
        let mut instance = Instance::create(request()).unwrap();
        let program = |bytes| MachineCommand::AttachMedia {
            slot: MediaSlot::Other("program".to_string()),
            kind: MediaKind::Program,
            name: Some("fixture.XEX".to_string()),
            bytes,
            options: Vec::new(),
        };
        instance
            .command(program(vec![0xff, 0xff, 0, 0x20, 0, 0x20, 0xea]))
            .unwrap();
        assert_eq!(instance.machine.pc(), 0x2000);
        assert_eq!(instance.machine.read_memory(0x2000), 0xea);
        let before = instance.machine.save_state();
        assert!(
            instance
                .command(program(vec![0xff, 0xff, 0, 0xd8, 0, 0xd8, 0xea]))
                .is_err()
        );
        assert_eq!(instance.machine.save_state(), before);

        let disk = |bytes| MachineCommand::AttachMedia {
            slot: MediaSlot::Disk { drive: 0 },
            kind: MediaKind::Disk,
            name: Some("fixture.ATR".to_string()),
            bytes,
            options: Vec::new(),
        };
        let mut image = vec![0; 144];
        image[..6].copy_from_slice(&[0x96, 0x02, 8, 0, 128, 0]);
        instance.command(disk(image.clone())).unwrap();
        let before = instance.machine.save_state();
        assert!(instance.command(disk(vec![0; 16])).is_err());
        assert_eq!(instance.machine.save_state(), before);
        let MachineResponse::StateBlob(saved) =
            instance.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        instance
            .command(MachineCommand::DetachMedia {
                slot: MediaSlot::Disk { drive: 0 },
            })
            .unwrap();
        assert_eq!(instance.machine.export_disk(), None);
        instance
            .command(MachineCommand::LoadState { bytes: saved })
            .unwrap();
        let MachineResponse::DiskImage(exported) = instance
            .command(MachineCommand::ExportDisk {
                drive: 0,
                only_if_modified: false,
            })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(exported, Some(image));
        assert!(matches!(
            instance
                .command(MachineCommand::ExportDisk {
                    drive: 0,
                    only_if_modified: true,
                })
                .unwrap(),
            MachineResponse::DiskImage(None)
        ));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn rejects_wrong_region_mode_rom_and_cpu_without_mutation() {
        let mut invalid = request();
        invalid.region = Some("japan".to_string());
        assert!(Instance::create(invalid).is_err());
        let mut original = Instance::create(request()).unwrap();
        let MachineResponse::StateBlob(saved) =
            original.command(MachineCommand::SaveState).unwrap()
        else {
            panic!()
        };
        for change in ["region", "mode", "rom"] {
            let mut other = request();
            match change {
                "region" => other.region = Some("ntsc".to_string()),
                "mode" => other.options.push(NamedValue {
                    key: "execution_mode".to_string(),
                    value: DebugValue::Text("accurate".to_string()),
                }),
                "rom" => other.roms[0].bytes[0] ^= 1,
                _ => unreachable!(),
            }
            let mut other = Instance::create(other).unwrap();
            let before = other.machine.save_state();
            assert!(
                other
                    .command(MachineCommand::LoadState {
                        bytes: saved.clone()
                    })
                    .is_err()
            );
            assert_eq!(other.machine.save_state(), before);
        }
        let before = original.machine.save_state();
        assert!(
            original
                .debug(DebugCommand::OnCpu {
                    cpu: "secondary".to_string(),
                    command: Box::new(DebugCommand::GetRegisters)
                })
                .is_err()
        );
        assert_eq!(original.machine.save_state(), before);
    }
}
