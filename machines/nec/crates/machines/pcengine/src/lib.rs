//! The NEC PC Engine / TurboGrafx-16 with a HuCard: the HuC6280 on a bus of 8 KB of RAM, the card, the
//! HuC6270 video controller, the HuC6260 colour encoder and the sound generator, plus the timer, the interrupt
//! registers and the joypad port that sit inside the CPU chip. Facts: `machines/nec/docs/hardware-facts.md`.
//!
//! Time is kept in master clocks (21.477272 MHz): the CPU takes 3 per cycle at high speed and 12 at low speed,
//! a scan line is 1365 of them (455 CPU cycles) and a frame 262 or 263 lines.
#![forbid(unsafe_code)]

use huc6260::Vce;
use huc6270::Vdc;
use huc6280::{Bus, Cpu, IRQ1, IRQ2, TIMER};
use huc6280_psg::Psg;
use pce_card::Card;

mod cd;
pub use cd::{CdUnit, SystemCard};
use serde::{Deserialize, Serialize};

pub const MASTER_HZ: u64 = 21_477_272;
pub const LINE_CLOCKS: u32 = 1365;
/// The nominal frame: 263 lines (the colour encoder's long frame, which every game seen sets).
pub const FRAME_LINES: u32 = 263;
pub const FRAME_CLOCKS: u32 = LINE_CLOCKS * FRAME_LINES;
pub const SAMPLE_RATE: u32 = huc6280_psg::SAMPLE_RATE;
/// The picture is always 512 dots wide: narrower modes are widened.
pub const CANVAS_W: usize = 512;
const CANVAS_H: usize = 243;
/// The first frame line in the picture window: 3 lines above the first active line of the usual vertical registers
/// (`VPR` $0F02: sync 2, start 15, first active line 2 + 15 + 2 = 19) (fact C3).
const WINDOW_FIRST_LINE: i32 = 16;
/// The line the machine starts on at power-on and reset: with the cleared registers the vertical blank is line 3 of a
/// 262-line frame, so the first one comes 259 lines after the start, as in the reference (fact C6).
const POWER_ON_LINE: u32 = 3;
/// Timer: one tick every 1024 high-speed CPU cycles.
const TIMER_CLOCKS: u32 = 3072;
/// A read of the timer counter falls this many CPU cycles after the start of its instruction (the last cycle of
/// `LDA abs`) (fact M11).
const TIMER_READ_CYCLES: u32 = 4;
/// For this many master clocks after an underflow the counter reads `$7F` before the reload value is in (fact M11).
const TIMER_UNDERFLOW_SHOWN: u32 = 3;
/// The backup unit's RAM: 2 KB at the start of bank `$F7` (fact M9).
/// How far before the start of the vertical blank a frame ends, in master clocks (fact M15): the reference takes a new pad
/// state this close before the blank (30 to at least 100 clocks give its timing, 300 and more do not), so a state set
/// between frames is there before the blank's flag and interrupt.
pub const FRAME_END_LEAD: u32 = 100;

/// The sound generator's level with the CD unit attached, of its level without (fact D22): 0.1088 against 0.1604 RMS of the
/// same tone in Beetle PCE Fast (0.1087 in Beetle PCE).
pub const CD_PSG_GAIN: f32 = 0.678;

pub const BRAM_SIZE: usize = 0x800;
const BRAM_BANK: u8 = 0xF7;

/// A backup RAM as the System Card's format leaves it empty: `HUBM`, the end of the RAM (`$8800` in the window the
/// card maps it to) and the first free byte (`$8010`) (fact M10).
#[must_use]
pub fn formatted_bram() -> Vec<u8> {
    let mut b = vec![0; BRAM_SIZE];
    b[..8].copy_from_slice(&[b'H', b'U', b'B', b'M', 0x00, 0x88, 0x10, 0x80]);
    b
}

/// Which console to be: the I/O port reports it to the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Console {
    PcEngine,
    TurboGrafx16,
}

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 4] = ["background", "sprites", "background2", "sprites2"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
pub const LOG_CHIPS: [&str; 4] = ["vdc", "vce", "psg", "timer"];
#[cfg(feature = "debug")]
const LOG_VDC: u8 = 0;
#[cfg(feature = "debug")]
const LOG_VCE: u8 = 1;
#[cfg(feature = "debug")]
const LOG_PSG: u8 = 2;
#[cfg(feature = "debug")]
const LOG_TIMER: u8 = 3;

#[derive(Clone, Serialize, Deserialize)]
struct Hw {
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::WriteLog,
    /// The line and the clock within it when the current instruction began, for the log.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    log_position: (u16, u32),
    ram: Vec<u8>,
    vdc: Vdc,
    vce: Vce,
    psg: Psg,
    timer_reload: u8,
    timer_counter: u8,
    timer_enabled: bool,
    timer_acc: u32,
    timer_irq: bool,
    /// The last tick was an underflow (fact M11).
    timer_underflowed: bool,
    /// The CPU's buffer for its own ports (`$0800-$17FF`): the last byte written or read there; the bits a register
    /// does not drive read from it (fact M12).
    io_buffer: u8,
    /// Master clocks from the start of the instruction running to its timer read (fact M11).
    #[serde(skip)]
    read_delay: u32,
    irq_disable: u8,
    /// The disable mask as it was before a write to `$1402` in the instruction running, and the mask the CPU's interrupt
    /// poll at the start of this instruction uses: a write in an instruction's last cycle is seen by the poll after the
    /// next instruction (fact M13).
    #[serde(skip)]
    mask_written: Option<u8>,
    #[serde(skip)]
    poll_mask: Option<u8>,
    /// CPU cycles the instruction running has waited for the video chips: one for every access to `$0000-$07FF` of the
    /// hardware page (fact M14).
    #[serde(skip)]
    video_waits: u32,
    io_sel: bool,
    io_clr: bool,
    io_counter: u8,
    /// A multitap is plugged in: the counter picks the pad. Without one the port reads the first pad always.
    multitap: bool,
    /// Buttons held per pad (bit set = pressed): I, II, Select, Run, Up, Right, Down, Left.
    pads: [u8; 5],
    console: Console,
    /// The backup unit (fact M9): plugged in, its RAM, and whether the RAM is unlocked.
    backup_unit: bool,
    bram: Vec<u8>,
    bram_unlocked: bool,
    /// A SuperGrafx: its second video controller and priority controller (`ram` is then 32 KB).
    sgx: Option<Box<Sgx>>,
    /// The CD-ROM² unit, with a System Card as the card (facts D1-D9). Saved apart from the rest (`SaveState::cd`), so
    /// that format 2 states, which have no CD unit, still read.
    #[serde(skip)]
    cd: Option<Box<CdUnit>>,
}

/// The SuperGrafx's additions (facts S1-S3): a second video controller and the video priority controller.
#[derive(Clone, Serialize, Deserialize)]
struct Sgx {
    vdc2: Vdc,
    /// `$0008`, `$0009`: four priority nibbles, one per window region.
    prio: [u8; 2],
    /// `$000A-$000B` and `$000C-$000D`: the two windows' widths (10 bits).
    win: [u16; 2],
    /// `$000E` bit 0: the ST0/ST1/ST2 instructions go to the second controller.
    st_vdc2: bool,
}

impl Sgx {
    fn new() -> Self {
        Self {
            vdc2: Vdc::new(),
            prio: [0; 2],
            win: [0; 2],
            st_vdc2: false,
        }
    }

    fn read(&self, port: u16) -> u8 {
        match port & 7 {
            0 => self.prio[0],
            1 => self.prio[1],
            2 => self.win[0] as u8,
            3 => (self.win[0] >> 8) as u8,
            4 => self.win[1] as u8,
            5 => (self.win[1] >> 8) as u8,
            6 => u8::from(self.st_vdc2),
            _ => 0xFF,
        }
    }

    fn write(&mut self, port: u16, v: u8) {
        let set_lo = |w: &mut u16| *w = (*w & 0x300) | u16::from(v);
        let set_hi = |w: &mut u16| *w = (*w & 0xFF) | (u16::from(v & 3) << 8);
        match port & 7 {
            0 => self.prio[0] = v,
            1 => self.prio[1] = v,
            2 => set_lo(&mut self.win[0]),
            3 => set_hi(&mut self.win[0]),
            4 => set_lo(&mut self.win[1]),
            5 => set_hi(&mut self.win[1]),
            6 => self.st_vdc2 = v & 1 != 0,
            _ => {}
        }
    }

    /// Combines the two controllers' lines dot by dot (facts S2, S3). A dot value is a palette index: 0 is
    /// transparent (the backdrop), `$100` and up a sprite.
    fn mix(&self, line1: &mut [u16], line2: &[u16]) {
        for (x, p) in line1.iter_mut().enumerate() {
            // inside a window when x < width - 64; the region picks one of the four nibbles
            let inside = |w: u16| (x as i32) < i32::from(w) - 64;
            let region =
                usize::from(!inside(self.win[0])) | (usize::from(!inside(self.win[1])) << 1);
            let nibble = (self.prio[region >> 1] >> ((region & 1) * 4)) & 0x0F;
            let a = if nibble & 1 != 0 { *p } else { 0 };
            let b = if nibble & 2 != 0 {
                line2.get(x).copied().unwrap_or(0)
            } else {
                0
            };
            let opaque = |v: u16| v & 0x0F != 0;
            let sprite = |v: u16| v >= 0x100;
            *p = match (nibble >> 2) & 3 {
                // the second controller's sprites in front of the first's background
                1 if opaque(b) && sprite(b) && !(opaque(a) && sprite(a)) => b,
                // the second controller's background in front of the first's sprites
                2 if opaque(a) && sprite(a) && opaque(b) && !sprite(b) => b,
                _ if opaque(a) => a,
                _ if opaque(b) => b,
                _ => 0,
            };
        }
    }
}

/// What the CPU sees on its bus: the card, plus everything in `Hw`.
struct SysBus<'a> {
    card: &'a mut Card,
    hw: &'a mut Hw,
}

