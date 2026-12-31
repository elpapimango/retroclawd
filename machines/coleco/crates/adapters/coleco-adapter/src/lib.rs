//! The ColecoVision (`colecovision`) as a machine adapter.

use adapter_api::{
    CpuFamily, CpuInfo, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter, MachineCapability,
    MachineCreateRequest, MachineKeyInfo, MachineMetadata, MachineProfile, MediaKind,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use colecovision::{CONTROLS, ColecoVision, LINE_CYCLES, SAMPLE_RATE, Tv};
use machine_shell::{Emulated, Shell, blob, choice, enum_option, file_option};

const ID: &str = "colecovision";

#[derive(Clone)]
struct Coleco(ColecoVision);

/// Both controllers. The first one's keypad is typed: digits, `*` and `#`.
fn key_names() -> Vec<MachineKeyInfo> {
    let mut keys = Vec::new();
    for port in ["Joy1", "Joy2"] {
        for control in CONTROLS {
            let chars = match (port, control) {
                ("Joy1", "Star") => "*",
                ("Joy1", "Hash") => "#",
                ("Joy1", key) => key.strip_prefix("Key").unwrap_or(""),
                _ => "",
            };
            keys.push(MachineKeyInfo::new(&format!("{port}{control}")).with_chars(chars));
        }
    }
    keys
}

impl Emulated for Coleco {
    const ADAPTER_ID: &'static str = "retroclawd.coleco.machine";
    const VERSION: &'static str = build_info::version_tag!();

    fn profiles() -> Vec<MachineProfile> {
        vec![MachineProfile {
            machine_id: ID.to_string(),
            display_name: "ColecoVision".to_string(),
            cpu_family: CpuFamily::Z80,
            default_region: Some("ntsc".to_string()),
            contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
            debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
            capabilities: vec![
                MachineCapability::Video,
                MachineCapability::Audio,
                MachineCapability::SaveState,
                MachineCapability::Debug,
            ],
            media_kinds: vec![MediaKind::Cartridge],
            options: vec![
                file_option(
                    "rom",
                    false,
                    "ROM image (.col, .rom, .bin), up to 32 KB or a MegaCart of 64 KB to 1 MB; without one the BIOS shows its own screen",
                ),
                file_option("rom_bios", true, "The console's 8 KB BIOS"),
                enum_option(
                    "tv",
                    &["ntsc", "pal"],
                    "The TV system: NTSC is 262 lines at 59.92 Hz, PAL 313 lines at 49.70 Hz",
                ),
            ],
            key_names: key_names(),
            cpus: vec![CpuInfo {
                id: "main".to_string(),
                name: "Zilog Z80".to_string(),
                family: CpuFamily::Z80,
                address_space: "main".to_string(),
            }],
            axis_names: Vec::new(),
            typing_ms: None,
        }]
    }

    fn create(request: &MachineCreateRequest) -> Result<Self, String> {
        let bios = blob(request, "rom_bios").ok_or("missing required binary blob: rom_bios")?;
        let tv = if choice(request, "tv", "ntsc") == "pal" {
            Tv::Pal
        } else {
            Tv::Ntsc
        };
        ColecoVision::new(bios.to_vec(), blob(request, "rom").map(<[u8]>::to_vec), tv).map(Self)
    }

    fn metadata(&self) -> MachineMetadata {
        let tv = self.0.sys.tv;
        MachineMetadata {
            machine_id: ID.to_string(),
            region: Some(if tv == Tv::Pal { "pal" } else { "ntsc" }.to_string()),
            frame_rate: (tv.clock_hz(), u32::from(tv.lines()) * LINE_CYCLES),
            pixel_aspect: (8, 7),
            audio_channels: 1,
            audio_sample_rate: SAMPLE_RATE,
            ..MachineMetadata::default()
        }
    }

    fn step(&mut self) -> (u32, bool) {
        self.0.step()
    }

    fn pc(&self) -> u64 {
        self.0.cpu.pc.into()
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn frame(&self) -> (u32, u32, Vec<u8>) {
        self.0.frame()
    }

    fn audio(&mut self) -> Vec<f32> {
        self.0.sys.sound.take()
    }

    fn save_state(&self) -> Vec<u8> {
        self.0.save_state()
    }

    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.0.load_state(bytes)
    }

    fn peek(&self, address: u64) -> u8 {
        self.0.sys.peek(address as u16)
    }

    fn key(&mut self, name: &str, pressed: bool) -> bool {
        self.0.key(name, pressed)
    }

    #[cfg(feature = "debug")]
    fn registers(&self) -> adapter_api::RegisterSnapshot {
        machine_shell::z80_registers(self.0.cpu.registers())
    }

    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.0.cpu.set_register(name, value)
    }

    #[cfg(feature = "debug")]
    fn disassemble(&self, address: u64) -> (String, usize) {
        let pc = address as u16;
        let bytes: Vec<u8> = (0..4)
            .map(|i| self.0.sys.peek(pc.wrapping_add(i)))
            .collect();
        z80::disassemble::disassemble_at(&bytes, pc)
    }

    #[cfg(feature = "debug")]
    fn spaces(&self) -> Vec<(&'static str, u8)> {
        vec![("main", 16), ("vram", 14), ("rom", 20)]
    }

    #[cfg(feature = "debug")]
    fn peek_space(&self, space: &str, address: u64) -> Option<u8> {
        let sys = &self.0.sys;
        match space {
            "main" => Some(sys.peek(address as u16)),
            "vram" => Some(sys.vdp.vram()[address as usize & 0x3FFF]),
            "rom" => Some(
                sys.cart
                    .as_ref()
                    .and_then(|c| c.rom().get(address as usize))
                    .copied()
                    .unwrap_or(0xFF),
            ),
            _ => None,
        }
    }

    #[cfg(feature = "debug")]
    fn poke_space(&mut self, space: &str, address: u64, value: u8) -> bool {
        let sys = &mut self.0.sys;
        match (space, address) {
            ("main", 0x6000..0x8000) => sys.ram[address as usize % colecovision::RAM_SIZE] = value,
            ("vram", _) => sys.vdp.poke_vram(address as usize, value),
            _ => return false,
        }
        true
    }

    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<adapter_api::ChipSnapshot> {
        use adapter_api::ChipSnapshot;
        let sys = &self.0.sys;
        let bank = sys.cart.as_ref().map_or(0, |c| c.bank);
        vec![
            ChipSnapshot::new("vdp", sys.vdp.debug_fields())
                .with_blob("registers", sys.vdp.registers().to_vec()),
            ChipSnapshot::new("psg", sys.psg.debug_fields()),
            ChipSnapshot::new("cartridge", [("bank", u64::from(bank))]),
        ]
    }

    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &colecovision::LAYERS
    }

    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, bits: u32) {
        self.0.sys.vdp.hidden_layers = bits;
    }

    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &colecovision::LOG_CHIPS
    }

    #[cfg(feature = "debug")]
    fn write_log(&mut self) -> Option<&mut write_log::WriteLog> {
        Some(&mut self.0.sys.write_log)
    }
}

