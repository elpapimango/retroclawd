//! The 7800: ProLine joysticks with two buttons and the console's switches. A 2600 cartridge runs on the 2600 machine,
//! as the console's compatibility mode does.
use crate::vcs::{self, Vcs, text_option};
use crate::{Console, Input, file, keys};
use adapter_api::{
    CartridgeStatus, CpuFamily, CpuInfo, DebugValue, MACHINE_PROFILE_CONTRACT_VERSION,
    MachineCapability, MachineMetadata, MachineProfile, MediaKind, NamedValue,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use atari_7800::{Atari7800, Controls, header, is_7800};
use machine::Machine;

pub(crate) const ID: &str = "atari-7800";
const SWITCHES: [&str; 2] = ["LeftDifficulty", "RightDifficulty"];

fn key_names() -> Vec<adapter_api::MachineKeyInfo> {
    let mut names = Vec::new();
    for port in 1..=2 {
        for key in ["Up", "Down", "Left", "Right", "Fire1", "Fire2"] {
            names.push(format!("Joy{port}{key}"));
        }
    }
    names.extend(["Reset", "Select", "Pause"].map(str::to_string));
    names.extend(SWITCHES.map(str::to_string));
    keys(&names)
}

pub(crate) fn profile() -> MachineProfile {
    MachineProfile {
        machine_id: ID.to_string(),
        display_name: "Atari 7800".to_string(),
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
            file(
                "rom",
                true,
                "ROM image (.a78 or .bin; a 2600 cartridge runs as one)",
            ),
            file(
                "rom_bios",
                false,
                "7800 BIOS ROM, 4 KiB (NTSC) or 16 KiB (PAL)",
            ),
            text_option(
                "bios",
                &["off", "on"],
                "Run the BIOS before the cartridge; unsigned games do not pass it",
            ),
            text_option(
                "tv",
                &["auto", "auto-pal", "ntsc", "pal"],
                "Television; auto reads the .a78 header, else NTSC; auto-pal: else PAL, the default for --region pal and a file named (Europe)",
            ),
            text_option(
                "pokey",
                &["auto", "off", "4000", "450"],
                "Sound chip on the cartridge; auto reads the .a78 header",
            ),
        ],
        key_names: key_names(),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "MOS 6502C (Sally)".to_string(),
            family: CpuFamily::Mos6502,
            address_space: "cpu".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

/// The console with a cartridge: its own, or a 2600's.
pub(crate) fn create(
    rom: Vec<u8>,
    bios: Option<Vec<u8>>,
    option: impl Fn(&str) -> Option<String>,
) -> Result<Box<dyn Console>, String> {
    let bios = match (option("bios").as_deref(), bios) {
        (None | Some("off"), _) => None,
        (Some("on"), Some(bios)) => Some(bios),
        (Some("on"), None) => return Err("bios=on needs the BIOS file (rom_bios)".to_string()),
        (Some(other), _) => return Err(format!("unknown bios setting {other:?}")),
    };
    let pal = match option("tv").as_deref() {
        None | Some("auto") => None,
        Some("auto-pal") if header(&rom) => None,
        Some("auto-pal") => Some(true),
        Some("ntsc") => Some(false),
        Some("pal") => Some(true),
        Some(other) => return Err(format!("unknown television {other:?}")),
    };
    let pokey = match option("pokey").as_deref() {
        None | Some("auto") => None,
        Some("off") => Some(None),
        Some("4000") => Some(Some(0x4000)),
        Some("450") => Some(Some(0x450)),
        Some(other) => return Err(format!("unknown pokey setting {other:?}")),
    };
    if !is_7800(&rom) && rom.len() <= 0x8000 {
        // a 2600 cartridge shows its own standard
        let tv = option("tv").filter(|tv| tv != "auto-pal");
        let vcs = Vcs::new(rom, |key| if key == "tv" { tv.clone() } else { None })?;
        return Ok(Box::new(Compatible(vcs)));
    }
    Ok(Box::new(Pro {
        machine: Atari7800::new(rom, bios.clone(), pal, pokey)?,
        bios,
        pal,
        pokey,
    }))
}

struct Pro {
    machine: Atari7800,
    bios: Option<Vec<u8>>,
    pal: Option<bool>,
    pokey: Option<Option<u16>>,
}

impl Console for Pro {
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &atari_7800::LOG_CHIPS
    }
    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.machine.core.write_log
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
            controls.fire[port] = [held(&format!("Joy{n}Fire1")), held(&format!("Joy{n}Fire2"))];
        }
        controls.reset = held("Reset");
        controls.select = held("Select");
        controls.pause = held("Pause");
        controls.expert = [
            input.switches.contains("LeftDifficulty"),
            input.switches.contains("RightDifficulty"),
        ];
        self.machine.set_controls(controls);
    }
    fn metadata(&self) -> MachineMetadata {
        let pal = self.machine.core.pal();
        MachineMetadata {
            machine_id: ID.to_string(),
            model: Some(ID.to_string()),
            region: Some(if pal { "pal" } else { "ntsc" }.to_string()),
            pixel_aspect: if pal { (1, 1) } else { (6, 7) },
            notes: vec![
                "Flat and SuperGame cartridges with RAM, ROM at $4000 and POKEY; no Activision, Absolute, \
                 banked-RAM, Souper or bankset boards"
                    .to_string(),
                "ProLine joysticks; no light gun, trackball or paddles".to_string(),
                "The palette approximates a television's".to_string(),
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
        let core = &self.machine.core;
        let mut maria: Vec<(String, u64)> = (0x20u8..0x40)
            .map(|r| (format!("r{r:02x}"), u64::from(core.maria.register(r))))
            .collect();
        maria.push(("line".to_string(), u64::from(core.line)));
        maria.push(("cycle".to_string(), u64::from(core.x)));
        maria.push(("inptctrl".to_string(), u64::from(core.control)));
        let mut chips = vec![
            ("maria", maria),
            (
                "riot",
                (0x280..0x285)
                    .map(|a| (format!("r{a:03x}"), u64::from(core.riot.peek(a))))
                    .collect(),
            ),
        ];
        // its sound half, all a 7800 program has of it
        let voices = [
            ("audc", core.audio.map(|a| a.control)),
            ("audf", core.audio.map(|a| a.frequency)),
            ("audv", core.audio.map(|a| a.volume)),
        ];
        chips.push((
            "tia",
            voices
                .iter()
                .flat_map(|(name, values)| {
                    (0..2).map(move |n| (format!("{name}{n}"), u64::from(values[n])))
                })
                .collect(),
        ));
        if core.cart.pokey.is_some() {
            chips.push((
                "pokey",
                (0..16)
                    .map(|r| (format!("r{r:02x}"), u64::from(core.pokey.register(r))))
                    .collect(),
            ));
        }
        chips
    }
    fn cartridge(&self) -> CartridgeStatus {
        let cart = &self.machine.core.cart;
        CartridgeStatus {
            attached: true,
            mapper: Some(if cart.supergame { "supergame" } else { "flat" }.to_string()),
            active_banks: vec![NamedValue {
                key: "bank".to_string(),
                value: DebugValue::U64(u64::from(cart.bank)),
            }],
        }
    }
    fn insert(&mut self, rom: Vec<u8>) -> Result<(), String> {
        self.machine = Atari7800::new(rom, self.bios.clone(), self.pal, self.pokey)?;
        Ok(())
    }
}

/// A 2600 cartridge in a 7800: either button fires.
struct Compatible(Vcs);

impl Console for Compatible {
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        self.0.log_chips()
    }
    #[cfg(feature = "debug")]
    fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        self.0.write_log_mut()
    }
    fn layers(&self) -> &'static [&'static str] {
        self.0.layers()
    }
    fn hide_layers(&mut self, hidden: u32) {
        self.0.hide_layers(hidden);
    }
    fn machine(&self) -> &dyn Machine {
        self.0.machine()
    }
    fn machine_mut(&mut self) -> &mut dyn Machine {
        self.0.machine_mut()
    }
    fn frames(&self) -> u64 {
        self.0.frames()
    }
    fn profile(&self) -> MachineProfile {
        profile()
    }
    fn is_switch(&self, key: &str) -> bool {
        SWITCHES.contains(&key)
    }
    fn apply(&mut self, input: &Input) {
        let mut input = input.clone();
        for port in 1..=2 {
            if input.held.contains(&format!("Joy{port}Fire2")) {
                input.held.insert(format!("Joy{port}Fire1"));
            }
        }
        self.0.apply(&input);
    }
    fn metadata(&self) -> MachineMetadata {
        let mut metadata = self.0.metadata();
        metadata.machine_id = ID.to_string();
        metadata.model = Some(vcs::ID.to_string());
        metadata
    }
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.0.set_register(name, value)
    }
    fn stack(&self) -> u8 {
        self.0.stack()
    }
    fn chips(&self) -> Vec<(&'static str, Vec<(String, u64)>)> {
        self.0.chips()
    }
    fn cartridge(&self) -> CartridgeStatus {
        self.0.cartridge()
    }
    fn insert(&mut self, rom: Vec<u8>) -> Result<(), String> {
        if is_7800(&rom) {
            return Err("start again to change between 2600 and 7800 cartridges".to_string());
        }
        self.0.insert(rom)
    }
}
