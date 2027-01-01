//! What the adapter needs of a board, and the ones it has. Everything that differs between boards is here: DIP
//! switches, timing, picture shape, address spaces and what the debugger sees.

use std::collections::BTreeMap;

#[cfg(feature = "debug")]
use adapter_api::{
    ChipSnapshot, CpuFamily, DebugValue, DisassemblyLine, NamedValue, RegisterField,
    RegisterSnapshot,
};
use arcade_set::Game;
use capcom_1942::Capcom1942;
#[cfg(feature = "debug")]
use capcom_cps1::SoundSide;
use capcom_cps1::{Cps1, Title};
use capcom_cps2::Cps2;
use cave_68000::Cave;
#[cfg(feature = "debug")]
use cave_68000::SoundView;
use irem_m72::M72;

use crate::{cave_dips, cps1_dips as dips, m72_dips};

pub(crate) type Regions = BTreeMap<String, Vec<u8>>;

/// The DIP switches by name: bank, mask, and the values with the bits they set.
pub(crate) type Dip = (&'static str, usize, u8, &'static [(&'static str, u8)]);

/// The switch banks; a board uses the first ones and leaves the others 0.
pub(crate) type Banks = [u8; 4];

pub(crate) struct BoardInfo {
    pub clock_hz: u64,
    /// Frames a second, as a fraction.
    pub frame_rate: (u32, u32),
    /// Width:height of a pixel.
    pub pixel_aspect: (u16, u16),
    pub audio_rate: u32,
    pub audio_channels: u8,
    pub dips: &'static [Dip],
    pub default_dips: Banks,
    /// Address bits of the main CPU.
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    pub main_bits: u8,
}

pub(crate) trait Board: Send {
    fn info(&self) -> BoardInfo;
    /// One main CPU instruction: its clocks, and whether a frame ended in it.
    fn step(&mut self) -> (u32, bool);
    fn set_dips(&mut self, banks: Banks);
    /// `false` for a control the cabinet does not have.
    fn set_key(&mut self, key: &str, down: bool) -> bool;
    fn render_rgb(&self) -> (u32, u32, Vec<u8>);
    fn drain_audio(&mut self) -> Vec<f32>;
    fn save_state(&self) -> Vec<u8>;
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String>;
    fn pc(&self) -> u64;
    /// A byte of the main CPU's address space, without side effects.
    fn peek(&self, address: u64) -> u8;
    /// Sets a register of the main CPU; "PC" goes on from that address.
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String>;
    /// The layers of the picture a debugger can hide.
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str];
    /// Hides these, a bit each.
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32);
    /// The chips whose register writes can be logged.
    #[cfg(feature = "debug")]
    fn log_chips(&self) -> &'static [&'static str];
    /// Logs the writes to these; none switches it off.
    #[cfg(feature = "debug")]
    fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String>;
    /// The writes since the last call.
    #[cfg(feature = "debug")]
    fn take_write_log(&mut self) -> Vec<write_log::Entry>;
    /// Writes a byte of the main CPU's RAM; `false` where there is none.
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool;
    /// The board has a sound CPU; without one nothing asks for its memory or registers.
    #[cfg(feature = "debug")]
    fn has_sound_cpu(&self) -> bool {
        true
    }
    /// A byte of the sound CPU's address space, without side effects.
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    fn audio_peek(&self, address: u64) -> u8;
    /// What the board keeps with the power off; `None` when it keeps nothing.
    fn nvram(&self) -> Option<Vec<u8>> {
        None
    }
    /// Puts that back; `false` when the length is wrong.
    fn set_nvram(&mut self, _bytes: &[u8]) -> bool {
        false
    }
    /// Sets the clock of a board that has one: seconds, minutes, hours, day of the week from 1 for Sunday, date, month
    /// and year of the century, in decimal digits.
    fn set_clock(&mut self, _time: [u8; 7]) {}
    fn clone_board(&self) -> Box<dyn Board>;
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot;
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot;
    /// The main CPU's instruction at `address`: its address, bytes and text.
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine;
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot>;
}

/// The write log of a board, whose own functions have the same names.
macro_rules! write_log_of {
    ($board:ty) => {
        #[cfg(feature = "debug")]
        fn log_chips(&self) -> &'static [&'static str] {
            <$board>::log_chips(self)
        }
        #[cfg(feature = "debug")]
        fn set_write_log(&mut self, wanted: &[String]) -> Result<(), String> {
            <$board>::set_write_log(self, wanted)
        }
        #[cfg(feature = "debug")]
        fn take_write_log(&mut self) -> Vec<write_log::Entry> {
            <$board>::take_write_log(self)
        }
    };
}

