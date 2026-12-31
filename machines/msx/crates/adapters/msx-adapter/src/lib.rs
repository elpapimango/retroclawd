//! The MSX1 (`msx`) as a machine adapter.

use adapter_api::typed_keys::TypedKeys;
use adapter_api::{
    CartridgeStatus, CpuFamily, CpuInfo, DebugValue, MACHINE_PROFILE_CONTRACT_VERSION,
    MachineAdapter, MachineCapability, MachineCommand, MachineCreateRequest, MachineKeyInfo,
    MachineMetadata, MachineProfile, MachineResponse, MediaKind, MediaSlot, MediaSnapshot,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES, TapeStatus,
};
use machine_shell::{Emulated, Shell, blob, choice, enum_option, file_option};
use msx1::cart::{Cart, Mapper};
use msx1::tape::Tape;
use msx1::{CLOCK_HZ, CONTROLS, LINE_CYCLES, Msx, SAMPLE_RATE, Tv, keyboard};

const ID: &str = "msx";
const MAPPERS: [&str; 6] = ["auto", "plain", "konami", "konami-scc", "ascii8", "ascii16"];

#[derive(Clone)]
struct Machine(Msx, TypedKeys<keyboard::Place>);

/// The keys with the characters they type without Shift, then the two joysticks.
fn key_names() -> Vec<MachineKeyInfo> {
    let mut keys = Vec::new();
    for (row, names) in keyboard::KEYS.iter().enumerate() {
        for (bit, name) in names.iter().enumerate() {
            let place = (row as u8, bit as u8);
            let chars: String = keyboard::typed()
                .filter(|t| t.1 == place && !t.2)
                .map(|t| t.0)
                .collect();
            keys.push(MachineKeyInfo::new(name).with_chars(&chars));
        }
    }
    for port in ["Joy1", "Joy2"] {
        keys.extend(
            CONTROLS
                .iter()
                .map(|c| MachineKeyInfo::new(&format!("{port}{c}"))),
        );
    }
    keys
}

fn cartridge(
    request: &MachineCreateRequest,
    rom: &str,
    mapper: &str,
) -> Result<Option<Cart>, String> {
    let Some(bytes) = blob(request, rom) else {
        return Ok(None);
    };
    let mapper = Mapper::named(choice(request, mapper, "auto"), bytes)
        .unwrap_or_else(|| Mapper::guess(bytes));
    Cart::new(bytes.to_vec(), mapper).map(Some)
}

impl Emulated for Machine {
    const ADAPTER_ID: &'static str = "retroclawd.msx.machine";
    const VERSION: &'static str = build_info::version_tag!();

