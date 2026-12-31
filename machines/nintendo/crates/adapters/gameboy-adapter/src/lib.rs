//! The Game Boy (`nintendo-game-boy`) and Game Boy Color (`nintendo-game-boy-color`) as a machine adapter.

use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter,
    MachineCapability, MachineCreateRequest, MachineKeyInfo, MachineMetadata, MachineProfile,
    MediaKind, REQUIRED_MACHINE_DEBUG_CAPABILITIES,
};
use gameboy::{CLOCK_HZ, CONTROLS, FRAME_CLOCKS, GameBoy, Model, SAMPLE_RATE};
use machine_shell::{
    Emulated, SaveFile, Shell, blob, choice, enum_option, file_option, text_option,
};

const GAME_BOY: &str = "nintendo-game-boy";
const COLOR: &str = "nintendo-game-boy-color";

struct Machine {
    machine: GameBoy,
    save: Option<SaveFile>,
}

impl Clone for Machine {
    /// The copy owns no file.
    fn clone(&self) -> Self {
        Self {
            machine: self.machine.clone(),
            save: None,
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let (Some(file), Some(now)) = (&self.save, self.machine.sys.cart.saved()) {
            file.save(&now);
        }
    }
}

fn profile(id: &str, name: &str) -> MachineProfile {
    let cpu = CpuFamily::Other("sm83".to_string());
    MachineProfile {
        machine_id: id.to_string(),
        display_name: name.to_string(),
        cpu_family: cpu.clone(),
        default_region: None,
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
                true,
                "ROM image (.gb, .gbc): no bank chip, MBC1, MBC2, MBC3 with its calendar, or MBC5",
            ),
            enum_option(
                "boot",
                &["off", "on"],
                "Run the console's start-up ROM first, with its logo; off starts the game at once",
            ),
            file_option(
                "rom_boot",
                false,
                "The start-up ROM for boot = on (Game Boy 256 bytes, Color 2304 bytes)",
            ),
            text_option(
                "sram",
                None,
                "The battery RAM's file (default saves/<machine>-<hash>.sav), written at exit when it changed; none: keep it in memory only",
            ),
        ],
        key_names: CONTROLS
            .iter()
            .map(|c| MachineKeyInfo::new(&format!("Joy1{c}")))
            .collect(),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "Sharp SM83".to_string(),
            family: cpu,
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

impl Emulated for Machine {
    const ADAPTER_ID: &'static str = "retroclawd.gameboy.machine";
    const VERSION: &'static str = build_info::version_tag!();

    fn profiles() -> Vec<MachineProfile> {
        vec![
            profile(GAME_BOY, "Game Boy"),
            profile(COLOR, "Game Boy Color"),
        ]
    }

    fn create(request: &MachineCreateRequest) -> Result<Self, String> {
        let model = match request.machine_id.as_str() {
            GAME_BOY => Model::GameBoy,
            COLOR => Model::Color,
            other => return Err(format!("unsupported machine id \"{other}\"")),
        };
        let rom = blob(request, "rom").ok_or("missing required binary blob: rom")?;
        let boot = if choice(request, "boot", "off") == "on" {
            Some(
                blob(request, "rom_boot")
                    .ok_or("boot = on needs the start-up ROM: --rom-boot FILE or --firmware auto")?
                    .to_vec(),
            )
        } else {
            None
        };
        let mut machine = GameBoy::new(model, rom.to_vec(), boot)?;
        let mut save = None;
        if machine.sys.cart.saved().is_some() {
            let option = request.options.iter().find_map(|o| match &o.value {
                DebugValue::Text(v) if o.key == "sram" => Some(v.as_str()),
                _ => None,
            });
            if let Some((mut file, bytes)) = SaveFile::open(option, &request.machine_id, rom) {
                machine.sys.cart.restore(&bytes);
                file.loaded(machine.sys.cart.saved().unwrap_or_default());
                save = Some(file);
            }
        }
        Ok(Self { machine, save })
    }

    fn metadata(&self) -> MachineMetadata {
        let color = self.machine.sys.model == Model::Color;
        MachineMetadata {
            machine_id: if color { COLOR } else { GAME_BOY }.to_string(),
            frame_rate: (CLOCK_HZ, FRAME_CLOCKS),
            pixel_aspect: (1, 1),
            audio_channels: 2,
            audio_sample_rate: SAMPLE_RATE,
            notes: vec![format!(
                "cartridge \"{}\", {:?}",
                self.machine.sys.cart.title(),
                self.machine.sys.cart.chip()
            )],
            ..MachineMetadata::default()
        }
    }

    fn step(&mut self) -> (u32, bool) {
        self.machine.step()
    }

    fn pc(&self) -> u64 {
        self.machine.cpu.pc.into()
    }

    fn stopped(&self) -> bool {
        self.machine.cpu.mode == sm83::Mode::Locked
    }

    fn reset(&mut self) {
        self.machine.reset();
    }