/// The board of `game` with its ROMs.
pub(crate) fn build(game: &Game, regions: &Regions) -> Result<Box<dyn Board>, String> {
    match game.board.as_str() {
        "capcom-1942" => Ok(Box::new(Capcom1942::new(regions)?)),
        "capcom-cps1" => Ok(Box::new(Cps1::new(&game.name, regions)?)),
        "capcom-cps2" => Ok(Box::new(Cps2::new(&game.name, regions)?)),
        "irem-m72" => Ok(Box::new(M72::new(&game.name, regions)?)),
        "cave-68000" => Ok(Box::new(Cave::new(&game.name, regions)?)),
        other => Err(format!(
            "{} needs the board \"{other}\", which this program does not have",
            game.name
        )),
    }
}

#[cfg(feature = "debug")]
fn z80_registers(cpu: &capcom_1942::Z80) -> RegisterSnapshot {
    let registers = cpu
        .registers()
        .into_iter()
        .map(|(name, value)| RegisterField {
            bank: "main".to_string(),
            name: name.to_string(),
            value,
            width_bits: match name {
                "I" | "R" | "IM" | "IFF1" | "IFF2" | "HALT" => 8,
                _ => 16,
            },
        })
        .collect();
    RegisterSnapshot {
        cpu_family: CpuFamily::Z80,
        registers,
        flags: Vec::new(),
    }
}

/// The Z80 instruction at `address`, from a CPU's memory as `peek` shows it.
#[cfg(feature = "debug")]
pub(crate) fn z80_instruction(peek: impl Fn(u64) -> u8, address: u64) -> DisassemblyLine {
    let pc = address as u16;
    let bytes: [u8; 4] = std::array::from_fn(|i| peek(u64::from(pc.wrapping_add(i as u16))));
    let (text, len) = z80::disassemble::disassemble_at(&bytes, pc);
    DisassemblyLine {
        address: u64::from(pc),
        bytes: bytes[..len].to_vec(),
        text,
    }
}

/// Sets a register of a 68000. `queue` holds the two words at `value`, which are already fetched when an instruction
/// starts there.
#[cfg(feature = "debug")]
fn m68000_set_register(
    c: &mut capcom_cps2::M68000,
    name: &str,
    value: u64,
    queue: [u16; 2],
) -> Result<(), String> {
    let name = name.trim().to_ascii_uppercase();
    let long =
        u32::try_from(value).map_err(|_| format!("value out of range for register {name}"))?;
    let number = |prefix: char| name.strip_prefix(prefix)?.parse::<usize>().ok();
    match (name.as_str(), number('D'), number('A')) {
        ("PC", ..) => {
            if long & 1 != 0 || long > 0xFF_FFFF {
                return Err(format!("the 68000 cannot run from ${long:X}"));
            }
            c.pc = long;
            c.set_prefetch(queue);
        }
        ("SR", ..) => c.set_sr(
            u16::try_from(long).map_err(|_| "value out of range for register SR".to_string())?,
        ),
        ("USP", ..) => c.usp = long,
        ("SSP", ..) => c.ssp = long,
        // A7 is the stack pointer of the mode the CPU is in
        ("A7", ..) if c.sr() & 0x2000 != 0 => c.ssp = long,
        ("A7", ..) => c.usp = long,
        (_, Some(n @ 0..8), _) => c.d[n] = long,
        (_, _, Some(n @ 0..7)) => c.a[n] = long,
        _ => return Err(format!("the 68000 has no register {name}")),
    }
    Ok(())
}

#[cfg(feature = "debug")]
fn m68000_registers(c: &capcom_cps2::M68000) -> RegisterSnapshot {
    const D: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
    const A: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6"];
    let field = |name: &str, value: u32, width_bits: u16| RegisterField {
        bank: "main".to_string(),
        name: name.to_string(),
        value: u64::from(value),
        width_bits,
    };
    let mut registers: Vec<RegisterField> =
        D.iter().zip(c.d).map(|(n, v)| field(n, v, 32)).collect();
    registers.extend(A.iter().zip(c.a).map(|(n, v)| field(n, v, 32)));
    registers.push(field("A7", c.a7(), 32));
    registers.push(field("PC", c.pc, 24));
    registers.push(field("SR", u32::from(c.sr()), 16));
    RegisterSnapshot {
        cpu_family: CpuFamily::M68k,
        registers,
        flags: Vec::new(),
    }
}

