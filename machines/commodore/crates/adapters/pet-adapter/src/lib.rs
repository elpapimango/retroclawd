//! The Commodore PET (`commodore-pet`) and the CBM 8032 (`commodore-cbm-8032`) as a machine adapter: two ids, because they have
//! different keyboards and a profile has one.

use adapter_api::typed_keys::TypedKeys;
use adapter_api::{
    CpuFamily, CpuInfo, DebugValue, DiskStatus, MACHINE_PROFILE_CONTRACT_VERSION, MachineAdapter,
    MachineCapability, MachineCommand, MachineCreateRequest, MachineKeyInfo, MachineMetadata,
    MachineProfile, MachineResponse, MediaKind, MediaSlot, MediaSnapshot, NamedValue,
    REQUIRED_MACHINE_DEBUG_CAPABILITIES, TapeStatus,
};
use d64::D64;
use machine_shell::{Emulated, Shell, blob, bool_option, choice, enum_option, file_option};
use pet::{CLOCK_HZ, Model, Pet, Roms, SAMPLE_RATE, keyboard};

const PET: &str = "commodore-pet";
const CBM_8032: &str = "commodore-cbm-8032";
const MODELS: [(&str, Model); 3] = [
    ("4032", Model::Cbm4032),
    ("2001", Model::Pet2001),
    ("3032", Model::Cbm3032),
];

#[derive(Clone)]
struct Machine(Pet, TypedKeys<keyboard::Place>);

fn value<'a>(options: &'a [NamedValue], key: &str) -> Option<&'a DebugValue> {
    options.iter().find(|o| o.key == key).map(|o| &o.value)
}

fn key_names(business: bool) -> Vec<MachineKeyInfo> {
    let typed = keyboard::typed(business);
    let mut keys = Vec::new();
    for (row, names) in keyboard::matrix(business).iter().enumerate() {
        for (bit, name) in names.iter().enumerate().filter(|n| !n.1.is_empty()) {
            let chars: String = typed
                .iter()
                .filter(|t| t.1 == (row as u8, bit as u8) && !t.2)
                .map(|t| t.0)
                .collect();
            keys.push(MachineKeyInfo::new(name).with_chars(&chars));
        }
    }
    keys.extend(
        keyboard::WITH_SHIFT
            .iter()
            .map(|k| MachineKeyInfo::new(k.0)),
    );
    keys
}

fn profile(business: bool) -> MachineProfile {
    let mut options = Vec::new();
    if !business {
        options.push(enum_option(
            "model",
            &MODELS.map(|m| m.0),
            "2001: BASIC 1; 3032: BASIC 2; 4032: BASIC 4",
        ));
    }
    options.extend([
        enum_option("ram", &["32", "16", "8", "4"], "RAM in KB"),
        bool_option(
            "run",
            "Start an attached .prg: RUN is typed once BASIC is at its prompt",
        ),
        file_option("rom_basic", true, "BASIC (8 KB, BASIC 4: 12 KB)"),
        file_option("rom_editor", true, "Screen editor (2 KB)"),
        file_option("rom_kernal", true, "KERNAL (4 KB)"),
        file_option("rom_characters", true, "Character ROM (2 KB)"),
    ]);
    MachineProfile {
        machine_id: if business { CBM_8032 } else { PET }.to_string(),
        display_name: if business {
            "Commodore CBM 8032"
        } else {
            "Commodore PET"
        }
        .to_string(),
        cpu_family: CpuFamily::Mos6502,
        default_region: None,
        contract_version: MACHINE_PROFILE_CONTRACT_VERSION,
        debug_capabilities: REQUIRED_MACHINE_DEBUG_CAPABILITIES.to_vec(),
        capabilities: vec![
            MachineCapability::Video,
            MachineCapability::Audio,
            MachineCapability::SaveState,
            MachineCapability::Debug,
            MachineCapability::Tape,
            MachineCapability::Disk,
        ],
        media_kinds: vec![MediaKind::Program, MediaKind::Tape, MediaKind::Disk],
        options,
        key_names: key_names(business),
        cpus: vec![CpuInfo {
            id: "main".to_string(),
            name: "MOS 6502".to_string(),
            family: CpuFamily::Mos6502,
            address_space: "main".to_string(),
        }],
        axis_names: Vec::new(),
        typing_ms: None,
    }
}