static ADAPTER: Shell<Coleco> = Shell::new();

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}

#[cfg(test)]
mod tests {
    use super::*;
    use adapter_api::{BinaryBlob, MachineCommand, MachineInstanceCallRequest, MachineResponse};

    fn request() -> MachineCreateRequest {
        MachineCreateRequest {
            machine_id: ID.to_string(),
            region: None,
            roms: vec![BinaryBlob {
                key: "rom_bios".to_string(),
                bytes: vec![0; 0x2000],
            }],
            options: Vec::new(),
        }
    }

    #[test]
    fn a_machine_needs_its_bios_and_answers_until_it_is_destroyed() {
        let adapter = adapter();
        let none = MachineCreateRequest {
            roms: Vec::new(),
            ..request()
        };
        assert!(
            adapter
                .create_instance(none)
                .unwrap_err()
                .contains("rom_bios")
        );
        let made = adapter.create_instance(request()).unwrap();
        assert_eq!(made.metadata.frame_rate, (3_579_545, 59_736));
        assert_eq!(adapter.step(made.instance), 5, "a NOP and its wait");
        let copy = adapter.clone_instance(made.instance).unwrap().unwrap();
        assert_eq!(adapter.pc(copy), 1);
        let key = |key: &str| {
            let command = MachineCommand::KeyEvent {
                key: key.to_string(),
                pressed: true,
            };
            adapter.instance_call(made.instance, MachineInstanceCallRequest { command })
        };
        assert_eq!(key("joy1_star").unwrap().response, MachineResponse::Ack);
        assert!(key("Joy3Up").is_err());
        adapter.destroy_instance(made.instance).unwrap();
        assert!(key("Joy1Up").is_err());
        assert_eq!(adapter.pc(copy), 1, "the copy lives on");
    }
}