    fn profiles() -> Vec<MachineProfile> {
        vec![MachineProfile {
            machine_id: ID.to_string(),
            display_name: "MSX".to_string(),
            cpu_family: CpuFamily::Z80,
            default_region: None,
            contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
            debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
            capabilities: vec![
                MachineCapability::Video,
                MachineCapability::Audio,
                MachineCapability::SaveState,
                MachineCapability::Debug,
                MachineCapability::Tape,
            ],
            media_kinds: vec![MediaKind::Tape],
            options: vec![
                file_option(
                    "rom",
                    false,
                    "Cartridge image for slot 1 (.rom); without one BASIC starts",
                ),
                file_option("rom2", false, "Cartridge image for slot 2 (.rom)"),
                file_option(
                    "rom_bios",
                    true,
                    "The BIOS and BASIC of an MSX1 (32 KB), or C-BIOS",
                ),
                enum_option(
                    "mapper",
                    &MAPPERS,
                    "The bank chip of slot 1's cartridge; auto finds it by what the program writes",
                ),
                enum_option("mapper2", &MAPPERS, "The bank chip of slot 2's cartridge"),
                enum_option(
                    "tv",
                    &["auto", "50hz", "60hz"],
                    "The picture's rate; auto takes what the BIOS was made for",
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
        let tv = match choice(request, "tv", "auto") {
            "50hz" => Some(Tv::Hz50),
            "60hz" => Some(Tv::Hz60),
            _ => None,
        };
        let carts = [
            cartridge(request, "rom", "mapper")?,
            cartridge(request, "rom2", "mapper2")?,
        ];
        let typed = TypedKeys::with_shift(keyboard::typed(), keyboard::SHIFT);
        Msx::new(bios.to_vec(), carts, tv).map(|m| Self(m, typed))
    }

    fn metadata(&self) -> MachineMetadata {
        let tv = self.0.sys.tv;
        MachineMetadata {
            machine_id: ID.to_string(),
            region: Some(if tv == Tv::Hz50 { "pal" } else { "ntsc" }.to_string()),
            frame_rate: (CLOCK_HZ, u32::from(tv.lines()) * LINE_CYCLES),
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
        let machine = &mut self.0;
        self.1.key(name, pressed, &mut |place, down| {
            machine.key_at(place, down)
        }) || machine.key(name, pressed)
    }

    fn other(&mut self, command: &MachineCommand) -> Option<Result<MachineResponse, String>> {
        let sys = &mut self.0.sys;
        Some(match command {
            MachineCommand::GetKeyNames => Ok(MachineResponse::KeyNames(self.1.key_names())),
            MachineCommand::AttachMedia {
                slot: MediaSlot::Tape,
                bytes,
                options,
                ..
            } => {
                let speed = options.iter().find(|o| o.key == "tape_speed");
                let speed = match speed.map(|o| &o.value) {
                    Some(DebugValue::U64(speed)) => u32::try_from(*speed).unwrap_or(u32::MAX),
                    _ => 1,
                };
                Tape::new(bytes, speed).map(|tape| {
                    sys.tape = Some(tape);
                    MachineResponse::Ack
                })
            }
            MachineCommand::DetachMedia {
                slot: MediaSlot::Tape,
            } => {
                sys.tape = None;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::GetMediaSnapshot => {
                let motor = sys.motor();
                let tape = sys.tape.as_ref().map(|t| TapeStatus {
                    attached: true,
                    playing: motor && !t.finished(),
                    finished: t.finished(),
                    speed_multiplier: t.speed(),
                    position: Some(t.at() as u64),
                    total: Some(t.len() as u64),
                    motor_on: Some(motor),
                    ear_bit: Some(t.position.level),
                    cycles_until_next_edge: None,
                    spin_down_cycles: None,
                });
                let cartridge = sys.carts.iter().flatten().next().map(|c| CartridgeStatus {
                    attached: true,
                    mapper: Some(format!("{:?}", c.mapper())),
                    active_banks: Vec::new(),
                });
                Ok(MachineResponse::MediaSnapshot(MediaSnapshot {
                    tape,
                    disks: Vec::new(),
                    cartridge,
                }))
            }
            _ => return None,
        })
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
        vec![("main", 16), ("ram", 16), ("vram", 14), ("rom", 22)]
    }

    #[cfg(feature = "debug")]
    fn peek_space(&self, space: &str, address: u64) -> Option<u8> {
        let sys = &self.0.sys;
        let at = address as usize;
        match space {
            "main" => Some(sys.peek(address as u16)),
            "ram" => Some(sys.ram[at & 0xFFFF]),
            "vram" => Some(sys.vdp.vram()[at & 0x3FFF]),
            "rom" => Some(
                sys.carts[0]
                    .as_ref()
                    .and_then(|c| c.rom().get(at))
                    .copied()
                    .unwrap_or(0xFF),
            ),
            _ => None,
        }
    }

    #[cfg(feature = "debug")]
    fn poke_space(&mut self, space: &str, address: u64, value: u8) -> bool {
        let sys = &mut self.0.sys;
        let at = address as usize & 0xFFFF;
        match space {
            "main" if sys.slots >> (at >> 14 << 1) & 3 == 3 => sys.ram[at] = value,
            "ram" => sys.ram[at] = value,
            "vram" => sys.vdp.poke_vram(at, value),
            _ => return false,
        }
        true
    }

    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<adapter_api::ChipSnapshot> {
        use adapter_api::ChipSnapshot;
        let sys = &self.0.sys;
        let psg: Vec<u8> = (0..16).map(|r| sys.psg.read_register(r)).collect();
        let mut chips = vec![
            ChipSnapshot::new("vdp", sys.vdp.debug_fields())
                .with_blob("registers", sys.vdp.registers().to_vec()),
            ChipSnapshot::new(
                "psg",
                [("selected", u64::from(sys.psg.selected_register()))],
            )
            .with_blob("registers", psg),
            ChipSnapshot::new(
                "ppi",
                [
                    ("slots", u64::from(sys.slots)),
                    ("port_c", u64::from(sys.port_c)),
                ],
            ),
        ];
        for (cart, id) in sys.carts.iter().zip(["cartridge1", "cartridge2"]) {
            let Some(cart) = cart else {
                continue;
            };
            let [a, b, c, d] = cart.banks().map(u64::from);
            chips.push(ChipSnapshot::new(
                id,
                [("bank0", a), ("bank1", b), ("bank2", c), ("bank3", d)],
            ));
            if let Some(scc) = cart.scc() {
                chips.push(ChipSnapshot::new("scc", scc.debug_fields()));
            }
        }
        chips
    }

    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &msx1::LAYERS
    }

    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, bits: u32) {
        self.0.sys.vdp.hidden_layers = bits;
    }

    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &msx1::LOG_CHIPS
    }

    #[cfg(feature = "debug")]
    fn write_log(&mut self) -> Option<&mut write_log::WriteLog> {
        Some(&mut self.0.sys.write_log)
    }
}

static ADAPTER: Shell<Machine> = Shell::new();

/// The machines of this adapter, for the host to link in.
#[must_use]
pub fn adapter() -> &'static dyn MachineAdapter {
    &ADAPTER
}