impl Emulated for Machine {
    const ADAPTER_ID: &'static str = "retroclawd.commodore.pet";
    const VERSION: &'static str = build_info::version_tag!();

    fn profiles() -> Vec<MachineProfile> {
        vec![profile(false), profile(true)]
    }

    fn create(request: &MachineCreateRequest) -> Result<Self, String> {
        let model = if request.machine_id == CBM_8032 {
            Model::Cbm8032
        } else {
            let name = choice(request, "model", MODELS[0].0);
            MODELS
                .iter()
                .find(|m| m.0 == name)
                .ok_or_else(|| format!("no PET model {name:?}"))?
                .1
        };
        let ram = choice(request, "ram", "32")
            .parse()
            .map_err(|_| "ram is a number of KB")?;
        let rom = |key: &str| {
            blob(request, key)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| format!("missing required binary blob: {key}"))
        };
        let roms = Roms {
            basic: rom("rom_basic")?,
            editor: rom("rom_editor")?,
            kernal: rom("rom_kernal")?,
            characters: rom("rom_characters")?,
        };
        let business = model.business_keyboard();
        let typed = TypedKeys::with_shift(keyboard::typed(business), keyboard::shift(business));
        Pet::new(model, ram, roms).map(|m| Self(m, typed))
    }

    fn metadata(&self) -> MachineMetadata {
        MachineMetadata {
            machine_id: if self.0.sys.model.business_keyboard() {
                CBM_8032
            } else {
                PET
            }
            .to_string(),
            frame_rate: (CLOCK_HZ, self.0.frame_clocks()),
            pixel_aspect: if self.0.sys.model.columns() == 80 {
                (1, 2)
            } else {
                (1, 1)
            },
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

    fn stopped(&self) -> bool {
        self.0.cpu.halted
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
        let m = &mut self.0;
        let ack = |()| MachineResponse::Ack;
        Some(match command {
            MachineCommand::GetKeyNames => Ok(MachineResponse::KeyNames(self.1.key_names())),
            MachineCommand::AttachMedia {
                kind: MediaKind::Program,
                bytes,
                options,
                ..
            } => match value(options, "org") {
                Some(DebugValue::U64(at)) if *at <= 0xFFFF => {
                    m.load_program(*at as u16, bytes.clone()).map(ack)
                }
                _ => Err("a PET program needs its load address (org)".to_string()),
            },
            MachineCommand::AttachMedia {
                slot: MediaSlot::Tape,
                bytes,
                options,
                ..
            } => {
                let speed = match value(options, "tape_speed") {
                    Some(DebugValue::U64(n)) => (*n).clamp(1, 1000) as u32,
                    _ => 1,
                };
                c64_tape::parse_tap(bytes)
                    .map(|t| {
                        m.attach_tape(t, speed);
                        ack(())
                    })
                    .map_err(|e| e.to_string())
            }
            MachineCommand::DetachMedia {
                slot: MediaSlot::Tape,
            } => {
                m.sys.tape = None;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::AttachMedia {
                slot: MediaSlot::Disk { drive },
                bytes,
                ..
            } => {
                if *drive != 0 {
                    return Some(Err(format!(
                        "the PET here has one disk drive (device 8), not drive {drive}"
                    )));
                }
                D64::parse(bytes)
                    .map(|d| {
                        m.attach_disk(Some(d));
                        ack(())
                    })
                    .map_err(|e| format!("not a .d64 disk image: {e}"))
            }
            MachineCommand::DetachMedia {
                slot: MediaSlot::Disk { drive: 0 },
            } => {
                m.attach_disk(None);
                Ok(MachineResponse::Ack)
            }
            MachineCommand::ExportDisk {
                drive: 0,
                only_if_modified,
            } => {
                let wanted = m.sys.device.changed || !only_if_modified;
                Ok(MachineResponse::DiskImage(
                    m.sys.disk.as_ref().filter(|_| wanted).map(D64::to_bytes),
                ))
            }
            MachineCommand::MarkDiskSaved { drive: 0 } => {
                m.sys.device.changed = false;
                Ok(MachineResponse::Ack)
            }
            MachineCommand::GetMediaSnapshot => {
                let (motor, moves) = (m.sys.motor(), m.sys.tape_moves());
                let tape = m.sys.tape.as_ref().map(|t| {
                    let now = t.playback_state();
                    TapeStatus {
                        attached: true,
                        playing: moves && !now.finished,
                        finished: now.finished,
                        speed_multiplier: now.speed_multiplier,
                        position: Some(now.position as u64),
                        total: Some(now.pulses as u64),
                        motor_on: Some(motor),
                        ear_bit: Some(t.read_bit()),
                        cycles_until_next_edge: None,
                        spin_down_cycles: None,
                    }
                });
                let disks = vec![DiskStatus {
                    attached: m.sys.disk.is_some(),
                    image_id: None,
                    drive: Some(0),
                    head: None,
                    track: None,
                    sector: None,
                    controller_phase: None,
                }];
                Ok(MachineResponse::MediaSnapshot(MediaSnapshot {
                    tape,
                    disks,
                    cartridge: None,
                }))
            }
            _ => return None,
        })
    }

    #[cfg(feature = "debug")]
    fn registers(&self) -> adapter_api::RegisterSnapshot {
        machine_shell::mos6502_registers(self.0.cpu.registers(), self.0.cpu.p)
    }

    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.0.cpu.set_register(name, value)
    }

    #[cfg(feature = "debug")]
    fn disassemble(&self, address: u64) -> (String, usize) {
        let pc = address as u16;
        let bytes: Vec<u8> = (0..3)
            .map(|i| self.0.sys.peek(pc.wrapping_add(i)))
            .collect();
        mos6502::disassemble::disassemble(&bytes, pc)
    }

    #[cfg(feature = "debug")]
    fn spaces(&self) -> Vec<(&'static str, u8)> {
        vec![("main", 16), ("screen", 11)]
    }

    #[cfg(feature = "debug")]
    fn peek_space(&self, space: &str, address: u64) -> Option<u8> {
        let sys = &self.0.sys;
        match space {
            "main" => Some(sys.peek(address as u16)),
            "screen" => Some(sys.screen[address as usize & (sys.screen.len() - 1)]),
            _ => None,
        }
    }

    #[cfg(feature = "debug")]
    fn poke_space(&mut self, space: &str, address: u64, value: u8) -> bool {
        let sys = &mut self.0.sys;
        let at = address as usize;
        let screen = sys.screen.len() - 1;
        let byte = match (space, at) {
            ("main", 0..=0x7FFF) => sys.ram.get_mut(at),
            ("main", 0x8000..=0x8FFF) | ("screen", _) => sys.screen.get_mut(at & screen),
            _ => None,
        };
        byte.map(|b| *b = value).is_some()
    }

    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<adapter_api::ChipSnapshot> {
        use adapter_api::ChipSnapshot;
        let sys = &self.0.sys;
        let registers = |peek: &dyn Fn(u8) -> u8, n: u8| (0..n).map(peek).collect::<Vec<u8>>();
        let lines = sys.device.out();
        let mut chips = vec![
            ChipSnapshot::new("pia1", [("motor", u64::from(sys.motor()))])
                .with_blob("registers", registers(&|r| sys.pia1.peek(r), 4)),
            ChipSnapshot::new(
                "pia2",
                [
                    ("drive_dav", u64::from(lines.dav)),
                    ("drive_nrfd", lines.nrfd.into()),
                    ("drive_ndac", lines.ndac.into()),
                ],
            )
            .with_blob("registers", registers(&|r| sys.pia2.peek(r), 4)),
            ChipSnapshot::new("via", [("lower_case", u64::from(sys.lower_case()))])
                .with_blob("registers", registers(&|r| sys.via.peek(r), 16)),
        ];
        if sys.model.has_crtc() {
            chips.push(
                ChipSnapshot::new(
                    "crtc",
                    [
                        ("selected", u64::from(sys.crtc.selected)),
                        ("start", sys.crtc.start().into()),
                    ],
                )
                .with_blob("registers", sys.crtc.registers.to_vec()),
            );
        }
        chips
    }

    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &pet::LAYERS
    }

    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, bits: u32) {
        self.0.sys.hidden_layers = bits;
    }

    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str] {
        &pet::LOG_CHIPS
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