/// The 68000 instruction at `address`, from its memory as `peek` shows it.
#[cfg(feature = "debug")]
fn m68000_instruction(peek: impl Fn(u32) -> u8, address: u64) -> DisassemblyLine {
    let at = address & 0xFF_FFFF;
    let raw: [u8; 10] = std::array::from_fn(|i| peek((at as u32 + i as u32) & 0xFF_FFFF));
    let (text, len) = m68k::disassemble::disassemble(&raw, at as u32, m68k::Model::M68000);
    DisassemblyLine {
        address: at,
        bytes: raw[..len.clamp(2, 10)].to_vec(),
        text,
    }
}

#[cfg(feature = "debug")]
fn register_words(chip: &str, registers: &[u16]) -> ChipSnapshot {
    let bytes: Vec<u8> = registers.iter().flat_map(|w| w.to_be_bytes()).collect();
    ChipSnapshot::new(chip, Vec::new()).with_blob("registers", bytes)
}

#[cfg(feature = "debug")]
fn okim6295(chip: &capcom_cps1::Okim6295) -> ChipSnapshot {
    let names = ["playing", "start", "at", "nibbles", "step", "volume"];
    let mut dump = ChipSnapshot::new("okim6295", [("status", chip.status().into())]);
    for (n, voice) in chip.voices().into_iter().enumerate() {
        add_voice(&mut dump, n, names.into_iter().zip(voice));
    }
    dump
}

/// Adds the values of a voice to a sound chip's dump.
#[cfg(feature = "debug")]
fn add_voice(
    dump: &mut ChipSnapshot,
    n: usize,
    values: impl IntoIterator<Item = (&'static str, u32)>,
) {
    dump.fields
        .extend(values.into_iter().map(|(name, value)| NamedValue {
            key: format!("voice{n}_{name}"),
            value: DebugValue::U64(value.into()),
        }));
}

/// The coin switches of Capcom's early boards (fact A13).
const COINS_1942: &[(&str, u8)] = &[
    ("4c1c", 1),
    ("3c1c", 2),
    ("2c1c", 4),
    ("1c1c", 7),
    ("2c3c", 3),
    ("1c2c", 6),
    ("1c4c", 5),
    ("free", 0),
];

const INFO_1942: BoardInfo = BoardInfo {
    clock_hz: capcom_1942::MASTER_HZ,
    frame_rate: (
        capcom_1942::MASTER_HZ as u32,
        capcom_1942::FRAME_CLOCKS as u32,
    ),
    // a 4:3 monitor on its side, showing 224 x 256
    pixel_aspect: (6, 7),
    audio_rate: capcom_1942::RATE,
    audio_channels: 1,
    dips: &[
        ("coin_a", 0, 0x07, COINS_1942),
        ("cabinet", 0, 0x08, &[("upright", 0), ("cocktail", 0x08)]),
        (
            "bonus",
            0,
            0x30,
            &[
                ("20-80", 0x30),
                ("20-100", 0x20),
                ("30-80", 0x10),
                ("30-100", 0),
            ],
        ),
        (
            "lives",
            0,
            0xC0,
            &[("1", 0x80), ("2", 0x40), ("3", 0xC0), ("5", 0)],
        ),
        ("coin_b", 1, 0x07, COINS_1942),
        ("service", 1, 0x08, &[("off", 0x08), ("on", 0)]),
        ("flip", 1, 0x10, &[("off", 0x10), ("on", 0)]),
        (
            "difficulty",
            1,
            0x60,
            &[
                ("easy", 0x40),
                ("normal", 0x60),
                ("hard", 0x20),
                ("hardest", 0),
            ],
        ),
        ("screen_stop", 1, 0x80, &[("off", 0x80), ("on", 0)]),
    ],
    default_dips: [0xF7, 0xFF, 0, 0],
    main_bits: 16,
};

impl Board for Capcom1942 {
    write_log_of!(Capcom1942);
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &capcom_1942::LAYERS
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        Capcom1942::hide_layers(self, hidden);
    }
    fn info(&self) -> BoardInfo {
        INFO_1942
    }
    fn step(&mut self) -> (u32, bool) {
        Capcom1942::step(self)
    }
    fn set_dips(&mut self, banks: Banks) {
        Capcom1942::set_dips(self, banks[0], banks[1]);
    }
    fn set_key(&mut self, key: &str, down: bool) -> bool {
        Capcom1942::set_key(self, key, down)
    }
    fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        Capcom1942::render_rgb(self)
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        Capcom1942::drain_audio(self)
    }
    fn save_state(&self) -> Vec<u8> {
        Capcom1942::save_state(self)
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        Capcom1942::load_state(self, bytes)
    }
    fn pc(&self) -> u64 {
        u64::from(self.cpu.pc)
    }
    fn peek(&self, address: u64) -> u8 {
        Capcom1942::peek(self, address as u16)
    }
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        self.cpu.set_register(name, value)
    }
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool {
        u16::try_from(address).is_ok_and(|a| Capcom1942::poke(self, a, value))
    }
    fn audio_peek(&self, address: u64) -> u8 {
        Capcom1942::audio_peek(self, address as u16)
    }
    fn clone_board(&self) -> Box<dyn Board> {
        Box::new(self.clone())
    }
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot {
        z80_registers(&self.cpu)
    }
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot {
        z80_registers(&self.audio_cpu)
    }
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine {
        z80_instruction(|a| Board::peek(self, a), address)
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let (bus, sound) = (&self.bus, &self.sound);
        let mut chips = vec![
            ChipSnapshot::new(
                "video",
                [
                    ("scroll", bus.scroll.into()),
                    ("control", bus.control.into()),
                    ("palette_bank", bus.palette_bank.into()),
                    ("rom_bank", bus.rom_bank.into()),
                    ("line", self.line().into()),
                ],
            ),
            ChipSnapshot::new("latch", Vec::new()).with_blob("registers", sound.latches.to_vec()),
        ];
        chips.extend(["ay1", "ay2"].iter().zip(&sound.ay).map(|(id, ay)| {
            ChipSnapshot::new(id, [("selected", ay.selected_register().into())]).with_blob(
                "registers",
                (0..16).map(|r| ay.read_register(r)).collect::<Vec<_>>(),
            )
        }));
        chips
    }
}