    fn frame(&self) -> (u32, u32, Vec<u8>) {
        (
            gameboy::WIDTH as u32,
            gameboy::HEIGHT as u32,
            self.machine.sys.ppu.picture(),
        )
    }

    fn audio(&mut self) -> Vec<f32> {
        let [left, right] = self.machine.sys.sound.each_mut().map(|s| s.take());
        left.into_iter()
            .zip(right)
            .flat_map(|(l, r)| [l, r])
            .collect()
    }

    fn save_state(&self) -> Vec<u8> {
        self.machine.save_state()
    }

    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.machine.load_state(bytes)
    }

    fn peek(&self, address: u64) -> u8 {
        self.machine.sys.peek(address as u16)
    }

    fn key(&mut self, name: &str, pressed: bool) -> bool {
        self.machine.key(name, pressed)
    }

    #[cfg(feature = "debug")]
    fn registers(&self) -> adapter_api::RegisterSnapshot {
        let cpu = &self.machine.cpu;
        let fields = cpu
            .registers()
            .into_iter()
            .map(|(n, v)| machine_shell::register(n, v, if n == "IME" { 8 } else { 16 }))
            .collect();
        machine_shell::snapshot(
            CpuFamily::Other("sm83".to_string()),
            fields,
            cpu.f,
            &[
                ("Z", sm83::Z),
                ("N", sm83::N),
                ("H", sm83::H),
                ("C", sm83::C),
            ],
        )
    }

    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.machine.cpu.set_register(name, value)
    }

    #[cfg(feature = "debug")]
    fn disassemble(&self, address: u64) -> (String, usize) {
        let pc = address as u16;
        let bytes: Vec<u8> = (0..3)
            .map(|i| self.machine.sys.peek(pc.wrapping_add(i)))
            .collect();
        sm83::disassemble::disassemble_at(&bytes, pc)
    }

    #[cfg(feature = "debug")]
    fn spaces(&self) -> Vec<(&'static str, u8)> {
        vec![
            ("main", 16),
            ("vram", 14),
            ("oam", 8),
            ("wram", 15),
            ("rom", 23),
            ("sram", 17),
        ]
    }

    #[cfg(feature = "debug")]
    fn peek_space(&self, space: &str, address: u64) -> Option<u8> {
        let sys = &self.machine.sys;
        let memory: &[u8] = match space {
            "main" => return Some(sys.peek(address as u16)),
            "vram" => &sys.ppu.vram,
            "oam" => &sys.ppu.oam,
            "wram" => sys.ram(),
            "rom" => sys.cart.rom(),
            "sram" => &sys.cart.state.ram,
            _ => return None,
        };
        Some(memory.get(address as usize).copied().unwrap_or(0xFF))
    }

    #[cfg(feature = "debug")]
    fn poke_space(&mut self, space: &str, address: u64, value: u8) -> bool {
        let sys = &mut self.machine.sys;
        let memory = match space {
            "main" => return sys.poke(address as u16, value),
            "vram" => &mut sys.ppu.vram,
            "oam" => &mut sys.ppu.oam,
            "sram" => &mut sys.cart.state.ram,
            _ => return false,
        };
        memory
            .get_mut(address as usize)
            .map(|b| *b = value)
            .is_some()
    }

    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<adapter_api::ChipSnapshot> {
        use adapter_api::ChipSnapshot;
        let sys = &self.machine.sys;
        let p = &sys.ppu;
        let (low, high, ram) = sys.cart.banks();
        let ppu = [
            ("lcdc", p.lcdc.into()),
            ("stat", p.stat().into()),
            ("scy", p.scy.into()),
            ("scx", p.scx.into()),
            ("ly", p.ly.into()),
            ("lyc", p.lyc.into()),
            ("wy", p.wy.into()),
            ("wx", p.wx.into()),
            ("bgp", p.bgp.into()),
            ("obp0", p.obp[0].into()),
            ("obp1", u64::from(p.obp[1])),
        ];
        vec![
            ChipSnapshot::new("ppu", ppu)
                .with_blob("bg_palette", p.bg_palette.clone())
                .with_blob("obj_palette", p.obj_palette.clone()),
            ChipSnapshot::new("apu", sys.apu.debug_fields())
                .with_blob("wave", sys.apu.wave.to_vec()),
            ChipSnapshot::new("system", sys.debug_fields()),
            ChipSnapshot::new(
                "cartridge",
                [
                    ("rom_low", low as u64),
                    ("rom_high", high as u64),
                    ("ram", ram as u64),
                ],
            ),
        ]
    }

    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &gameboy::LAYERS
    }

    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, bits: u32) {
        self.machine.sys.ppu.hidden_layers = bits;
    }

    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &gameboy::LOG_CHIPS
    }

    #[cfg(feature = "debug")]
    fn write_log(&mut self) -> Option<&mut write_log::WriteLog> {
        Some(&mut self.machine.sys.write_log)
    }
}

static ADAPTER: Shell<Machine> = Shell::new();

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}