impl Hw {
    #[cfg(feature = "debug")]
    fn log_write(&mut self, chip: u8, address: u32, value: u8) {
        let (line, cycle) = self.log_position;
        self.write_log
            .push(chip, line, Some(cycle), address, value.into());
    }

    fn irq_request(&self) -> u8 {
        let mut r = 0;
        if self.vdc.irq() || self.sgx.as_ref().is_some_and(|s| s.vdc2.irq()) {
            r |= IRQ1;
        }
        if self.timer_irq {
            r |= TIMER;
        }
        // the CD unit's interrupt is IRQ2 (fact D3)
        if self.cd.as_ref().is_some_and(|c| c.irq()) {
            r |= IRQ2;
        }
        r
    }

    fn io_read(&self) -> u8 {
        let index = if self.multitap {
            usize::from(self.io_counter)
        } else {
            0
        };
        let pad = self.pads.get(index).copied().unwrap_or(0);
        let nibble = if self.io_sel {
            // directions: up, right, down, left
            (pad >> 4) & 0x0F
        } else {
            pad & 0x0F
        };
        // bit 6 set on a PC Engine, clear on a TurboGrafx-16 (fact M5)
        let region = match self.console {
            Console::PcEngine => 0x40,
            Console::TurboGrafx16 => 0x00,
        };
        // bits 4-5 read set; bit 7 reads clear with the CD unit attached (facts M5, D8)
        let no_cd = if self.cd.is_some() { 0 } else { 0x80 };
        (!nibble & 0x0F) | 0x30 | region | no_cd
    }

    /// The RAM index of an address in banks `$F8-$FB`: one 8 KB repeated, or 32 KB on a SuperGrafx (fact S1).
    fn ram_index(&self, bank: u8, off: u16) -> usize {
        if self.sgx.is_some() {
            usize::from(bank - 0xF8) * 0x2000 + usize::from(off)
        } else {
            usize::from(off)
        }
    }

    fn hw_read(&mut self, offset: u16) -> u8 {
        if offset >> 10 <= 1 {
            self.video_waits += 1;
        }
        match offset >> 10 {
            // a SuperGrafx decodes A3-A4: first controller, priority controller, second controller (fact S1)
            0 if let Some(s) = &mut self.sgx => match (offset >> 3) & 3 {
                0 => self.vdc.read((offset & 3) as u8),
                1 => s.read(offset),
                2 => s.vdc2.read((offset & 3) as u8),
                _ => 0xFF,
            },
            0 => self.vdc.read((offset & 3) as u8),
            1 => self.vce.read((offset & 7) as u8),
            // the sound chip's registers are write-only: a read gives the buffer (fact M12)
            2 => self.io_buffer,
            3 => {
                let v = if offset & 1 == 0 {
                    (self.io_buffer & 0x80) | self.timer_read()
                } else {
                    (self.io_buffer & 0xFE) | u8::from(self.timer_enabled)
                };
                self.io_buffer = v;
                v
            }
            4 => {
                let v = self.io_read();
                self.io_buffer = v;
                v
            }
            5 => {
                let v = match offset & 3 {
                    2 => (self.io_buffer & 0xF8) | self.irq_disable,
                    3 => (self.io_buffer & 0xF8) | self.irq_request(),
                    _ => self.io_buffer,
                };
                self.io_buffer = v;
                v
            }
            6 => {
                // a read of `$1803` locks the backup RAM (fact M9); without the CD unit what the registers read is not
                // known here
                if self.backup_unit && self.bram_register(offset) == Some(3) {
                    self.bram_unlocked = false;
                }
                match &mut self.cd {
                    Some(cd) => cd.read(offset),
                    None => 0xFF,
                }
            }
            _ => 0xFF,
        }
    }

    fn hw_write(&mut self, offset: u16, v: u8) {
        #[cfg(feature = "debug")]
        if let Some(&chip) = [LOG_VDC, LOG_VCE, LOG_PSG, LOG_TIMER].get(usize::from(offset >> 10)) {
            self.log_write(chip, offset.into(), v);
        }
        if (2..=5).contains(&(offset >> 10)) {
            self.io_buffer = v;
        }
        if offset >> 10 <= 1 {
            self.video_waits += 1;
        }
        match offset >> 10 {
            0 if let Some(s) = &mut self.sgx => match (offset >> 3) & 3 {
                0 => self.vdc.write((offset & 3) as u8, v),
                1 => s.write(offset, v),
                2 => s.vdc2.write((offset & 3) as u8, v),
                _ => {}
            },
            0 => self.vdc.write((offset & 3) as u8, v),
            1 => self.vce.write((offset & 7) as u8, v),
            2 => self.psg.write((offset & 15) as u8, v),
            3 => {
                if offset & 1 == 0 {
                    self.timer_reload = v & 0x7F;
                } else {
                    let on = v & 1 != 0;
                    if on && !self.timer_enabled {
                        // the prescaler starts at this instruction's write cycle, `read_delay` in (fact M11); the clocks
                        // up to it are counted with the instruction, so the prescaler stands that far short of a tick
                        // and the counter one above the reload value, which that tick takes back before anything reads
                        if self.read_delay > 0 {
                            self.timer_counter = self.timer_reload + 1;
                            self.timer_acc = TIMER_CLOCKS - self.read_delay;
                        } else {
                            self.timer_counter = self.timer_reload;
                            self.timer_acc = 0;
                        }
                    }
                    self.timer_enabled = on;
                }
            }
            4 => {
                let sel = v & 1 != 0;
                let clr = v & 2 != 0;
                if clr {
                    self.io_counter = 0;
                } else if sel && !self.io_sel {
                    self.io_counter = self.io_counter.saturating_add(1);
                }
                self.io_sel = sel;
                self.io_clr = clr;
            }
            5 => match offset & 3 {
                2 => {
                    self.mask_written.get_or_insert(self.irq_disable);
                    self.irq_disable = v & 7;
                }
                3 => self.timer_irq = false,
                _ => {}
            },
            6 => {
                // a write of `$1807` with bit 7 set unlocks the backup RAM (fact M9)
                if self.backup_unit && self.bram_register(offset) == Some(7) && v & 0x80 != 0 {
                    self.bram_unlocked = true;
                }
                if let Some(cd) = &mut self.cd {
                    cd.write(offset, v);
                }
            }
            _ => {}
        }
    }

    /// The counter as a read sees it, at its cycle inside the instruction: a tick due before that cycle has happened,
    /// and just after an underflow the counter shows `$7F` (fact M11).
    fn timer_read(&self) -> u8 {
        if !self.timer_enabled {
            return self.timer_counter & 0x7F;
        }
        let t = self.timer_acc + self.read_delay;
        if t >= TIMER_CLOCKS {
            let since = t - TIMER_CLOCKS;
            return if self.timer_counter != 0 {
                self.timer_counter - 1
            } else if since < TIMER_UNDERFLOW_SHOWN {
                0x7F
            } else {
                self.timer_reload
            };
        }
        if self.timer_underflowed && t < TIMER_UNDERFLOW_SHOWN {
            return 0x7F;
        }
        self.timer_counter & 0x7F
    }

    /// The register of `$1800-$1BFF` an access reaches, for the backup RAM's lock (fact M9): through the CD unit's window
    /// (fact D21), or without it only `$1803` and `$1807` themselves (no mirroring is known for the backup unit alone).
    fn bram_register(&self, offset: u16) -> Option<u8> {
        if self.cd.is_some() {
            cd::CdUnit::register_at(offset)
        } else {
            match offset & 0x3FF {
                r @ (3 | 7) => Some(r as u8),
                _ => None,
            }
        }
    }