/// The DIP switches of a CPS1 title.
fn cps1_dips(title: Title) -> &'static [Dip] {
    match title {
        Title::Willow => dips::WILLOW,
        Title::CounterAttack1941 => dips::COUNTER_ATTACK1941,
        Title::FinalFight => dips::FINAL_FIGHT,
        Title::StreetFighter2 => dips::STREET_FIGHTER2,
        Title::Forgotten => dips::FORGOTTEN,
        Title::ForgottenJapan => dips::FORGOTTEN_JAPAN,
        Title::Ghouls | Title::Daimakaimura => dips::GHOULS,
        Title::GhoulsUsa => dips::GHOULS_USA,
        Title::DaimakaimuraResale => dips::DAIMAKAIMURA_RESALE,
        Title::Strider => dips::STRIDER,
        Title::StriderUsa => dips::STRIDER_USA,
        Title::DynastyWars => dips::DYNASTY_WARS,
        Title::UnSquadron => dips::UN_SQUADRON,
        Title::Mercs => dips::MERCS,
        Title::MegaTwins => dips::MEGA_TWINS,
        Title::MagicSword => dips::MAGIC_SWORD,
        Title::CarrierAirWing => dips::CARRIER_AIR_WING,
        Title::Nemo => dips::NEMO,
        Title::ThreeWonders => dips::THREE_WONDERS,
        Title::KingOfDragons => dips::KING_OF_DRAGONS,
        Title::KingOfDragonsFirst => dips::KING_OF_DRAGONS_FIRST,
        Title::CaptainCommando => dips::CAPTAIN_COMMANDO,
        Title::KnightsOfTheRound => dips::KNIGHTS_OF_THE_ROUND,
        Title::Varth => dips::VARTH,
        Title::CapcomWorld2 => dips::CAPCOM_WORLD2,
        Title::QuizAndDragons => dips::QUIZ_AND_DRAGONS,
        Title::QuizAndDragonsJapan => dips::QUIZ_AND_DRAGONS_JAPAN,
        Title::QuizTonosama2 => dips::QUIZ_TONOSAMA2,
        Title::PnickiesJapan => dips::PNICKIES_JAPAN,
        Title::Gulunpa => dips::GULUNPA,
        Title::MegaMan => dips::MEGA_MAN,
        Title::RockmanJapan => dips::ROCKMAN_JAPAN,
        Title::Pokonyan => dips::POKONYAN,
        Title::Ganbare => dips::GANBARE,
        Title::Eeprom => dips::EEPROM,
        Title::NoSwitches => dips::NO_SWITCHES,
    }
}

