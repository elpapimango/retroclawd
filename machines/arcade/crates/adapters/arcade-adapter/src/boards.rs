//! What the adapter needs of a board, and the ones it has. Everything that differs between boards is here: DIP
//! switches, timing, picture shape, address spaces and what the debugger sees.

use std::collections::BTreeMap;

#[cfg(feature = "debug")]
use adapter_api::{ChipSnapshot, CpuFamily, DisassemblyLine, RegisterField, RegisterSnapshot};
use arcade_set::Game;
use capcom_1942::Capcom1942;
use capcom_cps1::{Cps1, Title};
use capcom_cps2::Cps2;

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
    fn info(&self) -> &'static BoardInfo;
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
    /// Writes a byte of the main CPU's RAM; `false` where there is none.
    #[cfg(feature = "debug")]
    fn poke(&mut self, address: u64, value: u8) -> bool;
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

/// The board of `game` with its ROMs.
pub(crate) fn build(game: &Game, regions: &Regions) -> Result<Box<dyn Board>, String> {
    match game.board.as_str() {
        "capcom-1942" => Ok(Box::new(Capcom1942::new(regions)?)),
        "capcom-cps1" => Ok(Box::new(Cps1::new(&game.name, regions)?)),
        "capcom-cps2" => Ok(Box::new(Cps2::new(&game.name, regions)?)),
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

static INFO_1942: BoardInfo = BoardInfo {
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
    fn info(&self) -> &'static BoardInfo {
        &INFO_1942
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
        ["ay1", "ay2"]
            .iter()
            .zip(&self.sound.ay)
            .map(|(id, ay)| {
                ChipSnapshot::new(id, Vec::new()).with_blob(
                    "registers",
                    (0..16).map(|r| ay.read_register(r)).collect::<Vec<_>>(),
                )
            })
            .collect()
    }
}

/// The coin switches of the CPS1 games (fact C6), for coin A; coin B has the same three bits higher up.
macro_rules! coins {
    ($shift:expr) => {
        &[
            ("4c1c", 1 << $shift),
            ("3c1c", 2 << $shift),
            ("2c1c", 3 << $shift),
            ("2c1c-continue", 0),
            ("1c1c", 7 << $shift),
            ("1c2c", 6 << $shift),
            ("1c3c", 5 << $shift),
            ("1c4c", 4 << $shift),
        ]
    };
}

static INFO_CPS1: BoardInfo = BoardInfo {
    clock_hz: capcom_cps1::MASTER_HZ,
    frame_rate: (
        capcom_cps1::MASTER_HZ as u32,
        capcom_cps1::FRAME_CLOCKS as u32,
    ),
    // a 4:3 monitor showing 384 x 224
    pixel_aspect: (7, 9),
    audio_rate: capcom_cps1::RATE,
    audio_channels: 1,
    // Willow's switches; every other CPS1 title has its own table
    dips: &[
        ("coin_a", 0, 0x07, coins!(0)),
        ("coin_b", 0, 0x38, coins!(3)),
        (
            "cabinet",
            0,
            0xC0,
            &[("upright", 0xC0), ("upright-2p", 0x80), ("cocktail", 0)],
        ),
        (
            "difficulty",
            1,
            0x07,
            &[
                ("1", 4),
                ("2", 5),
                ("3", 6),
                ("4", 7),
                ("5", 3),
                ("6", 2),
                ("7", 1),
                ("8", 0),
            ],
        ),
        (
            "nando_speed",
            1,
            0x18,
            &[
                ("slow", 0x10),
                ("normal", 0x18),
                ("fast", 0x08),
                ("very-fast", 0),
            ],
        ),
        ("magic_continue", 1, 0x80, &[("off", 0x80), ("on", 0)]),
        ("lives", 2, 0x03, &[("1", 2), ("2", 3), ("3", 1), ("4", 0)]),
        (
            "vitality",
            2,
            0x0C,
            &[("2", 0), ("3", 0x0C), ("4", 0x08), ("5", 0x04)],
        ),
        ("flip", 2, 0x10, &[("off", 0x10), ("on", 0)]),
        ("demo_sound", 2, 0x20, &[("off", 0), ("on", 0x20)]),
        ("continue", 2, 0x40, &[("no", 0), ("yes", 0x40)]),
        // "test" boots into the game's test menu
        ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
        // the test switch is not a DIP switch: it is its own input
        ("service", 3, 0x01, &[("off", 0), ("on", 1)]),
    ],
    default_dips: [0xFF, 0xFF, 0xFA, 0],
    main_bits: 24,
};

/// The switches most CPS1 titles share around their own: the coin slots first, then these after theirs.
macro_rules! cps1_dips {
    ($($own:expr),* $(,)?) => {
        &[
            ("coin_a", 0, 0x07, coins!(0)),
            ("coin_b", 0, 0x38, coins!(3)),
            ("two_coins_to_start", 0, 0x40, &[("off", 0x40), ("on", 0)]),
            $($own,)*
            ("free_play", 2, 0x04, &[("off", 0x04), ("on", 0)]),
            ("flip", 2, 0x10, &[("off", 0x10), ("on", 0)]),
            ("demo_sound", 2, 0x20, &[("off", 0x20), ("on", 0)]),
            ("continue", 2, 0x40, &[("no", 0x40), ("yes", 0)]),
            ("mode", 2, 0x80, &[("game", 0x80), ("test", 0)]),
            ("service", 3, 0x01, &[("off", 0), ("on", 1)]),
        ]
    };
}

/// Eight difficulty steps counting down from 7.
const EIGHT_STEPS: &[(&str, u8)] = &[
    ("1", 7),
    ("2", 6),
    ("3", 5),
    ("4", 4),
    ("5", 3),
    ("6", 2),
    ("7", 1),
    ("8", 0),
];

const fn cps1_info(
    clock_hz: u64,
    pixel_aspect: (u16, u16),
    dips: &'static [Dip],
    default_dips: Banks,
) -> BoardInfo {
    BoardInfo {
        clock_hz,
        // 262 lines of 64 us
        frame_rate: (
            clock_hz as u32,
            (clock_hz * 64 / 1_000_000 * capcom_cps1::LINES) as u32,
        ),
        pixel_aspect,
        audio_rate: capcom_cps1::RATE,
        audio_channels: 1,
        dips,
        default_dips,
        main_bits: 24,
    }
}

// the same monitor on its side, showing 224 x 384
static INFO_1941: BoardInfo = cps1_info(
    capcom_cps1::MASTER_HZ,
    (9, 7),
    cps1_dips![
        ("difficulty", 1, 0x07, EIGHT_STEPS),
        (
            "level_up",
            1,
            0x18,
            &[
                ("more-slowly", 0x18),
                ("slowly", 0x10),
                ("quickly", 0x08),
                ("more-quickly", 0),
            ],
        ),
        (
            "bullet_speed",
            1,
            0x60,
            &[
                ("very-slow", 0x60),
                ("slow", 0x40),
                ("fast", 0x20),
                ("very-fast", 0),
            ],
        ),
        ("vitality", 1, 0x80, &[("3", 0x80), ("4", 0)]),
    ],
    [0xFF, 0xFC, 0x9F, 0],
);

static INFO_FFIGHT: BoardInfo = cps1_info(
    capcom_cps1::MASTER_HZ,
    (7, 9),
    cps1_dips![
        ("difficulty_1", 1, 0x07, EIGHT_STEPS),
        (
            "difficulty_2",
            1,
            0x18,
            &[
                ("easy", 0x18),
                ("normal", 0x10),
                ("hard", 0x08),
                ("hardest", 0)
            ],
        ),
        (
            "bonus",
            1,
            0x60,
            &[
                ("100k", 0x60),
                ("200k", 0x40),
                ("100k-200k", 0x20),
                ("none", 0)
            ],
        ),
        ("lives", 2, 0x03, &[("1", 0), ("2", 3), ("3", 2), ("4", 1)]),
    ],
    [0xFF, 0xF4, 0x9F, 0],
);

/// Street Fighter II has one switch of its own, the difficulty.
const fn sf2_info(clock_hz: u64) -> BoardInfo {
    cps1_info(
        clock_hz,
        (7, 9),
        cps1_dips![("difficulty", 1, 0x07, EIGHT_STEPS)],
        [0xFF, 0xFC, 0x9F, 0],
    )
}

static INFO_SF2: BoardInfo = sf2_info(capcom_cps1::MASTER_HZ);
static INFO_SF2_12MHZ: BoardInfo = sf2_info(12_000_000);

impl Board for Cps1 {
    fn info(&self) -> &'static BoardInfo {
        match self.title() {
            Title::Willow => &INFO_CPS1,
            Title::CounterAttack1941 => &INFO_1941,
            Title::FinalFight => &INFO_FFIGHT,
            Title::StreetFighter2 if self.clock_hz() == capcom_cps1::MASTER_HZ => &INFO_SF2,
            Title::StreetFighter2 => &INFO_SF2_12MHZ,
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
        vec![
            register_words("cps-a", a),
            register_words("cps-b", b),
            ChipSnapshot::new("ym2151", Vec::new())
                .with_blob("registers", self.sound.ym.registers().to_vec()),
            ChipSnapshot::new("okim6295", Vec::new())
                .with_blob("status", vec![self.sound.oki.status()]),
        ]
    }
}

/// The CPS2 games keep their settings in the EEPROM, set in the test menu; the board has no DIP switches.
const fn cps2_info(pixel_aspect: (u16, u16)) -> BoardInfo {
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

static INFO_CPS2: BoardInfo = cps2_info((7, 9));
static INFO_CPS2_VERTICAL: BoardInfo = cps2_info((9, 7));

impl Board for Cps2 {
    fn info(&self) -> &'static BoardInfo {
        if self.cabinet().vertical {
            &INFO_CPS2_VERTICAL
        } else {
            &INFO_CPS2
        }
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
        let cells = self.eeprom().cells();
        Some(cells.iter().flat_map(|w| w.to_le_bytes()).collect())
    }
    fn set_nvram(&mut self, bytes: &[u8]) -> bool {
        let (words, rest) = bytes.as_chunks::<2>();
        let cells: Vec<u16> = words.iter().map(|&w| u16::from_le_bytes(w)).collect();
        rest.is_empty() && self.eeprom_mut().restore(&cells)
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
        ]
    }
}