    /// The backup RAM byte at `off` of bank `$F7`, when the unit is there and unlocked (fact M9).
    fn bram_slot(&mut self, off: u16) -> Option<&mut u8> {
        if self.backup_unit && self.bram_unlocked {
            self.bram.get_mut(usize::from(off))
        } else {
            None
        }
    }
}

#[cfg(feature = "debug")]
thread_local! {
    /// The mapping registers as the instruction found them, to turn a bus address back into the program's.
    static PAGES: std::cell::Cell<[u8; 8]> = const { std::cell::Cell::new([0; 8]) };
}

impl Bus for SysBus<'_> {
    fn read(&mut self, addr: u32) -> u8 {
        #[cfg(feature = "debug")]
        for (page, bank) in PAGES.get().into_iter().enumerate() {
            // the debugger's addresses are the CPU's, before the mapping
            if u32::from(bank) == addr >> 13 {
                write_log::reads::note((page as u32) << 13 | addr & 0x1FFF, 1, 0xFFFF);
            }
        }
        let bank = (addr >> 13) as u8;
        let off = (addr & 0x1FFF) as u16;
        if let Some(ram) = self.hw.cd.as_mut().and_then(|c| c.ram(bank)) {
            return ram[usize::from(off)];
        }
        if let Some((card, port)) = self.hw.cd.as_mut().and_then(|c| c.arcade_port(bank)) {
            return card.read_data(port);
        }
        match bank {
            0x00..=0x7F => self.card.read(bank, off),
            BRAM_BANK => self.hw.bram_slot(off).map_or(0xFF, |b| *b),
            0xF8..=0xFB => self.hw.ram[self.hw.ram_index(bank, off)],
            0xFF => self.hw.hw_read(off),
            _ => 0xFF,
        }
    }

    fn write(&mut self, addr: u32, v: u8) {
        let bank = (addr >> 13) as u8;
        let off = (addr & 0x1FFF) as u16;
        if let Some(ram) = self.hw.cd.as_mut().and_then(|c| c.ram(bank)) {
            ram[usize::from(off)] = v;
            return;
        }
        if let Some((card, port)) = self.hw.cd.as_mut().and_then(|c| c.arcade_port(bank)) {
            return card.write_data(port, v);
        }
        match bank {
            0x00..=0x7F => self.card.write(bank, off, v),
            BRAM_BANK => {
                if let Some(b) = self.hw.bram_slot(off) {
                    *b = v;
                }
            }
            0xF8..=0xFB => {
                let i = self.hw.ram_index(bank, off);
                self.hw.ram[i] = v;
            }
            0xFF => self.hw.hw_write(off, v),
            _ => {}
        }
    }

    fn irq_lines(&self) -> u8 {
        let mask = self.hw.poll_mask.unwrap_or(self.hw.irq_disable);
        self.hw.irq_request() & !mask & (IRQ1 | TIMER | IRQ2)
    }

    fn st(&mut self, port: u8, v: u8) {
        #[cfg(feature = "debug")]
        self.hw.log_write(LOG_VDC, port.into(), v);
        match &mut self.hw.sgx {
            Some(s) if s.st_vdc2 => s.vdc2.write(port, v),
            _ => self.hw.vdc.write(port, v),
        }
    }
}

/// The save state's magic and format: 2 since the backup unit.
const STATE_MAGIC: &[u8] = b"RCPC\x05";
/// Format 4: without the Arcade Card and the rest of `cd::CdExtra`.
const STATE_MAGIC_V4: &[u8] = b"RCPC\x04";
/// Format 3: the same state without the video controllers' own frames (fact V19), rebuilt from the registers on load.
const STATE_MAGIC_V3: &[u8] = b"RCPC\x03";
const STATE_MAGIC_V2: &[u8] = b"RCPC\x02";

/// Format 2: the HuCard console before the CD unit.
#[derive(Serialize, Deserialize)]
struct SaveStateV2 {
    cpu: Cpu,
    hw: Hw,
    line: u32,
    line_clock: u32,
    block: u8,
    card_len: usize,
}

/// Format 3: format 2's fields, then the CD unit with the identity of its disc and of the card (the System Card).
#[derive(Serialize, Deserialize)]
struct SaveState {
    cpu: Cpu,
    hw: Hw,
    line: u32,
    line_clock: u32,
    block: u8,
    card_len: usize,
    cd: Option<CdUnit>,
    disc_id: Option<u64>,
    card_hash: u64,
}

/// FNV-1a over bytes: an identity for a card or a disc's table of contents in a save state.
fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[derive(Clone)]
pub struct PcEngine {
    pub cpu: Cpu,
    card: Card,
    /// The card's identity for save states.
    card_hash: u64,
    hw: Hw,
    line: u32,
    line_clock: u32,
    canvas: Vec<u8>,
    line_buf: Vec<u16>,
    /// A frame end (`FRAME_END_LEAD` before the blank, fact M15) was passed since the last `take_frame_end`.
    frame_end: bool,
}