impl Board for Cps1 {
    write_log_of!(Cps1);
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &capcom_cps1::LAYERS
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        Cps1::hide_layers(self, hidden);
    }
    fn info(&self) -> BoardInfo {
        let (audio_rate, audio_channels) = self.audio_format();
        let [a, b, c] = self.factory_dips();
        BoardInfo {
            clock_hz: self.clock_hz(),
            frame_rate: (self.clock_hz() as u32, self.frame_clocks() as u32),
            // a 4:3 monitor showing 384 x 224, or the same on its side
            pixel_aspect: if self.vertical() { (9, 7) } else { (7, 9) },
            audio_rate,
            audio_channels,
            dips: cps1_dips(self.title()),
            default_dips: [a, b, c, 0],
            main_bits: 24,
        }
    }
    fn step(&mut self) -> (u32, bool) {
        Cps1::step(self)
    }
    fn set_dips(&mut self, banks: Banks) {
        Cps1::set_dips(self, [banks[0], banks[1], banks[2]]);
        self.set_test_switch(banks[3] & 1 != 0);
    }
    fn set_key(&mut self, key: &str, down: bool) -> bool {
        Cps1::set_key(self, key, down)
    }
    fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        Cps1::render_rgb(self)
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        Cps1::drain_audio(self)
    }
    fn save_state(&self) -> Vec<u8> {
        Cps1::save_state(self)
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        Cps1::load_state(self, bytes)
    }
    fn pc(&self) -> u64 {
        u64::from(self.cpu.pc)
    }
    fn peek(&self, address: u64) -> u8 {
        Cps1::peek(self, address as u32)
    }
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        let word = [0, 2].map(|i| {
            let at = (value as u32).wrapping_add(i) & 0xFF_FFFF;
            u16::from_be_bytes([Cps1::peek(self, at), Cps1::peek(self, at | 1)])
        });
        m68000_set_register(&mut self.cpu, name, value, word)
    }
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool {
        u32::try_from(address).is_ok_and(|a| Cps1::poke(self, a, value))
    }
    fn audio_peek(&self, address: u64) -> u8 {
        Cps1::audio_peek(self, address as u16)
    }
    fn nvram(&self) -> Option<Vec<u8>> {
        Cps1::nvram(self)
    }
    fn set_nvram(&mut self, bytes: &[u8]) -> bool {
        Cps1::set_nvram(self, bytes)
    }
    fn set_clock(&mut self, time: [u8; 7]) {
        Cps1::set_clock(self, time);
    }
    fn clone_board(&self) -> Box<dyn Board> {
        Box::new(self.clone())
    }
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot {
        m68000_registers(&self.cpu)
    }
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot {
        z80_registers(&self.audio_cpu)
    }
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine {
        m68000_instruction(|a| Cps1::peek(self, a), address)
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let (a, b) = self.video_registers();
        let mut chips = vec![register_words("cps-a", a), register_words("cps-b", b)];
        match &self.sound {
            SoundSide::Fm(sound) => chips.extend([
                ChipSnapshot::new("ym2151", Vec::new())
                    .with_blob("registers", sound.ym.registers().to_vec()),
                okim6295(&sound.oki),
            ]),
            SoundSide::QSound(sound) => {
                chips.push(register_words("qsound", &sound.chip.registers()))
            }
        }
        if let Some(eeprom) = self.eeprom() {
            chips.push(register_words("eeprom", eeprom.cells()));
        }
        chips
    }
}

