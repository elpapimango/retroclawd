//! The Lynx: a joypad, A and B, two option buttons and Pause, on a screen some games want turned on its side.
use crate::vcs::text_option;
use crate::{Console, Input, file, keys};
use adapter_api::{
    CartridgeStatus, CpuFamily, CpuInfo, DebugValue, MACHINE_PROFILE_CONTRACT_VERSION,
    MachineCapability, MachineMetadata, MachineProfile, MediaKind, NamedValue,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use atari_lynx::{Controls, Lynx, Rotation};
use machine::Machine;

pub(crate) const ID: &str = "atari-lynx";
const KEYS: [&str; 9] = [
    "Up", "Down", "Left", "Right", "A", "B", "Option1", "Option2", "Pause",
];

pub(crate) fn profile() -> MachineProfile {
    MachineProfile {
        machine_id: ID.to_string(),
        display_name: "Atari Lynx".to_string(),
        cpu_family: CpuFamily::Mos6502,
        default_region: Some("world".to_string()),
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
                "ROM image (.lnx, a bare .lyx, or a BS93 .o program)",
            ),
            file("rom_bios", true, "Lynx boot ROM, 512 bytes"),
            text_option(
                "rotate",
                &["auto", "none", "left", "right"],
                "Which way the console is held; auto reads the .lnx header",
            ),
        ],
        key_names: keys(&KEYS.map(str::to_string)),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "65SC02".to_string(),
            family: CpuFamily::Mos6502,
            address_space: "cpu".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

pub(crate) struct Handheld {
    machine: Lynx,
    boot: Vec<u8>,
    rotate: Option<Rotation>,
}

pub(crate) fn create(
    rom: Vec<u8>,
    boot: Option<Vec<u8>>,
    option: impl Fn(&str) -> Option<String>,
) -> Result<Handheld, String> {
    let rotate = match option("rotate").as_deref() {
        None | Some("auto") => None,
        Some("none") => Some(Rotation::None),
        Some("left") => Some(Rotation::Left),
        Some("right") => Some(Rotation::Right),
        Some(other) => return Err(format!("unknown rotation {other:?}")),
    };
    let boot = boot.ok_or("the Lynx needs its boot ROM (rom_bios)")?;
    let mut handheld = Handheld {
        machine: Lynx::new(rom, boot.clone())?,
        boot,
        rotate,
    };
    handheld.turn();
    Ok(handheld)
}

impl Handheld {
    fn turn(&mut self) {
        if let Some(rotation) = self.rotate {
            self.machine.core.cart.rotation = rotation;
        }
    }
}

/// The joypad direction of the console under each direction of the screen: up, down, left, right.
fn directions(rotation: Rotation) -> [usize; 4] {
    match rotation {
        Rotation::None => [0, 1, 2, 3],
        Rotation::Left => [2, 3, 1, 0],
        Rotation::Right => [3, 2, 0, 1],
    }
}

impl Console for Handheld {
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &atari_lynx::LOG_CHIPS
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
    fn is_switch(&self, _key: &str) -> bool {
        false
    }
    fn apply(&mut self, input: &Input) {
        let held = |name: &str| input.held.contains(name);
        let mut pad = [false; 4];
        for (screen, console) in directions(self.machine.core.cart.rotation)
            .into_iter()
            .enumerate()
        {
            pad[console] |= held(KEYS[screen]);
        }
        let [up, down, left, right] = pad;
        self.machine.set_controls(Controls {
            up,
            down,
            left,
            right,
            a: held("A"),
            b: held("B"),
            option1: held("Option1"),
            option2: held("Option2"),
            pause: held("Pause"),
        });
    }
    fn metadata(&self) -> MachineMetadata {
        MachineMetadata {
            machine_id: ID.to_string(),
            model: Some(ID.to_string()),
            region: Some("world".to_string()),
            pixel_aspect: (1, 1),
            notes: vec![
                "No ComLynx cable: the console hears only what it sends".to_string(),
                "Display DMA does not slow the CPU; sound is mono".to_string(),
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
    fn disassemble(&self, bytes: &[u8], address: u16) -> (String, usize) {
        cpu_65sc02::disassemble(bytes, address)
    }
    fn chips(&self) -> Vec<(&'static str, Vec<(String, u64)>)> {
        let core = &self.machine.core;
        let timers = core
            .mikey
            .timers
            .iter()
            .enumerate()
            .flat_map(|(n, t)| {
                [
                    (format!("t{n}_backup"), u64::from(t.backup)),
                    (format!("t{n}_control"), u64::from(t.control)),
                    (format!("t{n}_count"), u64::from(t.count)),
                ]
            })
            .chain([
                ("dispctl".to_string(), u64::from(core.mikey.display_control)),
                ("dispadr".to_string(), u64::from(core.mikey.display_address)),
                ("mapctl".to_string(), u64::from(core.map)),
            ])
            .collect();
        let suzy = (0x00u8..0x30)
            .step_by(2)
            .map(|r| {
                let word = u16::from_le_bytes([core.suzy.read(r), core.suzy.read(r + 1)]);
                (format!("fc{r:02x}"), u64::from(word))
            })
            .collect();
        vec![("mikey", timers), ("suzy", suzy)]
    }
    fn cartridge(&self) -> CartridgeStatus {
        CartridgeStatus {
            attached: true,
            mapper: Some("shift register and counter".to_string()),
            active_banks: vec![NamedValue {
                key: "block".to_string(),
                value: DebugValue::U64(u64::from(self.machine.core.cart.block)),
            }],
        }
    }
    fn insert(&mut self, rom: Vec<u8>) -> Result<(), String> {
        self.machine = Lynx::new(rom, self.boot.clone())?;
        self.turn();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_console_keeps_the_directions_of_the_screen() {
        for rotation in [Rotation::None, Rotation::Left, Rotation::Right] {
            let mut seen = directions(rotation);
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2, 3]);
        }
        // turned left, the console's left points up
        assert_eq!(directions(Rotation::Left)[0], 2);
        assert_eq!(directions(Rotation::Right)[0], 3);
    }
}