impl PcEngine {
    /// The parts of `LAYERS` this machine has.
    #[cfg(feature = "debug")]
    pub fn layers(&self) -> &'static [&'static str] {
        &LAYERS[..if self.hw.sgx.is_some() { 4 } else { 2 }]
    }

    /// Keeps these layers out of the picture, a bit each in the order of `LAYERS`; the program does not notice.
    #[cfg(feature = "debug")]
    pub fn hide_layers(&mut self, hidden: u32) {
        self.hw.vdc.hidden_layers = hidden & 3;
        if let Some(sgx) = &mut self.hw.sgx {
            sgx.vdc2.hidden_layers = hidden >> 2;
        }
    }

    #[cfg(feature = "debug")]
    pub fn write_log_mut(&mut self) -> &mut write_log::WriteLog {
        &mut self.hw.write_log
    }

    /// The chips for the debugger's dumps.
    #[allow(clippy::type_complexity)] // name, fields, raw registers
    pub fn chip_dumps(&self) -> [(&'static str, Vec<(&'static str, u64)>, Vec<u8>); 4] {
        let hw = &self.hw;
        let (vdc, vdc_registers) = hw.vdc.debug_dump();
        [
            ("vdc", vdc, vdc_registers),
            ("vce", hw.vce.debug_fields(), Vec::new()),
            ("psg", hw.psg.debug_fields(), Vec::new()),
            (
                "timer",
                vec![
                    ("reload", hw.timer_reload.into()),
                    ("counter", hw.timer_counter.into()),
                    ("enabled", hw.timer_enabled.into()),
                    ("irq", hw.timer_irq.into()),
                ],
                Vec::new(),
            ),
        ]
    }

    /// Builds a console around a HuCard image.
    pub fn from_card(bytes: Vec<u8>, console: Console) -> Result<Self, String> {
        let card_hash = fnv(bytes.iter().copied());
        let card = Card::from_bytes(bytes).map_err(|e| e.to_string())?;
        let mut e = Self {
            cpu: Cpu::new(),
            card,
            card_hash,
            hw: Hw {
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
                #[cfg(feature = "debug")]
                log_position: (0, 0),
                ram: vec![0; 0x2000],
                vdc: Vdc::new(),
                vce: Vce::new(),
                psg: Psg::new(),
                timer_reload: 0,
                timer_counter: 0x7F,
                timer_enabled: false,
                timer_acc: 0,
                timer_irq: false,
                timer_underflowed: false,
                io_buffer: 0,
                read_delay: 0,
                irq_disable: 0,
                mask_written: None,
                poll_mask: None,
                video_waits: 0,
                io_sel: false,
                io_clr: false,
                io_counter: 0,
                multitap: false,
                pads: [0; 5],
                console,
                backup_unit: true,
                bram: formatted_bram(),
                bram_unlocked: false,
                sgx: None,
                cd: None,
            },
            line: POWER_ON_LINE,
            line_clock: 0,
            canvas: vec![0; CANVAS_W * CANVAS_H * 3],
            line_buf: Vec::new(),
            frame_end: false,
        };
        e.reset();
        Ok(e)
    }

    /// Builds a console with the CD-ROM² unit: `syscard` is the System Card (the HuCard in the slot) and `disc` the disc
    /// in the drive. The unit has its own backup RAM, as the backup unit does (fact D1).
    pub fn from_cd(
        syscard: Vec<u8>,
        disc: disc::Disc,
        console: Console,
        card: SystemCard,
    ) -> Result<Self, String> {
        let mut e = Self::from_card(syscard, console)?;
        e.hw.cd = Some(Box::new(CdUnit::new(disc, card)));
        e.hw.backup_unit = true;
        Ok(e)
    }

    /// The CD unit, when there is one.
    #[must_use]
    pub fn cd(&self) -> Option<&CdUnit> {
        self.hw.cd.as_deref()
    }

    /// The CD unit, to change (debugging aids such as its access log).
    pub fn cd_mut(&mut self) -> Option<&mut CdUnit> {
        self.hw.cd.as_deref_mut()
    }

    /// Why the machine stopped: an access no hardware fact covers. The host stops running it.
    #[must_use]
    pub fn stopped(&self) -> Option<&str> {
        self.hw.cd.as_ref().and_then(|c| c.stop.as_deref())
    }

    /// Plugs in (or removes) a multitap so pads 2-5 can be read.
    pub fn set_multitap(&mut self, on: bool) {
        self.hw.multitap = on;
    }

    /// Makes the console a SuperGrafx (or a plain PC Engine again): the second video controller, the priority
    /// controller and 32 KB of RAM (fact S1). Done before running; it starts the RAM afresh.
    pub fn set_supergrafx(&mut self, on: bool) {
        if on {
            self.hw.sgx = Some(Box::new(Sgx::new()));
            self.hw.ram = vec![0; 0x8000];
            self.resync_video();
        } else {
            self.hw.sgx = None;
            self.hw.ram = vec![0; 0x2000];
        }
    }

    /// Whether the console is a SuperGrafx.
    #[must_use]
    pub fn is_supergrafx(&self) -> bool {
        self.hw.sgx.is_some()
    }

    /// Plugs in the backup unit with this RAM (`BRAM_SIZE` bytes), or removes it (`None`).
    pub fn set_backup_ram(&mut self, bram: Option<Vec<u8>>) -> Result<(), String> {
        match bram {
            Some(b) if b.len() != BRAM_SIZE => Err(format!(
                "the backup RAM is {BRAM_SIZE} bytes, not {}",
                b.len()
            )),
            Some(b) => {
                self.hw.backup_unit = true;
                self.hw.bram = b;
                Ok(())
            }
            None => {
                self.hw.backup_unit = false;
                self.hw.bram = formatted_bram();
                Ok(())
            }
        }
    }

    /// The backup unit's RAM, when one is plugged in.
    #[must_use]
    pub fn backup_ram(&self) -> Option<&[u8]> {
        self.hw.backup_unit.then_some(&self.hw.bram[..])
    }

    pub fn reset(&mut self) {
        let mut bus = SysBus {
            card: &mut self.card,
            hw: &mut self.hw,
        };
        self.cpu = Cpu::new();
        self.cpu.reset(&mut bus);
        self.line = POWER_ON_LINE;
        self.line_clock = 0;
        self.resync_video();
    }

    /// Puts the video controllers' own frames at the encoder's line (fact V19): after power-on, a reset or a loaded state.
    fn resync_video(&mut self) {
        let line = self.line as u16;
        self.hw.vdc.resync(line);
        if let Some(s) = &mut self.hw.sgx {
            s.vdc2.resync(line);
        }
    }

    /// Runs one instruction (or interrupt entry); returns the master clocks it took.
    pub fn step(&mut self) -> u32 {
        #[cfg(feature = "debug")]
        {
            self.hw.log_position = (self.line as u16, self.line_clock);
        }
        self.hw.read_delay = TIMER_READ_CYCLES * if self.cpu.fast { 3 } else { 12 };
        // a mask written by the last instruction reaches the interrupt poll one instruction later (fact M13)
        self.hw.poll_mask = self.hw.mask_written.take();
        let mut bus = SysBus {
            card: &mut self.card,
            hw: &mut self.hw,
        };
        #[cfg(feature = "debug")]
        PAGES.set(self.cpu.mpr);
        let cycles = self.cpu.step(&mut bus) + std::mem::take(&mut self.hw.video_waits);
        let master = cycles * if self.cpu.fast { 3 } else { 12 };
        self.advance(master);
        master
    }

    fn advance(&mut self, master: u32) {
        let hw = &mut self.hw;
        hw.psg.run(u64::from(master));
        if let Some(cd) = &mut hw.cd {
            cd.run(master);
        }
        if hw.timer_enabled {
            hw.timer_acc += master;
            while hw.timer_acc >= TIMER_CLOCKS {
                hw.timer_acc -= TIMER_CLOCKS;
                hw.timer_underflowed = hw.timer_counter == 0;
                if hw.timer_counter == 0 {
                    hw.timer_counter = hw.timer_reload;
                    hw.timer_irq = true;
                } else {
                    hw.timer_counter -= 1;
                }
            }
        }
        // the lines, noting a frame end: `FRAME_END_LEAD` before a line whose start raises the blank (fact M15)
        let end_at = LINE_CLOCKS - FRAME_END_LEAD;
        let mut left = master;
        while left > 0 {
            let step = left.min(LINE_CLOCKS - self.line_clock);
            if self.line_clock < end_at
                && self.line_clock + step >= end_at
                && self
                    .hw
                    .vdc
                    .blank_at_next_start(self.line as u16, self.hw.vce.lines())
            {
                self.frame_end = true;
            }
            self.line_clock += step;
            left -= step;
            if self.line_clock >= LINE_CLOCKS {
                self.line_clock -= LINE_CLOCKS;
                self.next_line();
            }
        }
    }

    /// Whether a frame end was passed since the last call (fact M15); the host ends its frame there.
    pub fn take_frame_end(&mut self) -> bool {
        std::mem::take(&mut self.frame_end)
    }

    /// One instruction, and whether a frame end was passed in it (fact M15).
    pub fn step_frame(&mut self) -> (u32, bool) {
        let clocks = self.step();
        (clocks, self.take_frame_end())
    }

    fn next_line(&mut self) {
        let lines = u32::from(self.hw.vdc.frame_lines());
        let line = self.line;
        let mut buf = std::mem::take(&mut self.line_buf);
        let vce_lines = self.hw.vce.lines();
        self.hw.vdc.set_min_lines(vce_lines);
        let drew = self.hw.vdc.start_line(line as u16, &mut buf).is_some();
        if let Some(s) = &mut self.hw.sgx {
            // both controllers run from the same timing; the second one's line is laid under or over the first's
            s.vdc2.set_min_lines(vce_lines);
            let mut buf2 = Vec::new();
            s.vdc2.start_line(line as u16, &mut buf2);
            if drew {
                s.mix(&mut buf, &buf2);
            }
        }
        // the picture window is a fixed stretch of the frame's lines (fact C3): it starts 3 lines above where the usual
        // vertical registers (`VPR` $0F02) put the first active line, wherever a game puts its picture; the lines
        // outside the picture show the border colour
        let out_row = line as i32 - WINDOW_FIRST_LINE;
        if (0..CANVAS_H as i32).contains(&out_row) {
            let base = out_row as usize * CANVAS_W * 3;
            if drew {
                // the window is the dot clock's nominal width; a narrower picture sits in its middle with the border on
                // both sides, a wider one starts at the left edge and is cropped on the right (fact C5)
                let nominal: usize = match self.hw.vce.dot_clock() {
                    0 => 256,
                    1 => 352,
                    _ => 512,
                };
                let width = buf.len();
                let left = nominal.saturating_sub(width) / 2;
                let border = self.hw.vce.rgb(0x100);
                for x in 0..CANVAS_W {
                    let dot = x * nominal / CANVAS_W;
                    let rgb = match dot.checked_sub(left) {
                        Some(i) if i < width => self.hw.vce.rgb(buf[i]),
                        _ => border,
                    };
                    self.canvas[base + x * 3..base + x * 3 + 3].copy_from_slice(&rgb);
                }
            } else {
                // outside the picture the border shows palette entry $100
                let border = self.hw.vce.rgb(0x100);
                for x in 0..CANVAS_W {
                    self.canvas[base + x * 3..base + x * 3 + 3].copy_from_slice(&border);
                }
            }
        }
        self.line_buf = buf;
        self.line += 1;
        if self.line >= lines {
            self.line = 0;
        }
    }

    /// The picture: 512 dots wide and 243 lines, the window the reference emulators show (3 lines above the first
    /// active line and 240 below it; a taller display is cropped).
    #[must_use]
    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        (CANVAS_W as u32, CANVAS_H as u32, self.canvas.clone())
    }

    pub fn drain_audio(&mut self) -> Vec<f32> {
        let (mut out, cd) = self.drain_audio_parts();
        // the CD audio counts its samples as the sound generator does, so the two are as long
        for (o, c) in out.iter_mut().zip(cd) {
            *o += c;
        }
        out
    }

    /// The sound generator's samples and the CD unit's (CD audio and ADPCM; empty without the unit) since the last call,
    /// apart (for measuring).
    pub fn drain_audio_parts(&mut self) -> (Vec<f32>, Vec<f32>) {
        let mut psg = self.hw.psg.drain();
        let cd = match &mut self.hw.cd {
            Some(c) => {
                // the CD unit's mix carries the sound generator at a lower level (fact D22)
                for v in &mut psg {
                    *v *= CD_PSG_GAIN;
                }
                c.drain_audio()
            }
            None => Vec::new(),
        };
        (psg, cd)
    }

    /// Sets a pad button by key name; false for an unknown name.
    pub fn set_key(&mut self, key: &str, pressed: bool) -> bool {
        let (pad, bit) = match key {
            "Joy1B1" | "Joy1I" => (0, 0x01),
            "Joy1B2" | "Joy1II" => (0, 0x02),
            "Joy1Select" => (0, 0x04),
            "Joy1Run" | "Start1" => (0, 0x08),
            "Joy1Up" => (0, 0x10),
            "Joy1Right" => (0, 0x20),
            "Joy1Down" => (0, 0x40),
            "Joy1Left" => (0, 0x80),
            "Joy2B1" | "Joy2I" => (1, 0x01),
            "Joy2B2" | "Joy2II" => (1, 0x02),
            "Joy2Select" => (1, 0x04),
            "Joy2Run" | "Start2" => (1, 0x08),
            "Joy2Up" => (1, 0x10),
            "Joy2Right" => (1, 0x20),
            "Joy2Down" => (1, 0x40),
            "Joy2Left" => (1, 0x80),
            _ => return false,
        };
        if pressed {
            self.hw.pads[pad] |= bit;
        } else {
            self.hw.pads[pad] &= !bit;
        }
        true
    }

    /// A read with no side effects for debuggers: a physical address.
    #[must_use]
    pub fn peek(&self, addr: u32) -> u8 {
        let bank = (addr >> 13) as u8;
        let off = (addr & 0x1FFF) as u16;
        match bank {
            0x00..=0x7F => self.card.read(bank, off),
            BRAM_BANK if self.hw.backup_unit => {
                self.hw.bram.get(usize::from(off)).copied().unwrap_or(0xFF)
            }
            0xF8..=0xFB => self.hw.ram[self.hw.ram_index(bank, off)],
            _ => 0xFF,
        }
    }

    /// A read of a logical (CPU) address through the mapping registers.
    #[must_use]
    pub fn peek_logical(&self, addr: u16) -> u8 {
        self.peek(self.cpu.physical(addr))
    }

    /// Master clocks to the next start of the vertical blank, where the reference ends a frame: a new pad state set at
    /// that point reaches a blank-time pad read in the same blank (the System Card's). The host spends frames of this length,
    /// so its frames end where the reference's do and keep doing so after an instruction runs past the end.
    #[must_use]
    pub fn clocks_to_blank(&self) -> u32 {
        // `line` is the next line to start; the blank starts with a line's start (fact V19)
        let ahead = self
            .hw
            .vdc
            .lines_to_blank(self.line as u16, self.hw.vce.lines());
        ahead * LINE_CLOCKS + (LINE_CLOCKS - self.line_clock)
    }

    /// Master clocks to where the frame now running ends: `FRAME_END_LEAD` before the start of the vertical blank, so a pad
    /// state set between frames is there before the blank's flag and interrupt (fact M15). Asked at a frame's start it is
    /// the whole frame (less what the last instruction ran past).
    #[must_use]
    pub fn clocks_to_frame_end(&self) -> u32 {
        let lead = FRAME_END_LEAD;
        let c = self.clocks_to_blank();
        if c > lead {
            c - lead
        } else {
            c + self.frame_clocks() - lead
        }
    }

    /// Master clocks of the frame now running: the video controller's lines (the colour encoder's 262 or 263, facts V16,
    /// V17) of 1365 clocks. The host spends a frame of this length, so its frames stay those of the picture.
    #[must_use]
    pub fn frame_clocks(&self) -> u32 {
        u32::from(self.hw.vdc.frame_lines()) * LINE_CLOCKS
    }

    #[must_use]
    pub fn vdc(&self) -> &Vdc {
        &self.hw.vdc
    }

    #[must_use]
    pub fn vce(&self) -> &Vce {
        &self.hw.vce
    }

    /// The timer's reload value and whether it runs (for debuggers).
    #[must_use]
    pub fn timer(&self) -> (u8, bool) {
        (self.hw.timer_reload, self.hw.timer_enabled)
    }

    /// The interrupt disable mask and whether the timer request is pending (for debuggers).
    #[must_use]
    pub fn irq_state(&self) -> (u8, bool, u8) {
        (
            self.hw.irq_disable,
            self.hw.timer_irq,
            self.hw.timer_counter,
        )
    }

    /// The scan line the beam is on.
    #[must_use]
    pub fn line(&self) -> u32 {
        self.line
    }

    pub fn save_state(&self) -> Vec<u8> {
        let state = SaveState {
            cpu: self.cpu,
            hw: Hw {
                #[cfg(feature = "debug")]
                write_log: write_log::WriteLog::default(),
                #[cfg(feature = "debug")]
                log_position: (0, 0),
                ram: self.hw.ram.clone(),
                vdc: self.hw.vdc.clone(),
                vce: self.hw.vce.clone(),
                psg: self.hw.psg.clone(),
                timer_reload: self.hw.timer_reload,
                timer_counter: self.hw.timer_counter,
                timer_enabled: self.hw.timer_enabled,
                timer_acc: self.hw.timer_acc,
                timer_irq: self.hw.timer_irq,
                timer_underflowed: self.hw.timer_underflowed,
                io_buffer: self.hw.io_buffer,
                read_delay: 0,
                irq_disable: self.hw.irq_disable,
                mask_written: None,
                poll_mask: None,
                video_waits: 0,
                io_sel: self.hw.io_sel,
                io_clr: self.hw.io_clr,
                io_counter: self.hw.io_counter,
                multitap: self.hw.multitap,
                pads: self.hw.pads,
                console: self.hw.console,
                backup_unit: self.hw.backup_unit,
                bram: self.hw.bram.clone(),
                bram_unlocked: self.hw.bram_unlocked,
                sgx: self.hw.sgx.clone(),
                cd: None,
            },
            line: self.line,
            line_clock: self.line_clock,
            block: self.card.block(),
            card_len: self.card.len(),
            cd: self.hw.cd.as_ref().map(|c| c.snapshot()),
            disc_id: self.hw.cd.as_ref().and_then(|c| c.disc_id()),
            card_hash: self.card_hash,
        };
        let mut out = STATE_MAGIC.to_vec();
        out.extend(
            bincode::serde::encode_to_vec(&state, bincode::config::standard())
                .expect("state encodes"),
        );
        // format 4: the video controllers' own frames follow (fact V19)
        let timing = (
            self.hw.vdc.timing(),
            self.hw.sgx.as_ref().map(|s| s.vdc2.timing()),
        );
        out.extend(
            bincode::serde::encode_to_vec(timing, bincode::config::standard())
                .expect("timing encodes"),
        );
        // format 5: what the CD unit gained since
        out.extend(
            bincode::serde::encode_to_vec(
                self.hw.cd.as_ref().map(|c| c.extra()),
                bincode::config::standard(),
            )
            .expect("the CD unit's extras encode"),
        );
        out
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.starts_with(b"RCPC\x01") {
            return Err(
                "the save state was made before the backup unit (format 1) and cannot be read"
                    .to_string(),
            );
        }
        let config = bincode::config::standard();
        // format 4 carries the video controllers' own frames after the state; older formats rebuild them (fact V19)
        let mut extra: Option<cd::CdExtra> = None;
        let mut timing: Option<(huc6270::VdcTiming, Option<huc6270::VdcTiming>)> = None;
        let state = if let Some(body) = bytes.strip_prefix(STATE_MAGIC_V2) {
            let (v2, _): (SaveStateV2, usize) = bincode::serde::decode_from_slice(body, config)
                .map_err(|e| format!("corrupt save state: {e}"))?;
            SaveState {
                cpu: v2.cpu,
                hw: v2.hw,
                line: v2.line,
                line_clock: v2.line_clock,
                block: v2.block,
                card_len: v2.card_len,
                cd: None,
                disc_id: None,
                card_hash: self.card_hash,
            }
        } else if let Some(body) = bytes.strip_prefix(STATE_MAGIC_V3) {
            bincode::serde::decode_from_slice::<SaveState, _>(body, config)
                .map_err(|e| format!("corrupt save state: {e}"))?
                .0
        } else {
            let v4 = bytes.strip_prefix(STATE_MAGIC_V4);
            let body = v4
                .or_else(|| bytes.strip_prefix(STATE_MAGIC))
                .ok_or_else(|| "not a PC Engine save state".to_string())?;
            let (state, used) = bincode::serde::decode_from_slice::<SaveState, _>(body, config)
                .map_err(|e| format!("corrupt save state: {e}"))?;
            let (t, more) = bincode::serde::decode_from_slice(&body[used..], config)
                .map_err(|e| format!("corrupt save state: {e}"))?;
            timing = Some(t);
            if v4.is_none() {
                extra = bincode::serde::decode_from_slice(&body[used + more..], config)
                    .map_err(|e| format!("corrupt save state: {e}"))?
                    .0;
            }
            state
        };
        if let Some((a, b)) = &timing {
            a.validate()?;
            if let Some(b) = b {
                b.validate()?;
            }
        }
        if state.card_len != self.card.len() || state.card_hash != self.card_hash {
            return Err(if self.hw.cd.is_some() {
                "the save state is for a different System Card".to_string()
            } else {
                "the save state is for a different card".to_string()
            });
        }
        if state.hw.sgx.is_some() != self.hw.sgx.is_some() {
            return Err(
                "the save state is for the other console (PC Engine / SuperGrafx)".to_string(),
            );
        }
        if state.cd.is_some() != self.hw.cd.is_some() {
            return Err("the save state is for the other console (HuCard / CD-ROM²)".to_string());
        }
        if let Some(cd) = &state.cd {
            if state.disc_id != self.hw.cd.as_ref().and_then(|c| c.disc_id()) {
                return Err("the save state is for a different disc".to_string());
            }
            if Some(cd.card()) != self.hw.cd.as_ref().map(|c| c.card()) {
                return Err("the save state is for another System Card (system_card)".to_string());
            }
            cd.validate()?;
        }
        let arcade = self.hw.cd.as_ref().is_some_and(|c| c.has_arcade_card());
        if let Some(extra) = &extra {
            if extra.arcade.is_some() != arcade {
                return Err(
                    "the save state is for a machine with or without the Arcade Card (arcade_card)"
                        .to_string(),
                );
            }
            if let Some(card) = &extra.arcade {
                card.validate()?;
            }
        }
        let disc = self.hw.cd.as_mut().and_then(|c| c.take_disc());
        self.cpu = state.cpu;
        #[cfg(feature = "debug")]
        let write_log = std::mem::take(&mut self.hw.write_log);
        self.hw = state.hw;
        #[cfg(feature = "debug")]
        {
            self.hw.write_log = write_log;
        }
        self.hw.cd = state.cd.map(Box::new);
        if let (Some(cd), Some(disc)) = (&mut self.hw.cd, disc) {
            cd.put_disc(disc);
            match extra {
                Some(extra) => cd.set_extra(extra),
                None => cd.set_arcade_card(arcade),
            }
        }
        self.line = state.line;
        self.line_clock = state.line_clock;
        self.card.set_block(state.block);
        match timing {
            Some((vdc, vdc2)) => {
                self.hw.vdc.set_timing(vdc)?;
                if let (Some(s), Some(t)) = (&mut self.hw.sgx, vdc2) {
                    s.vdc2.set_timing(t)?;
                }
            }
            None => self.resync_video(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 128 KB card whose reset code sets up a tiny picture and loops.
    fn tiny_card() -> Vec<u8> {
        let mut rom = vec![0xEAu8; 0x20000];
        // reset at $E000: CSH; SEI; LDA #$F8; TAM #$02 (map RAM at $4000)... then spin
        let code: &[u8] = &[0xD4, 0x78, 0x4C, 0x02, 0xE0];
        rom[..code.len()].copy_from_slice(code);
        rom[0x1FFE] = 0x00;
        rom[0x1FFF] = 0xE0;
        rom
    }

    #[test]
    fn the_joypad_port_reports_the_cd_unit() {
        let with_cd = PcEngine::from_cd(
            tiny_card(),
            cd::test_disc(),
            Console::PcEngine,
            SystemCard::Three,
        )
        .unwrap();
        let without = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        // bits 4-5 set, bit 7 clear with the CD unit (fact D8)
        assert_eq!(with_cd.hw.io_read() & 0xB0, 0x30);
        assert_eq!(without.hw.io_read() & 0x80, 0x80);
    }

    #[test]
    fn the_arcade_card_is_in_the_state_and_only_loads_where_there_is_one() {
        let make = |arcade| {
            let mut e = PcEngine::from_cd(
                tiny_card(),
                cd::test_disc(),
                Console::PcEngine,
                SystemCard::Three,
            )
            .unwrap();
            e.cd_mut().unwrap().set_arcade_card(arcade);
            e
        };
        fn bus(e: &mut PcEngine) -> SysBus<'_> {
            SysBus {
                card: &mut e.card,
                hw: &mut e.hw,
            }
        }
        let mut e = make(true);
        // port 1: base $012345, counting by 1; the bytes go in through bank $41 and come out through $1A10
        for (r, v) in [(2, 0x45), (3, 0x23), (4, 0x01), (7, 1), (9, 0x11)] {
            bus(&mut e).write(0x1F_FA10 + r, v);
        }
        bus(&mut e).write(0x41 << 13, 0x5A);
        bus(&mut e).write((0x41 << 13) | 0x1FFF, 0xA5);
        bus(&mut e).write(0x1F_FA12, 0x45);
        let state = e.save_state();
        let mut other = make(true);
        other.load_state(&state).unwrap();
        assert_eq!(bus(&mut other).read(0x1F_FA10), 0x5A);
        assert_eq!(bus(&mut other).read(0x1F_FA10), 0xA5);
        assert_eq!(bus(&mut other).read(0x1F_FAFF), 0x51);
        assert!(make(false).load_state(&state).is_err());
    }

    #[test]
    fn the_cd_and_super_ram_are_on_the_bus() {
        let mut e = PcEngine::from_cd(
            tiny_card(),
            cd::test_disc(),
            Console::PcEngine,
            SystemCard::Three,
        )
        .unwrap();
        let mut bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        for bank in [0x68u32, 0x7F, 0x80, 0x87] {
            bus.write((bank << 13) | 0x123, bank as u8);
        }
        for bank in [0x68u32, 0x7F, 0x80, 0x87] {
            assert_eq!(bus.read((bank << 13) | 0x123), bank as u8);
        }
        assert_eq!(bus.read((0x88 << 13) | 0x123), 0xFF);
        assert_eq!(
            bus.read(0x1F_F8C1),
            0xAA,
            "the Super System Card's ID (fact D8)"
        );
        // card 2: banks $68-$7F are the card's (mirrored) ROM
        let mut two = PcEngine::from_cd(
            tiny_card(),
            cd::test_disc(),
            Console::PcEngine,
            SystemCard::Two,
        )
        .unwrap();
        let mut bus = SysBus {
            card: &mut two.card,
            hw: &mut two.hw,
        };
        assert_eq!(bus.read((0x68 << 13) | 0x123), 0xEA);
    }

    #[test]
    fn a_cd_interrupt_is_irq2() {
        let mut e = PcEngine::from_cd(
            tiny_card(),
            cd::test_disc(),
            Console::PcEngine,
            SystemCard::Three,
        )
        .unwrap();
        e.hw.cd.as_mut().unwrap().raise_for_test(0x40);
        e.hw.cd.as_mut().unwrap().write(0x1802, 0x40);
        assert_eq!(e.hw.irq_request() & IRQ2, IRQ2);
    }

    #[test]
    fn the_io_port_bit_6_tells_the_console() {
        // fact M5: bit 6 set on a PC Engine, clear on a TurboGrafx-16 (System Card 2 US hangs with it set)
        let pce = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let tg = PcEngine::from_card(tiny_card(), Console::TurboGrafx16).unwrap();
        assert_eq!(pce.hw.io_read() & 0x40, 0x40);
        assert_eq!(tg.hw.io_read() & 0x40, 0);
    }

    /// The reference ends a frame where the vertical blank starts (a press then reaches the System Card's blank-time pad
    /// read that frame): `clocks_to_blank` is the time to the next start of the blank, from any point of the frame.
    #[test]
    fn the_host_frame_ends_where_the_vertical_blank_starts() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        e.hw.vdc.write(0, 5);
        e.hw.vdc.write(2, 8); // the vertical blank flag on
        e.hw.vdc.write(3, 0);
        for _ in 0..3 {
            let c = e.clocks_to_blank();
            e.advance(c - 1);
            assert_eq!(e.hw.vdc.read(0) & 0x20, 0, "not yet");
            e.advance(1);
            assert_eq!(e.hw.vdc.read(0) & 0x20, 0x20, "the blank starts");
        }
        // from the start of the blank, the next one is a whole frame away
        assert_eq!(e.clocks_to_blank(), e.frame_clocks());
        // the frame ends FRAME_END_LEAD before the blank, and from there the next end is a whole frame away
        assert_eq!(e.clocks_to_frame_end(), e.frame_clocks() - FRAME_END_LEAD);
        e.advance(e.clocks_to_frame_end());
        assert_eq!(e.clocks_to_frame_end(), e.frame_clocks());
    }

    /// The machine says where each frame ends as it runs (fact M15): `FRAME_END_LEAD` before the blank, also when registers
    /// set after the frame began move the blank (the System Card's at frame 2), which a length worked out at the frame's
    /// start cannot follow.
    #[test]
    fn the_frame_end_is_flagged_where_the_blank_comes() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let c = e.clocks_to_frame_end();
        e.advance(c - 1);
        assert!(!e.take_frame_end(), "not yet");
        e.advance(1);
        assert!(e.take_frame_end(), "the first frame ends");
        // the next frame begins with the power-on registers (a blank after the sync); the usual ones set on its line 1
        // are latched on line 2 and put the blank on line 259 of this very frame
        let predicted = e.clocks_to_frame_end();
        e.advance(LINE_CLOCKS);
        e.hw.vdc.write(0, 0x0C);
        e.hw.vdc.write(2, 0x02);
        e.hw.vdc.write(3, 0x0F);
        e.hw.vdc.write(0, 0x0D);
        e.hw.vdc.write(2, 0xEF);
        e.hw.vdc.write(3, 0x00);
        let mut spent = LINE_CLOCKS;
        while !e.take_frame_end() {
            e.advance(1);
            spent += 1;
            assert!(spent < predicted * 2, "no frame end");
        }
        assert!(
            spent < predicted,
            "the frame ended at the blank the new registers put earlier: {spent} < {predicted}"
        );
    }

    /// The frame the host should spend is the video controller's current one: 262 or 263 lines as the colour encoder says
    /// (facts V16, V17), not a fixed 263.
    #[test]
    fn the_frame_follows_the_colour_encoder() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        e.hw.vce.write(0, 0); // 262 lines
        e.advance(FRAME_CLOCKS * 2);
        assert_eq!(e.frame_clocks(), 262 * LINE_CLOCKS);
        e.hw.vce.write(0, 4); // 263 lines
        e.advance(FRAME_CLOCKS * 2);
        assert_eq!(e.frame_clocks(), 263 * LINE_CLOCKS);
    }

    #[test]
    fn it_resets_into_the_card() {
        let e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        assert_eq!(e.cpu.pc, 0xE000);
        assert!(!e.cpu.fast);
    }

    #[test]
    fn a_frame_is_a_whole_number_of_lines() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let mut clocks = 0u64;
        while clocks < u64::from(FRAME_CLOCKS) * 3 {
            clocks += u64::from(e.step());
        }
        assert!(e.line() < 263);
        assert!(e.vdc().frame >= 3);
    }

    #[test]
    fn the_timer_raises_its_interrupt() {
        let mut rom = vec![0xEAu8; 0x20000];
        // LDA #$02: STA $0C00 (reload 2); LDA #1: STA $0C01 (start): needs bank $FF mapped at $0000..:
        // LDA #$FF; TAM #$01; LDA #2; STA $0000+$0C00 -> use page 0 at $0000
        let code: &[u8] = &[
            0xA9, 0xFF, 0x53, 0x01, // map bank $FF at $0000
            0xA9, 0x02, 0x8D, 0x00, 0x0C, // reload
            0xA9, 0x01, 0x8D, 0x01, 0x0C, // enable
            0x4C, 0x0E, 0xE0, // spin
        ];
        rom[..code.len()].copy_from_slice(code);
        rom[0x1FFE] = 0x00;
        rom[0x1FFF] = 0xE0;
        let mut e = PcEngine::from_card(rom, Console::PcEngine).unwrap();
        for _ in 0..2000 {
            e.step();
        }
        assert!(e.hw.timer_irq);
    }

    /// The prescaler starts at the write cycle of the instruction that starts the timer, 4 cycles in (fact M11): its
    /// first tick comes a whole period after that, not after the instruction's start.
    #[test]
    fn the_timer_counts_from_the_write_cycle() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        e.hw.read_delay = TIMER_READ_CYCLES * 3; // a fast-mode instruction
        e.hw.hw_write(0x0C00, 3);
        e.hw.hw_write(0x0C01, 1);
        e.advance(TIMER_CLOCKS + TIMER_READ_CYCLES * 3 - 1);
        assert_eq!(e.hw.timer_counter & 0x7F, 3, "not yet");
        e.advance(1);
        assert_eq!(e.hw.timer_counter & 0x7F, 2);
        assert!(!e.hw.timer_irq);
        e.advance(TIMER_CLOCKS * 3);
        assert!(e.hw.timer_irq, "underflow after 3 + 1 periods");
        e.hw.timer_irq = false;
        e.advance(TIMER_CLOCKS * 4 - 1);
        assert!(!e.hw.timer_irq);
        e.advance(1);
        assert!(e.hw.timer_irq, "then every 4 periods");
    }

    /// Bank `$F7` reads `$FF` until `$1807` is written with bit 7 set; a read of `$1803` locks it again (fact M9).
    #[test]
    fn the_backup_ram_is_behind_a_lock() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let bram = 0xF7 << 13;
        let mut bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        assert_eq!(bus.read(bram), 0xFF);
        bus.write(bram + 0x20, 0x55);
        bus.write((0xFF << 13) | 0x1807, 0x80);
        assert_eq!(bus.read(bram), b'H');
        assert_eq!(bus.read(bram + 0x20), 0, "the write while locked was lost");
        bus.write(bram + 0x20, 0x55);
        assert_eq!(bus.read(bram + 0x20), 0x55);
        assert_eq!(bus.read(bram + 0x800), 0xFF, "past the 2 KB");
        bus.read((0xFF << 13) | 0x1803);
        assert_eq!(bus.read(bram + 0x20), 0xFF);
        assert_eq!(e.backup_ram().unwrap()[0x20], 0x55);
        // without the unit nothing unlocks
        e.set_backup_ram(None).unwrap();
        let mut bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        bus.write((0xFF << 13) | 0x1807, 0x80);
        assert_eq!(bus.read(bram), 0xFF);
    }

    /// The priority controller's four modes on one dot each (fact S2) and the window regions (fact S3).
    #[test]
    fn the_supergrafx_mixes_two_lines() {
        let mut s = Sgx::new();
        let bg1 = 0x001;
        let spr1 = 0x101;
        let bg2 = 0x011;
        let spr2 = 0x111;
        let one = |s: &Sgx, a: u16, b: u16| {
            let mut l = [a];
            s.mix(&mut l, &[b]);
            l[0]
        };
        // both windows 0: every dot is in region 3, the high nibble of $0009
        s.prio = [0, 0x30];
        assert_eq!(one(&s, bg1, spr2), bg1);
        assert_eq!(one(&s, 0, spr2), spr2);
        s.prio = [0, 0x70];
        assert_eq!(
            one(&s, bg1, spr2),
            spr2,
            "mode 1: VDC 2 sprites over VDC 1 background"
        );
        assert_eq!(one(&s, spr1, spr2), spr1);
        assert_eq!(one(&s, bg1, bg2), bg1);
        s.prio = [0, 0xB0];
        assert_eq!(
            one(&s, spr1, bg2),
            bg2,
            "mode 2: VDC 2 background over VDC 1 sprites"
        );
        assert_eq!(one(&s, spr1, spr2), spr1);
        assert_eq!(one(&s, bg1, spr2), bg1);
        s.prio = [0, 0x10];
        assert_eq!(one(&s, 0, spr2), 0, "VDC 2 off");
        // windows: dot 0 inside window 1 only (width $41) -> region 2, the low nibble of $0009
        s.win = [0x41, 0];
        s.prio = [0x00, 0x02];
        assert_eq!(one(&s, bg1, bg2), bg2);
    }

    #[test]
    fn supergrafx_ram_is_four_banks() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        e.set_supergrafx(true);
        let mut bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        bus.write(0xF8 << 13, 1);
        bus.write(0xF9 << 13, 2);
        assert_eq!(bus.read(0xF8 << 13), 1);
        assert_eq!(bus.read(0xF9 << 13), 2);
        // the priority controller answers at $0008-$000E, the first controller still at $0000
        bus.write((0xFF << 13) | 0x0009, 0x37);
        bus.write((0xFF << 13) | 0x000B, 0xFF);
        bus.write((0xFF << 13) | 0x000E, 0x01);
        let s = e.hw.sgx.as_ref().unwrap();
        assert_eq!((s.prio[1], s.win[0], s.st_vdc2), (0x37, 0x300, true));
    }

    /// The Download card stores the video status in `$1403` and reads bit 5 back from it (fact M12).
    /// A store to the video controller takes a cycle more than one to the CPU's own ports (fact M14).
    #[test]
    fn an_access_to_the_video_chips_takes_one_more_cycle() {
        let mut rom = vec![0xEAu8; 0x20000];
        // CSH; LDA #$FF; TAM #$01; STZ $0002; STZ $0800; JMP *
        let code: &[u8] = &[
            0xD4, 0xA9, 0xFF, 0x53, 0x01, 0x9C, 0x02, 0x00, 0x9C, 0x00, 0x08, 0x4C, 0x0B, 0xE0,
        ];
        rom[..code.len()].copy_from_slice(code);
        rom[0x1FFE] = 0x00;
        rom[0x1FFF] = 0xE0;
        let mut e = PcEngine::from_card(rom, Console::PcEngine).unwrap();
        for _ in 0..3 {
            e.step();
        }
        let video = e.step();
        let port = e.step();
        assert_eq!(port, 5 * 3);
        assert_eq!(video, 6 * 3);
    }

    /// A write of the disable mask is seen by the interrupt decision one instruction later (fact M13).
    #[test]
    fn a_mask_write_reaches_the_interrupt_poll_one_instruction_late() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        e.hw.timer_irq = true;
        e.hw.irq_disable = TIMER;
        let page = 0xFF << 13;
        {
            let mut bus = SysBus {
                card: &mut e.card,
                hw: &mut e.hw,
            };
            bus.write(page | 0x1402, 0);
        }
        // the poll of the next instruction still uses the old mask
        e.hw.poll_mask = e.hw.mask_written.take();
        let bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        assert_eq!(bus.irq_lines() & TIMER, 0);
        // and the one after that the new one
        e.hw.poll_mask = e.hw.mask_written.take();
        let bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        assert_eq!(bus.irq_lines() & TIMER, TIMER);
    }

    /// The machine starts on line 6, so the first vertical blank (line 3 with the cleared registers) is 259 lines away (fact C6).
    #[test]
    fn power_on_starts_a_few_lines_after_the_cleared_registers_blank() {
        let e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        assert_eq!(e.line(), POWER_ON_LINE);
    }

    #[test]
    fn undriven_port_bits_read_the_last_byte_on_the_cpu_s_ports() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let mut bus = SysBus {
            card: &mut e.card,
            hw: &mut e.hw,
        };
        let page = 0xFF << 13;
        bus.write(page | 0x1403, 0x20);
        assert_eq!(bus.read(page | 0x1403) & 0xF8, 0x20);
        bus.write(page | 0x1402, 0xF8 | 0x02);
        assert_eq!(bus.read(page | 0x1402), 0xF8 | 0x02);
        bus.write(page | 0x0800, 0x5A);
        assert_eq!(bus.read(page | 0x0800), 0x5A);
    }

    fn cd_machine(card: SystemCard) -> PcEngine {
        PcEngine::from_cd(tiny_card(), cd::test_disc(), Console::PcEngine, card).unwrap()
    }

    #[test]
    fn the_backup_ram_lock_follows_the_cd_window() {
        // fact D21: `$1827` is `$1807` and `$1823` is `$1803`; `$1817` is no register, so it does not unlock (fact M9)
        let mut e = cd_machine(SystemCard::Three);
        assert!(e.hw.backup_unit);
        e.hw.hw_write(0x1817, 0x80);
        assert!(!e.hw.bram_unlocked, "$1817 is no register");
        e.hw.hw_write(0x1827, 0x80);
        assert!(e.hw.bram_unlocked, "$1827 is $1807");
        e.hw.hw_read(0x1823);
        assert!(!e.hw.bram_unlocked, "$1823 is $1803");
    }

    /// Fact D22: with the CD unit attached, the sound generator is heard at `CD_PSG_GAIN` of its level without it.
    #[test]
    fn the_sound_generator_is_quieter_with_the_cd_unit() {
        let level = |e: &mut PcEngine| {
            e.hw.psg.write(0, 0); // channel 0
            e.hw.psg.write(1, 0xFF); // main volume
            e.hw.psg.write(2, 0xFE);
            e.hw.psg.write(4, 0x40); // DDA mode
            e.hw.psg.write(6, 0x1F); // the level held
            e.hw.psg.write(5, 0xFF);
            e.hw.psg.write(4, 0xDF); // on, DDA, full level
            e.advance(FRAME_CLOCKS * 4);
            let (psg, _) = e.drain_audio_parts();
            psg.iter().map(|v| v.abs()).fold(0.0f32, f32::max)
        };
        let mut card = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        let mut cd = cd_machine(SystemCard::Three);
        let (a, b) = (level(&mut card), level(&mut cd));
        assert!(a > 0.0);
        assert!((b / a - CD_PSG_GAIN).abs() < 1e-4, "{a} {b}");
    }

    #[test]
    fn a_cd_state_round_trips() {
        let mut e = cd_machine(SystemCard::Three);
        e.hw.cd.as_mut().unwrap().ram(0x80).unwrap()[7] = 0x42;
        for _ in 0..100 {
            e.step();
        }
        let s = e.save_state();
        let pc = e.cpu.pc;
        e.hw.cd.as_mut().unwrap().ram(0x80).unwrap()[7] = 0;
        for _ in 0..100 {
            e.step();
        }
        e.load_state(&s).unwrap();
        assert_eq!(e.cpu.pc, pc);
        assert_eq!(e.hw.cd.as_mut().unwrap().ram(0x80).unwrap()[7], 0x42);
        assert!(e.cd().unwrap().has_disc(), "the machine keeps its disc");
    }

    #[test]
    fn a_state_from_a_disc_with_the_same_contents_table_but_other_data_is_refused() {
        // the same tracks, starts and lengths: only the data track's first records (the IPL) differ
        let e = cd_machine(SystemCard::Three);
        let s = e.save_state();
        let other = cd::test_disc_with(disc::builder::Fill::Byte(0x5A));
        let mut f =
            PcEngine::from_cd(tiny_card(), other, Console::PcEngine, SystemCard::Three).unwrap();
        let err = f.load_state(&s).unwrap_err();
        assert!(err.contains("different disc"), "{err}");
    }

    #[test]
    fn a_state_from_another_disc_is_refused() {
        let e = cd_machine(SystemCard::Three);
        let s = e.save_state();
        let other = {
            use disc::builder::{self, BuildTrack, Fill};
            let dir = cd::scratch_dir("other");
            let cue = builder::write_disc(
                &dir,
                "o",
                &[BuildTrack {
                    kind: disc::cue::TrackKind::Mode1Raw,
                    sectors: 33,
                    fill: Fill::Pattern,
                }],
            )
            .unwrap();
            disc::Disc::open(&cue).unwrap()
        };
        let mut f =
            PcEngine::from_cd(tiny_card(), other, Console::PcEngine, SystemCard::Three).unwrap();
        let err = f.load_state(&s).unwrap_err();
        assert!(err.contains("different disc"), "{err}");
    }

    #[test]
    fn a_state_from_another_system_card_is_refused() {
        let s = cd_machine(SystemCard::Three).save_state();
        let err = cd_machine(SystemCard::Two).load_state(&s).unwrap_err();
        assert!(err.contains("System Card"), "{err}");
        let mut other_rom = tiny_card();
        other_rom[100] = 1;
        let mut f = PcEngine::from_cd(
            other_rom,
            cd::test_disc(),
            Console::PcEngine,
            SystemCard::Three,
        )
        .unwrap();
        let err = f.load_state(&s).unwrap_err();
        assert!(err.contains("System Card"), "{err}");
        // and a HuCard state is not a CD state
        let card = PcEngine::from_card(tiny_card(), Console::PcEngine)
            .unwrap()
            .save_state();
        assert!(cd_machine(SystemCard::Three).load_state(&card).is_err());
    }

    #[test]
    fn an_rcpc2_hucard_state_still_loads() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        for _ in 0..50 {
            e.step();
        }
        let s3 = e.save_state();
        let body = s3.strip_prefix(STATE_MAGIC).unwrap();
        let (v3, _): (SaveState, usize) =
            bincode::serde::decode_from_slice(body, bincode::config::standard()).unwrap();
        let v2 = SaveStateV2 {
            cpu: v3.cpu,
            hw: v3.hw,
            line: v3.line,
            line_clock: v3.line_clock,
            block: v3.block,
            card_len: v3.card_len,
        };
        let mut old = STATE_MAGIC_V2.to_vec();
        old.extend(bincode::serde::encode_to_vec(&v2, bincode::config::standard()).unwrap());
        let pc = e.cpu.pc;
        for _ in 0..50 {
            e.step();
        }
        e.load_state(&old).unwrap();
        assert_eq!(e.cpu.pc, pc);
    }

    #[test]
    fn save_state_round_trips() {
        let mut e = PcEngine::from_card(tiny_card(), Console::PcEngine).unwrap();
        for _ in 0..100 {
            e.step();
        }
        let s = e.save_state();
        let pc = e.cpu.pc;
        for _ in 0..100 {
            e.step();
        }
        e.load_state(&s).unwrap();
        assert_eq!(e.cpu.pc, pc);
    }
}