/// An EEPROM's words, low byte first.
fn eeprom_bytes(eeprom: &cave_68000::Eeprom93c46) -> Vec<u8> {
    eeprom
        .cells()
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

/// Puts such bytes back; `false` when there are too few or too many.
fn restore_eeprom(eeprom: &mut cave_68000::Eeprom93c46, bytes: &[u8]) -> bool {
    let (words, rest) = bytes.as_chunks::<2>();
    let cells: Vec<u16> = words.iter().map(|&w| u16::from_le_bytes(w)).collect();
    rest.is_empty() && eeprom.restore(&cells)
}

/// The CPS2 games keep their settings in the EEPROM, set in the test menu; the board has no DIP switches.
fn cps2_info(pixel_aspect: (u16, u16)) -> BoardInfo {
    BoardInfo {
        clock_hz: capcom_cps2::MASTER_HZ / capcom_cps2::CLOCK,
        // both are multiples of 8
        frame_rate: (
            (capcom_cps2::MASTER_HZ / 8) as u32,
            (capcom_cps2::FRAME / 8) as u32,
        ),
        pixel_aspect,
        audio_rate: capcom_cps2::RATE,
        audio_channels: 2,
        dips: &[("service", 0, 0x01, &[("off", 0), ("on", 1)])],
        default_dips: [0; 4],
        main_bits: 24,
    }
}

impl Board for Cps2 {
    write_log_of!(Cps2);
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &capcom_cps2::LAYERS
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        Cps2::hide_layers(self, hidden);
    }
    fn info(&self) -> BoardInfo {
        cps2_info(if self.cabinet().vertical {
            (9, 7)
        } else {
            (7, 9)
        })
    }
    fn step(&mut self) -> (u32, bool) {
        Cps2::step(self)
    }
    fn set_dips(&mut self, banks: Banks) {
        self.set_test_switch(banks[0] & 1 != 0);
    }
    fn set_key(&mut self, key: &str, down: bool) -> bool {
        Cps2::set_key(self, key, down)
    }
    fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        Cps2::render_rgb(self)
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        Cps2::drain_audio(self)
    }
    fn save_state(&self) -> Vec<u8> {
        Cps2::save_state(self)
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        Cps2::load_state(self, bytes)
    }
    fn pc(&self) -> u64 {
        u64::from(self.cpu.pc)
    }
    fn peek(&self, address: u64) -> u8 {
        Cps2::peek(self, address as u32)
    }
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        let word = [0, 2].map(|i| {
            let at = (value as u32).wrapping_add(i) & 0xFF_FFFF;
            u16::from_be_bytes([self.peek_program(at), self.peek_program(at | 1)])
        });
        m68000_set_register(&mut self.cpu, name, value, word)
    }
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool {
        u32::try_from(address).is_ok_and(|a| Cps2::poke(self, a, value))
    }
    fn audio_peek(&self, address: u64) -> u8 {
        Cps2::audio_peek(self, address as u16)
    }
    /// The EEPROM's words, low byte first.
    fn nvram(&self) -> Option<Vec<u8>> {
        Some(eeprom_bytes(self.eeprom()))
    }
    fn set_nvram(&mut self, bytes: &[u8]) -> bool {
        restore_eeprom(self.eeprom_mut(), bytes)
    }
    fn clone_board(&self) -> Box<dyn Board> {
        Box::new(self.clone())
    }
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot {
        m68000_registers(&self.cpu)
    }
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot {
        z80_registers(&self.audio_cpu)
    }
    /// The program is shown decrypted; memory reads show the ROM as data accesses see it.
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine {
        m68000_instruction(|a| self.peek_program(a), address)
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let (a, b, output) = self.video_registers();
        vec![
            register_words("cps-a", a),
            register_words("cps-b", b),
            register_words("objects", output),
            register_words("eeprom", self.eeprom().cells()),
            register_words("qsound", &self.sound.chip.registers()),
        ]
    }
}

/// Sets a register of a V30. The program counter is a physical address: it stays in the program segment when it can,
/// else the segment becomes the 64 KB block the address is in.
#[cfg(feature = "debug")]
fn v30_set_register(cpu: &mut irem_m72::V30, name: &str, value: u64) -> Result<(), String> {
    let name = name.trim().to_ascii_uppercase();
    if name == "PC" {
        let pc = u32::try_from(value)
            .ok()
            .filter(|&pc| pc <= 0xF_FFFF)
            .ok_or_else(|| format!("the V30 cannot run from ${value:X}"))?;
        cpu.ip = u16::try_from(pc.wrapping_sub(u32::from(cpu.s[1]) << 4)).unwrap_or_else(|_| {
            cpu.s[1] = (pc >> 16 << 12) as u16;
            pc as u16
        });
        cpu.halted = false;
        return Ok(());
    }
    let word =
        u16::try_from(value).map_err(|_| format!("value out of range for register {name}"))?;
    if let Some(n) = V30_REGISTERS.iter().position(|r| *r == name) {
        cpu.r[n] = word;
    } else if let Some(n) = V30_SEGMENTS.iter().position(|r| *r == name) {
        cpu.s[n] = word;
    } else if name == "IP" {
        cpu.ip = word;
    } else if name == "PSW" {
        cpu.set_psw(word);
    } else {
        return Err(format!("the V30 has no register {name}"));
    }
    Ok(())
}

#[cfg(feature = "debug")]
const V30_REGISTERS: [&str; 8] = ["AW", "CW", "DW", "BW", "SP", "BP", "IX", "IY"];
#[cfg(feature = "debug")]
const V30_SEGMENTS: [&str; 4] = ["DS1", "PS", "SS", "DS0"];

