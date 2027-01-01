//! The 2600: joysticks or paddles and the console's switches.
use crate::{Console, Input, file, keys};
use adapter_api::{
    CartridgeStatus, CpuFamily, CpuInfo, DebugValue, MACHINE_PROFILE_CONTRACT_VERSION,
    MachineCapability, MachineMetadata, MachineOptionInfo, MachineOptionKind, MachineProfile,
    MediaKind, NamedValue, REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use atari_2600::{Atari2600, Controls, MAPPERS, Mapper, Tv};
use machine::Machine;

pub(crate) const ID: &str = "atari-2600";
/// The switches that stay where a press puts them.
const SWITCHES: [&str; 3] = ["ColorSwitch", "LeftDifficulty", "RightDifficulty"];
/// Paddle positions, 0 (turned right) to `PADDLE_MAX`; one is a scan line of charging time.
const PADDLE_MAX: u16 = 240;
const PADDLE_MIN_LINES: u32 = 8;
const PADDLE_STEP: u16 = 4;

fn key_names() -> Vec<adapter_api::MachineKeyInfo> {
    let mut names = Vec::new();
    for port in 1..=2 {
        for key in ["Up", "Down", "Left", "Right", "Fire1"] {
            names.push(format!("Joy{port}{key}"));
        }
    }
    names.extend(["Reset", "Select"].map(str::to_string));
    names.extend(SWITCHES.map(str::to_string));
    keys(&names)
}

pub(crate) fn text_option(key: &str, choices: &[&str], description: &str) -> MachineOptionInfo {
    MachineOptionInfo {
        key: key.to_string(),
        flag: key.to_string(),
        short: None,
        kind: MachineOptionKind::Enum {
            choices: choices.iter().map(|c| (*c).to_string()).collect(),
        },
        default: Some(DebugValue::Text(choices[0].to_string())),
        required: false,
        description: description.to_string(),
    }
}

pub(crate) fn profile() -> MachineProfile {
    let mappers: Vec<&str> = std::iter::once("auto")
        .chain(MAPPERS.iter().map(|&(name, _)| name))
        .collect();
    MachineProfile {
        machine_id: ID.to_string(),
        display_name: "Atari 2600".to_string(),
        cpu_family: CpuFamily::Mos6502,
        default_region: Some("ntsc".to_string()),
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::SaveState,
            MachineCapability::Debug,
            MachineCapability::Cartridge,
        ],
        media_kinds: vec![MediaKind::Cartridge],
        options: vec![
            file("rom", true, "ROM image (.a26 or .bin cartridge)"),
            text_option(
                "tv",
                &["auto", "ntsc", "pal"],
                "Television; auto counts the lines",
            ),
            text_option("mapper", &mappers, "Cartridge board; auto reads the ROM"),
            text_option(
                "controller",
                &["joystick", "paddles"],
                "Left port; paddles turn with each joystick's left and right",
            ),
        ],
        key_names: key_names(),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "MOS 6507".to_string(),
            family: CpuFamily::Mos6502,
            address_space: "cpu".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

pub(crate) struct Vcs {
    machine: Atari2600,
    mapper: Option<Mapper>,
    tv: Tv,
    paddles: bool,
    position: [u16; 2],
}

impl Vcs {
    pub(crate) fn new(
        rom: Vec<u8>,
        option: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let tv = match option("tv").as_deref() {
            None | Some("auto") => Tv::Auto,
            Some("ntsc") => Tv::Ntsc,
            Some("pal") => Tv::Pal,
            Some(other) => return Err(format!("unknown television {other:?}")),
        };
        let mapper = match option("mapper").as_deref() {
            None | Some("auto") => None,
            Some(name) => Some(
                MAPPERS
                    .iter()
                    .find(|&&(known, _)| known == name)
                    .ok_or_else(|| format!("unknown cartridge board {name:?}"))?
                    .1,
            ),
        };
        let paddles = match option("controller").as_deref() {
            None | Some("joystick") => false,
            Some("paddles") => true,
            Some(other) => return Err(format!("unknown controller {other:?}")),
        };
        let mut vcs = Self {
            machine: Atari2600::new(rom, mapper, tv)?,
            mapper,
            tv,
            paddles,
            position: [PADDLE_MAX / 2; 2],
        };
        vcs.set_paddles();
        Ok(vcs)
    }

    fn set_paddles(&mut self) {
        if self.paddles {
            for (n, &position) in self.position.iter().enumerate() {
                self.machine.core.tia.paddles[n] = (PADDLE_MIN_LINES + u32::from(position)) * 228;
            }
        }
    }
}

impl Console for Vcs {
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &atari_2600::LOG_CHIPS
    }
    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.machine.core.write_log
    }
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        // the order of the bits of `Tia::hidden_layers`
        &[
            "playfield",
            "ball",
            "player0",
            "player1",
            "missile0",
            "missile1",
        ]
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        self.machine.core.tia.hidden_layers = hidden;
    }
    fn machine(&self) -> &dyn Machine {
        &self.machine
    }
    fn machine_mut(&mut self) -> &mut dyn Machine {
        &mut self.machine
    }
    fn frames(&self) -> u64 {
        self.machine.frames()
    }
    fn profile(&self) -> MachineProfile {
        profile()
    }
    fn is_switch(&self, key: &str) -> bool {
        SWITCHES.contains(&key)
    }
    fn apply(&mut self, input: &Input) {
        let held = |name: &str| input.held.contains(name);
        let mut controls = Controls::default();
        for port in 0..2 {
            let n = port + 1;
            for (bit, name) in ["Up", "Down", "Left", "Right"].iter().enumerate() {
                controls.joystick[port][bit] = held(&format!("Joy{n}{name}"));
            }
            controls.fire[port] = held(&format!("Joy{n}Fire1"));
        }
        if self.paddles {
            // a paddle's button is its port's right (first paddle) or left (second) direction line
            controls.joystick = [[false; 4]; 2];
            controls.joystick[0][3] = controls.fire[0];
            controls.joystick[0][2] = controls.fire[1];
            controls.fire = [false; 2];
        }
        controls.reset = held("Reset");
        controls.select = held("Select");
        controls.black_and_white = input.switches.contains("ColorSwitch");
        controls.expert = [
            input.switches.contains("LeftDifficulty"),
            input.switches.contains("RightDifficulty"),
        ];
        self.machine.set_controls(controls);
    }
    fn new_frame(&mut self, input: &Input) {
        if !self.paddles {
            return;
        }
        for (n, position) in self.position.iter_mut().enumerate() {
            let held = |name: &str| input.held.contains(&format!("Joy{}{name}", n + 1));
            // turning left raises the resistance
            if held("Left") {
                *position = (*position + PADDLE_STEP).min(PADDLE_MAX);
            }
            if held("Right") {
                *position = position.saturating_sub(PADDLE_STEP);
            }
        }
        self.set_paddles();
    }
    fn input_state(&self) -> Vec<u16> {
        self.position.to_vec()
    }
    fn restore_input(&mut self, state: &[u16]) -> Result<(), String> {
        match state {
            [a, b] if *a <= PADDLE_MAX && *b <= PADDLE_MAX => {
                self.position = [*a, *b];
                Ok(())
            }
            _ => Err("invalid paddle positions".to_string()),
        }
    }
    fn metadata(&self) -> MachineMetadata {
        let pal = self.machine.core.pal();
        MachineMetadata {
            machine_id: ID.to_string(),
            model: Some(ID.to_string()),
            region: Some(if pal { "pal" } else { "ntsc" }.to_string()),
            // the picture is 320 wide: each colour clock twice
            pixel_aspect: if pal { (1, 1) } else { (6, 7) },
            notes: vec![
                "Boards: plain, F8/F6/F4 (with Superchip), FA, FE, E0, 3F, E7, F0, UA, CV"
                    .to_string(),
                "Joysticks and paddles; no keypads, driving controller or light gun".to_string(),
                "The palette approximates a television's; no composite artifacts".to_string(),
            ],
            ..MachineMetadata::default()
        }
    }
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.machine.cpu.set_register(name, value)
    }
    fn stack(&self) -> u8 {
        self.machine.cpu.sp
    }
    fn chips(&self) -> Vec<(&'static str, Vec<(String, u64)>)> {
        let tia = &self.machine.core.tia;
        let riot = &self.machine.core.riot;
        vec![
            (
                "tia",
                (0u8..0x2d)
                    .map(|i| (format!("r{i:02x}"), u64::from(tia.register(i))))
                    .chain([("clock".to_string(), u64::from(tia.clock))])
                    .collect(),
            ),
            (
                "riot",
                (0x280..0x285)
                    .map(|a| (format!("r{a:03x}"), u64::from(riot.peek(a))))
                    .collect(),
            ),
        ]
    }
    fn cartridge(&self) -> CartridgeStatus {
        let cart = &self.machine.core.cart;
        let name = MAPPERS
            .iter()
            .find(|&&(_, mapper)| mapper == cart.mapper)
            .map_or("?", |&(name, _)| name);
        CartridgeStatus {
            attached: true,
            mapper: Some(name.to_string()),
            active_banks: vec![NamedValue {
                key: "bank".to_string(),
                value: DebugValue::U64(u64::from(cart.bank[0])),
            }],
        }
    }
    fn insert(&mut self, rom: Vec<u8>) -> Result<(), String> {
        self.machine = Atari2600::new(rom, self.mapper, self.tv)?;
        self.set_paddles();
        Ok(())
    }
}