impl Board for M72 {
    write_log_of!(M72);
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &irem_m72::LAYERS
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        M72::hide_layers(self, hidden);
    }
    fn info(&self) -> BoardInfo {
        let [a, b] = self.title().factory_dips();
        BoardInfo {
            clock_hz: irem_m72::MAIN_HZ,
            frame_rate: (irem_m72::MAIN_HZ as u32, irem_m72::FRAME_CLOCKS as u32),
            // a 4:3 monitor showing 384 x 256, or the same on its side
            pixel_aspect: if self.vertical() { (9, 8) } else { (8, 9) },
            audio_rate: irem_m72::RATE,
            audio_channels: 1,
            dips: m72_dips::of(self.title()),
            default_dips: [a, b, 0, 0],
            main_bits: 20,
        }
    }
    fn step(&mut self) -> (u32, bool) {
        M72::step(self)
    }
    fn set_dips(&mut self, banks: Banks) {
        M72::set_dips(self, [banks[0], banks[1]]);
    }
    fn set_key(&mut self, key: &str, down: bool) -> bool {
        M72::set_key(self, key, down)
    }
    fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        M72::render_rgb(self)
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        M72::drain_audio(self)
    }
    fn save_state(&self) -> Vec<u8> {
        M72::save_state(self)
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        M72::load_state(self, bytes)
    }
    fn pc(&self) -> u64 {
        u64::from(self.cpu.pc())
    }
    fn peek(&self, address: u64) -> u8 {
        M72::peek(self, address as u32)
    }
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        v30_set_register(&mut self.cpu, name, value)
    }
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool {
        u32::try_from(address).is_ok_and(|a| M72::poke(self, a, value))
    }
    fn audio_peek(&self, address: u64) -> u8 {
        M72::audio_peek(self, address as u16)
    }
    fn clone_board(&self) -> Box<dyn Board> {
        Box::new(self.clone())
    }
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot {
        let field = |name: &str, value: u32, width_bits: u16| RegisterField {
            bank: "main".to_string(),
            name: name.to_string(),
            value: u64::from(value),
            width_bits,
        };
        let words = V30_REGISTERS.iter().zip(self.cpu.r);
        let words = words.chain(V30_SEGMENTS.iter().zip(self.cpu.s));
        let mut registers: Vec<RegisterField> = words
            .map(|(name, value)| field(name, u32::from(value), 16))
            .collect();
        registers.push(field("IP", u32::from(self.cpu.ip), 16));
        registers.push(field("PC", self.cpu.pc(), 20));
        registers.push(field("PSW", u32::from(self.cpu.psw()), 16));
        RegisterSnapshot {
            cpu_family: CpuFamily::Other("V30".to_string()),
            registers,
            flags: Vec::new(),
        }
    }
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot {
        z80_registers(&self.bus.sound.cpu)
    }
    /// The branch targets are offsets in the program segment, when the address is in it.
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine {
        let at = address as u32 & 0xF_FFFF;
        let raw = self.program_bytes(at);
        let ip = at.wrapping_sub(u32::from(self.cpu.s[1]) << 4);
        let (text, len) =
            v30::disassemble::disassemble(&raw, u16::try_from(ip).unwrap_or(at as u16));
        DisassemblyLine {
            address: u64::from(at),
            bytes: (0..len as u32).map(|i| M72::peek(self, at + i)).collect(),
            text,
        }
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let ym = self.bus.sound.ym().registers().to_vec();
        let mut chips = vec![
            register_words("video", &self.bus.video.registers()),
            ChipSnapshot::new("ym2151", Vec::new()).with_blob("registers", ym),
            ChipSnapshot::new("pic", self.bus.pic.registers()),
        ];
        if let Some(mcu) = self.bus.sound.mcu() {
            let shared: Vec<u8> = (0..0x1000).map(|at| mcu.shared(at)).collect();
            let ram: Vec<u8> = (0..0x80).filter_map(|at| mcu.cpu.peek(at)).collect();
            chips.push(
                ChipSnapshot::new("i8751", Vec::new())
                    .with_blob("ram", ram)
                    .with_blob("shared", shared),
            );
        }
        chips
    }
}

impl Board for Cave {
    write_log_of!(Cave);
    #[cfg(feature = "debug")]
    fn layers(&self) -> &'static [&'static str] {
        &cave_68000::LAYERS
    }
    #[cfg(feature = "debug")]
    fn hide_layers(&mut self, hidden: u32) {
        Cave::hide_layers(self, hidden);
    }
    fn info(&self) -> BoardInfo {
        let has_dips = self.cabinet().controls.has_dips();
        BoardInfo {
            clock_hz: cave_68000::CPU_HZ,
            frame_rate: (cave_68000::CPU_HZ as u32, cave_68000::FRAME as u32),
            pixel_aspect: self.pixel_aspect(),
            audio_rate: self.audio_rate(),
            audio_channels: 1,
            dips: if has_dips {
                cave_dips::THUNDER_HEROES
            } else {
                cave_dips::EEPROM
            },
            default_dips: [0xFB, 0xFF, 0, 0],
            main_bits: 24,
        }
    }
    fn step(&mut self) -> (u32, bool) {
        Cave::step(self)
    }
    fn set_dips(&mut self, banks: Banks) {
        Cave::set_dips(self, u16::from_le_bytes([banks[0], banks[1]]));
        self.set_test_switch(banks[2] & 1 != 0);
    }
    fn set_key(&mut self, key: &str, down: bool) -> bool {
        Cave::set_key(self, key, down)
    }
    fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        Cave::render_rgb(self)
    }
    fn drain_audio(&mut self) -> Vec<f32> {
        Cave::drain_audio(self)
    }
    fn save_state(&self) -> Vec<u8> {
        Cave::save_state(self)
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        Cave::load_state(self, bytes)
    }
    fn pc(&self) -> u64 {
        u64::from(self.cpu.pc)
    }
    fn peek(&self, address: u64) -> u8 {
        Cave::peek(self, address as u32)
    }
    #[cfg(feature = "debug")]
    fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        let word = [0, 2].map(|i| {
            let at = (value as u32).wrapping_add(i) & 0xFF_FFFF;
            u16::from_be_bytes([Cave::peek(self, at), Cave::peek(self, at | 1)])
        });
        m68000_set_register(&mut self.cpu, name, value, word)
    }
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool {
        u32::try_from(address).is_ok_and(|a| Cave::poke(self, a, value))
    }
    #[cfg(feature = "debug")]
    fn has_sound_cpu(&self) -> bool {
        Cave::has_sound_cpu(self)
    }
    fn audio_peek(&self, address: u64) -> u8 {
        Cave::audio_peek(self, address as u16).unwrap_or(0xFF)
    }
    fn nvram(&self) -> Option<Vec<u8>> {
        self.eeprom().map(eeprom_bytes)
    }
    fn set_nvram(&mut self, bytes: &[u8]) -> bool {
        self.eeprom_mut()
            .is_some_and(|eeprom| restore_eeprom(eeprom, bytes))
    }
    fn clone_board(&self) -> Box<dyn Board> {
        Box::new(self.clone())
    }
    #[cfg(feature = "debug")]
    fn main_registers(&self) -> RegisterSnapshot {
        m68000_registers(&self.cpu)
    }
    #[cfg(feature = "debug")]
    fn sound_registers(&self) -> RegisterSnapshot {
        match self.sound() {
            SoundView::Z80 { cpu, .. } => z80_registers(cpu),
            SoundView::Ymz(_) => RegisterSnapshot {
                cpu_family: CpuFamily::Z80,
                registers: Vec::new(),
                flags: Vec::new(),
            },
        }
    }
    #[cfg(feature = "debug")]
    fn main_instruction(&self, address: u64) -> DisassemblyLine {
        m68000_instruction(|a| Cave::peek(self, a), address)
    }
    #[cfg(feature = "debug")]
    fn chips(&self) -> Vec<ChipSnapshot> {
        let (sprites, layers) = self.video_registers();
        let mut chips = vec![register_words("sprites", sprites)];
        let names = ["layer0", "layer1", "layer2"].iter().zip(layers);
        chips.extend(names.map(|(name, registers)| register_words(name, registers)));
        if let Some(eeprom) = self.eeprom() {
            chips.push(register_words("eeprom", eeprom.cells()));
        }
        match self.sound() {
            SoundView::Ymz(chip) => {
                let mut dump =
                    ChipSnapshot::new("ymz280b", [("status", chip.peek_status().into())])
                        .with_blob("registers", chip.upper_registers().to_vec());
                for n in 0..ymz280b::VOICES {
                    add_voice(&mut dump, n, chip.voice(n));
                }
                chips.push(dump);
            }
            SoundView::Z80 {
                music: (name, status, registers),
                okis,
                bank,
                command,
                answers,
                ..
            } => {
                let wires = [
                    ("rom_bank", bank.into()),
                    ("command", command.into()),
                    ("answers", answers as u64),
                ];
                chips.push(ChipSnapshot::new("sound-io", wires));
                chips.push(
                    ChipSnapshot::new(name, [("status", status.into())])
                        .with_blob("registers", registers.to_vec()),
                );
                for (id, (chip, banks)) in ["okim6295", "okim6295-2"].iter().zip(okis) {
                    let mut dump = okim6295(chip).with_blob("banks", banks.to_vec());
                    dump.chip_id = id.to_string();
                    chips.push(dump);
                }
            }
        }
        chips
    }
}
