//! The Sega Master System (Mark III) and the Game Gear: a Z80 at 3.58 MHz, 8 KB of RAM, the VDP, the PSG and a cartridge, with
//! an optional BIOS. Facts are listed in `machines/sega/docs/sms-facts.md`.
//!
//! Time is counted in Z80 clocks. A line is 228 clocks (342 VDP dots, a dot being 2/3 of a Z80 clock); 262 lines make an NTSC
//! frame and 313 a PAL one. The CPU runs a whole instruction, then the chips catch up to the clock: the line's picture is
//! drawn at its start, the line counter steps at the end of the active part and the frame interrupt is raised in the line
//! after the picture.
#![forbid(unsafe_code)]

pub mod cart;
pub mod eeprom;
pub mod fm;
pub mod lcd;
pub mod sound;
pub mod state;

use cart::Cart;
use machine::Bus;
use sms_vdp::{Model as VdpModel, Vdp};
use sn76489::Psg;
use sound::{STEP_CLOCKS, Sound};
use z80::Cpu;

pub use sound::SAMPLE_RATE;
pub use state::MAX_STATE_BYTES;

pub const RAM_SIZE: usize = 0x2000;
/// Z80 clocks in a line.
pub const LINE_CYCLES: u32 = 228;
pub const NTSC_CLOCK_HZ: u64 = 3_579_545;
pub const PAL_CLOCK_HZ: u64 = 3_546_893;
/// Where in a line, counted from the V counter's step, the line counter's interrupt rises (fact V5).
const LINE_EVENT_CYCLE: u32 = 11;
/// The same for the frame flag, on the line after the picture (fact V6).
const FRAME_EVENT_CYCLE: u32 = 11;
/// How far into an `IN` instruction the port is read, in Z80 clocks (fact V15).
const STATUS_READ_CYCLE: u32 = 9;
/// Where in a line, counted from the V counter's step, the H counter reads 0 (fact V8).
const H_ZERO_CYCLE: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    MasterSystem,
    GameGear,
    /// The SG-1000: a TMS9918A, the PSG, 1 KB of RAM and no BIOS, memory control or I/O control (facts T7, T8).
    Sg1000,
    /// The SC-3000: the SG-1000 with 2 KB of RAM and a keyboard on an 8255 at `$DC-$DF` (fact K1).
    Sc3000,
}

impl Model {
    /// The SG-1000 and the SC-3000: the machines with the TMS9918A.
    pub fn is_sg(self) -> bool {
        matches!(self, Model::Sg1000 | Model::Sc3000)
    }
}

/// The SC-3000's keyboard: a key's name, its row and the column bit (0-7 are port A's bits, 8-11 port B's bits 0-3) (fact K1).
pub const SC_KEYS: &[(&str, u8, u8)] = &[
    ("Kbd1", 0, 0),
    ("KbdQ", 0, 1),
    ("KbdA", 0, 2),
    ("KbdZ", 0, 3),
    ("KbdEnglish", 0, 4),
    ("KbdComma", 0, 5),
    ("KbdK", 0, 6),
    ("KbdI", 0, 7),
    ("Kbd8", 0, 8),
    ("Kbd2", 1, 0),
    ("KbdW", 1, 1),
    ("KbdS", 1, 2),
    ("KbdX", 1, 3),
    ("KbdSpace", 1, 4),
    ("KbdPeriod", 1, 5),
    ("KbdL", 1, 6),
    ("KbdO", 1, 7),
    ("Kbd9", 1, 8),
    ("Kbd3", 2, 0),
    ("KbdE", 2, 1),
    ("KbdD", 2, 2),
    ("KbdC", 2, 3),
    ("KbdHome", 2, 4),
    ("KbdSlash", 2, 5),
    ("KbdSemicolon", 2, 6),
    ("KbdP", 2, 7),
    ("Kbd0", 2, 8),
    ("Kbd4", 3, 0),
    ("KbdR", 3, 1),
    ("KbdF", 3, 2),
    ("KbdV", 3, 3),
    ("KbdInsert", 3, 4),
    ("KbdPi", 3, 5),
    ("KbdColon", 3, 6),
    ("KbdAt", 3, 7),
    ("KbdMinus", 3, 8),
    ("Kbd5", 4, 0),
    ("KbdT", 4, 1),
    ("KbdG", 4, 2),
    ("KbdB", 4, 3),
    ("KbdDown", 4, 5),
    ("KbdRBracket", 4, 6),
    ("KbdLBracket", 4, 7),
    ("KbdCaret", 4, 8),
    ("Kbd6", 5, 0),
    ("KbdY", 5, 1),
    ("KbdH", 5, 2),
    ("KbdN", 5, 3),
    ("KbdLeft", 5, 5),
    ("KbdEnter", 5, 6),
    ("KbdYen", 5, 8),
    ("KbdFunc", 5, 11),
    ("Kbd7", 6, 0),
    ("KbdU", 6, 1),
    ("KbdJ", 6, 2),
    ("KbdM", 6, 3),
    ("KbdRight", 6, 5),
    ("KbdUp", 6, 6),
];

/// The keys on the SC-3000's last matrix row, apart from the joypads (fact K1): break, graph, control and shift.
pub const SC_KEYS_ROW6_B: &[(&str, u8, u8)] = &[
    ("KbdBreak", 6, 8),
    ("KbdGraph", 6, 9),
    ("KbdCtrl", 6, 10),
    ("KbdShift", 6, 11),
];

/// The region of the console: it decides what the software sees in the I/O ports that tell Japanese and export consoles apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Export,
    Japan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tv {
    Ntsc,
    Pal,
}

impl Tv {
    pub fn clock_hz(self) -> u64 {
        match self {
            Tv::Ntsc => NTSC_CLOCK_HZ,
            Tv::Pal => PAL_CLOCK_HZ,
        }
    }

    pub fn lines(self) -> u16 {
        match self {
            Tv::Ntsc => 262,
            Tv::Pal => 313,
        }
    }
}

pub struct Config {
    pub model: Model,
    pub region: Region,
    pub tv: Tv,
    pub rom: Vec<u8>,
    /// The BIOS (8 KB; 1 KB on the Game Gear). Without one the machine starts where the BIOS leaves off.
    pub bios: Option<Vec<u8>>,
}

/// How far from the aim point, in lines, the Light Phaser still sees the beam (fact L1).
const PHASER_RADIUS: i32 = 5;
/// How long the sensor holds TH low on a line, in Z80 clocks (fact L2).
const PHASER_PULSE: u64 = 64;
/// The clock within a line at which TH falls. The references latch the same H counter value on every line wherever the
/// beam is when TH is read, and never carry the pulse into the next line (fact L2), so one early clock serves every aim.
const PHASER_CLOCK: u32 = 100;

/// A Light Phaser: the port it is in (0 or 1) and where it points, in picture pixels.
#[derive(Clone, Copy, Debug)]
pub struct Phaser {
    pub port: usize,
    pub x: i32,
    pub y: i32,
    /// The clock at which the sensor last pulled TH low.
    lit_at: Option<u64>,
}

/// How long the Paddle Control's internal clock stays at one level, in Z80 clocks. The clock runs freely with a 50 % duty cycle
/// (fact PD2); its rate is not documented (fact PD4), so this one keeps a game's detection loop (256 reads) well inside the
/// documented tolerance and is slow enough for a read loop to see each level.
const PADDLE_HALF_PERIOD: u64 = 256;

/// A Paddle Control (Sega HPD-200, Japan only): the port it is in (0 or 1), the knob's position (0 fully anti-clockwise, 255
/// fully clockwise) and its fire button.
#[derive(Clone, Copy, Debug)]
pub struct Paddle {
    pub port: usize,
    pub pos: u8,
    pub button: bool,
}

/// Controller buttons, as bits of a pad byte.
pub mod button {
    pub const UP: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    pub const ONE: u8 = 16;
    pub const TWO: u8 = 32;
}

/// Everything on the Z80's buses.
#[derive(Clone)]
pub struct System {
    #[cfg(feature = "debug")]
    pub write_log: write_log::WriteLog,
    pub vdp: Vdp,
    pub psg: Psg,
    pub sound: Sound,
    pub fm: Option<fm::FmUnit>,
    pub ram: Vec<u8>,
    pub cart: Cart,
    pub bios: Option<Vec<u8>>,
    pub pads: [u8; 2],
    /// The SC-3000's keyboard matrix: a bit a key, 12 columns a row, rows 0-6. The host's business, not in a save state.
    pub keys: [u16; 7],
    /// Where a plugged Light Phaser points. The host's business, so it is not part of a save state.
    pub phaser: Option<Phaser>,
    /// A plugged Paddle Control and its knob. Also the host's business, so it is not part of a save state.
    pub paddle: Option<Paddle>,
    pub model: Model,
    /// A Game Gear running a cartridge in Master System mode (`model` is then the Master System): see `write_io`.
    pub gg_in_sms_mode: bool,
    /// Show a Master System mode picture shrunk as the Game Gear's screen does. The host's choice, not in a save state.
    pub gg_lcd: bool,
    pub region: Region,
    pub tv: Tv,
    /// `$3E` (which memories are enabled) and `$3F` (the controller ports' pin directions and output levels).
    pub mem_ctrl: u8,
    pub io_ctrl: u8,
    /// The Game Gear's start button and its stereo register (`$06`).
    pub gg_start: bool,
    pub gg_stereo: u8,
    /// The Game Gear's link registers: parallel data (`$01`), direction (`$02`, a 1 is an input) and the writable bits of the
    /// serial status and control port (`$05`) (fact V16). No cable is modelled.
    pub gg_link: [u8; 3],
    /// The H counter as last latched.
    pub h_latch: u8,
    pub line: u16,
    pub line_cycle: u32,
    pub line_event_done: bool,
    pub frame_event_done: bool,
    pub psg_acc: u32,
    pub cycles: u64,
    /// The pause button was pressed: the NMI is taken at the next instruction.
    pub nmi: bool,
    pub frame_done: bool,
}

impl System {
    pub fn total_lines(&self) -> u16 {
        self.tv.lines()
    }

    /// The V counter now (fact V7): it counts the lines of the picture and then jumps back so that it ends at `$FF`.
    pub fn v_counter(&self) -> u8 {
        let l = self.line;
        let h = self.vdp.height();
        let (last, jump_to) = match (self.tv, h) {
            (Tv::Ntsc, 192) => (0xDA, 0xD5),
            (Tv::Ntsc, 224) => (0xEA, 0xE5),
            // no jump: the counter wraps at 256 and starts again (fact V18)
            (Tv::Ntsc, _) => (0xFF, 0x00),
            (Tv::Pal, 192) => (0xF2, 0xBA),
            (Tv::Pal, 224) => (0x102, 0xCA),
            (Tv::Pal, _) => (0x10A, 0xD2),
        };
        if l <= last {
            l as u8
        } else {
            (l - last - 1 + jump_to) as u8
        }
    }

    /// The H counter now (fact V8): the dot number halved, with the jump from `$93` to `$E9` at the end of the line.
    pub fn h_counter(&self) -> u8 {
        let dot = (self.line_cycle + LINE_CYCLES - H_ZERO_CYCLE) % LINE_CYCLES * 3 / 2;
        let h = dot.div_ceil(2);
        if h > 0x93 { (h + 0x55) as u8 } else { h as u8 }
    }

    /// The sensor sees the beam pass within this instruction: TH falls and the H counter is latched (facts L1-L3).
    fn sense(&mut self, cycles: u32) {
        let Some(p) = self.phaser else {
            return;
        };
        let line = i32::from(self.line);
        if line >= self.vdp.height() as i32
            || (line - p.y).abs() > PHASER_RADIUS
            || !(self.line_cycle..self.line_cycle + cycles).contains(&PHASER_CLOCK)
        {
            return;
        }
        // an output pin is not driven by the sensor
        if self.io_ctrl & (0x02 << (2 * p.port)) == 0 {
            return;
        }
        self.h_latch = (p.x / 2 + 20) as u8;
        if let Some(p) = &mut self.phaser {
            p.lit_at = Some(self.cycles + u64::from(PHASER_CLOCK - self.line_cycle));
        }
    }

    fn advance(&mut self, cycles: u32) {
        self.sense(cycles);
        self.line_cycle += cycles;
        self.cycles += u64::from(cycles);
        self.psg_acc += cycles;
        while self.psg_acc >= STEP_CLOCKS {
            self.psg_acc -= STEP_CLOCKS;
            self.psg.tick();
            let ch = self.psg.channel_outputs();
            let (mut l, mut r) = (0.0, 0.0);
            for (c, level) in ch.iter().enumerate() {
                // the Game Gear sends each channel to either speaker; the Master System to both
                let (left, right) = if self.model == Model::GameGear {
                    (
                        self.gg_stereo >> (4 + c) & 1 != 0,
                        self.gg_stereo >> c & 1 != 0,
                    )
                } else {
                    (true, true)
                };
                if left {
                    l += level;
                }
                if right {
                    r += level;
                }
            }
            if let Some(fm) = &mut self.fm {
                if !fm.psg_heard() {
                    (l, r) = (0.0, 0.0);
                }
                let level = fm.advance(STEP_CLOCKS);
                l += level;
                r += level;
            }
            self.sound.push(l, r);
        }
        loop {
            if !self.line_event_done && self.line_cycle >= LINE_EVENT_CYCLE {
                self.vdp.line_event(self.line);
                self.line_event_done = true;
            }
            if !self.frame_event_done
                && self.line == self.vdp.height() + 1
                && self.line_cycle >= FRAME_EVENT_CYCLE
            {
                self.vdp.frame_event();
                self.frame_event_done = true;
            }
            if self.line_cycle < LINE_CYCLES {
                break;
            }
            self.line_cycle -= LINE_CYCLES;
            self.line += 1;
            if self.line >= self.total_lines() {
                self.line = 0;
                self.frame_done = true;
            }
            self.line_event_done = false;
            self.frame_event_done = false;
            self.vdp.start_line(self.line);
        }
    }

    /// The status register as the instruction reading it sees it: a frame flag that rises before the clock of the read is
    /// already there, and reading it takes the interrupt away (fact V15). The chips otherwise catch up only between instructions.
    fn read_status(&mut self) -> u8 {
        if !self.frame_event_done
            && self.line == self.vdp.height() + 1
            && self.line_cycle + STATUS_READ_CYCLE >= FRAME_EVENT_CYCLE
        {
            self.vdp.frame_event();
            self.frame_event_done = true;
        }
        self.vdp.read_status()
    }

    fn cart_visible(&self) -> bool {
        self.model.is_sg() || self.mem_ctrl & 0x40 == 0
    }

    fn bios_visible(&self) -> bool {
        !self.model.is_sg() && self.mem_ctrl & 0x08 == 0 && self.bios.is_some()
    }

    fn ram_visible(&self) -> bool {
        self.model.is_sg() || self.mem_ctrl & 0x10 == 0
    }

    /// The RAM repeats through `$C000-$FFFF` every this many bytes less one: 1 KB on the SG-1000, 2 KB on the SC-3000 (fact T7).
    fn ram_mask(&self) -> usize {
        match self.model {
            Model::Sg1000 => 0x3FF,
            Model::Sc3000 => 0x7FF,
            _ => RAM_SIZE - 1,
        }
    }

    /// The SC-3000's 8255: port C's latch (which keyboard row is read) is kept in `mem_ctrl`, a register the SC-3000 does not have.
    fn ppi_c(&self) -> u8 {
        self.mem_ctrl
    }

    /// Port A and B of the SC-3000's 8255 as read: the keyboard row port C selects, or the joypads on row 7 (fact K1).
    fn ppi_read(&self, reg: u8) -> u8 {
        let row = usize::from(self.ppi_c() & 7);
        match reg {
            0 if row == 7 => self.port_dc(),
            1 if row == 7 => self.port_dd(),
            0 => !(self.keys[row] as u8),
            1 => 0x70 | !((self.keys[row] >> 8) as u8) & 0x0F,
            2 => self.ppi_c(),
            _ => 0xFF,
        }
    }

    /// The pins of controller port `n` (0 or 1) as the software reads them: TL, TR and TH come from the output level when
    /// the pin is an output (fact I3).
    fn th_level(&self, port: usize) -> bool {
        let (dir, level) = if port == 0 {
            (0x02, 0x20)
        } else {
            (0x08, 0x80)
        };
        if self.io_ctrl & dir == 0 {
            // a Japanese console does not put the level on the pin: games tell the two apart by this (fact V17)
            let japan = self.model == Model::MasterSystem && self.region == Region::Japan;
            return !japan && self.io_ctrl & level != 0;
        }
        // an input pin is pulled high unless the Light Phaser's sensor pulls it low
        !self.phaser.is_some_and(|p| {
            p.port == port
                && p.lit_at
                    .is_some_and(|at| self.cycles.wrapping_sub(at) < PHASER_PULSE)
        })
    }

    /// What a Paddle Control in `port` shows on its pins: the nibble of the position (low while its clock is low, high while it is
    /// high), the clock itself (it sits on TR) and the fire button, active low (facts PD1-PD3). `None` for another port.
    fn paddle_pins(&self, port: usize) -> Option<(u8, bool, bool)> {
        let p = self.paddle.filter(|p| p.port == port)?;
        let clock = (self.cycles / PADDLE_HALF_PERIOD) & 1 != 0;
        let nibble = if clock { p.pos >> 4 } else { p.pos & 0x0F };
        Some((nibble, clock, !p.button))
    }

    fn port_dc(&self) -> u8 {
        let a = self.pads[0] & 0x3F;
        let b = self.pads[1] & 0x03;
        let mut v = !(a | b << 6);
        // port A's TR (bit 5) is an output when `$3F` bit 0 is clear: it then reads the level written (bit 4)
        if self.io_ctrl & 1 == 0 {
            v = v & !0x20 | (self.io_ctrl & 0x10) << 1;
        }
        if let Some((nibble, clock, fire_up)) = self.paddle_pins(0) {
            v = v & !0x1F | nibble | u8::from(fire_up) << 4;
            if self.io_ctrl & 1 != 0 {
                v = v & !0x20 | u8::from(clock) << 5;
            }
        }
        if let Some((nibble, _, _)) = self.paddle_pins(1) {
            v = v & !0xC0 | (nibble & 3) << 6;
        }
        v
    }

    fn port_dd(&self) -> u8 {
        let b = (self.pads[1] >> 2) & 0x0F;
        let mut v = !b & 0x0F | 0x30;
        // port B's TR (bit 3) is an output when `$3F` bit 2 is clear
        if self.io_ctrl & 4 == 0 {
            v = v & !0x08 | (self.io_ctrl & 0x40) >> 3;
        }
        if let Some((nibble, clock, fire_up)) = self.paddle_pins(1) {
            v = v & !0x07 | nibble >> 2 | u8::from(fire_up) << 2;
            if self.io_ctrl & 4 != 0 {
                v = v & !0x08 | u8::from(clock) << 3;
            }
        }
        if self.th_level(0) {
            v |= 0x40;
        }
        if self.th_level(1) {
            v |= 0x80;
        }
        v
    }
}

/// What the video hardware puts the picture together from, each part of which a debugger can hide.
#[cfg(feature = "debug")]
pub const LAYERS: [&str; 2] = ["background", "sprites"];

/// The chips whose register writes can be logged; the positions are the `LOG_*` numbers.
#[cfg(feature = "debug")]
pub const LOG_CHIPS: [&str; 3] = ["vdp", "psg", "mapper"];
#[cfg(feature = "debug")]
const LOG_VDP: u8 = 0;
#[cfg(feature = "debug")]
const LOG_PSG: u8 = 1;
#[cfg(feature = "debug")]
const LOG_MAPPER: u8 = 2;

#[cfg(feature = "debug")]
impl System {
    /// The cycle is the line's position when the writing instruction began.
    fn log_write(&mut self, chip: u8, address: u16, value: u8) {
        self.write_log.push(
            chip,
            self.line,
            Some(self.line_cycle),
            address.into(),
            value.into(),
        );
    }

    fn log_port(&mut self, port: u8, value: u8) {
        let own = port <= 6 && (self.model == Model::GameGear || self.gg_in_sms_mode);
        let chip = match port & 0xC1 {
            _ if own && self.model == Model::GameGear && port == 6 => LOG_PSG,
            _ if own => return,
            0x40 | 0x41 => LOG_PSG,
            0x80 | 0x81 => LOG_VDP,
            _ => return,
        };
        self.log_write(chip, port.into(), value);
    }
}

impl Bus for System {
    fn read(&mut self, addr: u16) -> u8 {
        #[cfg(feature = "debug")]
        write_log::reads::note(addr.into(), 1, 0xFFFF);
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        if addr >= 0xC000 {
            if self.ram_visible() {
                let mask = self.ram_mask();
                self.ram[usize::from(addr) & mask] = value;
            }
            if addr >= 0xFFFC && !self.model.is_sg() {
                #[cfg(feature = "debug")]
                self.log_write(LOG_MAPPER, addr, value);
                self.cart.write_register(addr, value);
            }
        } else if self.cart_visible() {
            #[cfg(feature = "debug")]
            self.log_write(LOG_MAPPER, addr, value);
            self.cart.write(addr, value);
        }
    }

    fn read_io(&mut self, port: u16) -> u8 {
        let p = port as u8;
        if self.model == Model::GameGear && p <= 6 {
            return match p {
                0 => u8::from(!self.gg_start) << 7 | u8::from(self.region == Region::Export) << 6,
                // an output line reads what was written, an input with nothing on it reads high
                1 => (self.gg_link[0] | self.gg_link[1]) & 0x7F,
                2 => self.gg_link[1],
                4 | 6 => 0xFF,
                5 => self.gg_link[2],
                _ => 0,
            };
        }
        if let Some(fm) = &self.fm
            && p == 0xF2
            && self.mem_ctrl & 4 != 0
        {
            return fm.control;
        }
        if self.model.is_sg() {
            return match p & 0xC1 {
                0x80 => self.vdp.read_data(),
                0x81 => self.read_status(),
                _ if self.model == Model::Sc3000 && (0xC0..0xE0).contains(&p) => {
                    self.ppi_read(p & 3)
                }
                0xC0 => self.port_dc(),
                0xC1 => self.port_dd(),
                _ => 0xFF,
            };
        }
        match p & 0xC1 {
            0x40 => self.v_counter(),
            0x41 => self.h_latch,
            0x80 => self.vdp.read_data(),
            0x81 => self.read_status(),
            0xC0 => self.port_dc(),
            0xC1 => self.port_dd(),
            _ => 0xFF,
        }
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let p = port as u8;
        #[cfg(feature = "debug")]
        self.log_port(p, value);
        if self.model == Model::GameGear && p <= 6 {
            match p {
                1 => self.gg_link[0] = value,
                2 => self.gg_link[1] = value,
                5 => self.gg_link[2] = value & 0xF8,
                6 => self.gg_stereo = value,
                _ => {}
            }
            return;
        }
        // on a Game Gear these stay its own registers even in Master System mode (fact V13)
        if self.gg_in_sms_mode && p <= 6 {
            return;
        }
        if self.model.is_sg() {
            match p & 0xC1 {
                0x40 | 0x41 => self.psg.write(value),
                0x80 => self.vdp.write_data(value),
                0x81 => self.vdp.write_control(value),
                _ if self.model == Model::Sc3000 && (0xC0..0xE0).contains(&p) && p & 3 == 2 => {
                    self.mem_ctrl = value;
                }
                _ => {}
            }
            return;
        }
        match p & 0xC1 {
            0x00 => self.mem_ctrl = value,
            0x01 => {
                self.io_ctrl = value;
                self.h_latch = self.h_counter();
            }
            0x40 | 0x41 => self.psg.write(value),
            0x80 => self.vdp.write_data(value),
            0x81 => self.vdp.write_control(value),
            _ => {
                if let Some(fm) = &mut self.fm {
                    fm.write_io(p, value);
                }
            }
        }
    }
}

impl System {
    /// A side-effect-free memory read for the debugger and the CPU's own fetches.
    pub fn peek(&self, addr: u16) -> u8 {
        if addr >= 0xC000 {
            return if self.ram_visible() {
                self.ram[usize::from(addr) & self.ram_mask()]
            } else {
                0xFF
            };
        }
        if addr < 0x4000
            && self.bios_visible()
            && let Some(bios) = &self.bios
        {
            return bios[usize::from(addr) % bios.len()];
        }
        if self.cart_visible() {
            self.cart.read(addr)
        } else {
            0xFF
        }
    }
}

/// The first line of the picture that the Game Gear's screen shows: it shows the middle 144 lines.
fn window_top(height: usize) -> usize {
    (height - 144) / 2
}

#[derive(Clone)]
pub struct Sms {
    pub cpu: Cpu,
    pub sys: System,
    /// T-states of the last instruction.
    pub last_cycles: u32,
}

impl Sms {
    pub fn new(config: Config) -> Result<Self, String> {
        let cart = Cart::new(config.rom)?;
        if let Some(b) = &config.bios
            && b.is_empty()
        {
            return Err("the BIOS is empty".to_string());
        }
        let vdp_model = match config.model {
            Model::MasterSystem => VdpModel::Sms2,
            Model::GameGear => VdpModel::GameGear,
            Model::Sg1000 | Model::Sc3000 => VdpModel::Tms9918,
        };
        let bios = config.bios;
        let mut sys = System {
            vdp: Vdp::new(vdp_model),
            psg: Psg::new(),
            sound: Sound::new(config.tv.clock_hz()),
            fm: None,
            ram: vec![0; RAM_SIZE],
            cart,
            // the BIOS leaves the memory control with itself and the card slot off; with no BIOS the machine starts there
            mem_ctrl: if bios.is_some() || config.model.is_sg() {
                0
            } else {
                0xA8
            },
            io_ctrl: 0xFF,
            bios,
            pads: [0; 2],
            keys: [0; 7],
            phaser: None,
            paddle: None,
            model: config.model,
            gg_in_sms_mode: false,
            gg_lcd: false,
            region: config.region,
            tv: config.tv,
            gg_start: false,
            gg_stereo: 0xFF,
            gg_link: [0x7F, 0xFF, 0],
            h_latch: 0,
            line: 0,
            line_cycle: 0,
            line_event_done: false,
            frame_event_done: false,
            psg_acc: 0,
            cycles: 0,
            nmi: false,
            frame_done: false,
            #[cfg(feature = "debug")]
            write_log: write_log::WriteLog::default(),
        };
        if sys.bios.is_none() && !sys.model.is_sg() {
            // the cartridge takes over inside a frame: late in the picture, with the frame flag already up (fact V12)
            sys.line = match config.tv {
                Tv::Ntsc => 159,
                Tv::Pal => 132,
            };
            sys.vdp.frame_event();
        }
        sys.vdp.start_line(sys.line);
        let mut cpu = Cpu::new();
        if sys.bios.is_none() && !sys.model.is_sg() {
            // the BIOS keeps a copy of the memory control value in the first byte of RAM, and games read it back (fact B1)
            sys.ram[0] = 0xA8;
            // the BIOS hands the cartridge a stack at the top of RAM, and games that never set their own rely on it (fact B1)
            cpu.sp = 0xDFF0;
        }
        Ok(Self {
            cpu,
            sys,
            last_cycles: 0,
        })
    }

    pub fn save_state(&self) -> Vec<u8> {
        state::save(self)
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        state::load(self, bytes)
    }

    /// Resets the CPU (the console's RESET button on the Mark III; the VDP and RAM are untouched).
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        if self.sys.bios.is_none() && !self.sys.model.is_sg() {
            self.cpu.sp = 0xDFF0;
        }
    }

    /// One instruction; returns its T-states.
    pub fn step(&mut self) -> u32 {
        if self.sys.vdp.irq() {
            self.cpu.request_interrupt();
        }
        if self.sys.nmi {
            self.sys.nmi = false;
            self.cpu.request_nmi();
        }
        let t = u32::from(self.cpu.step(&mut self.sys));
        self.sys.advance(t);
        self.last_cycles = t;
        t
    }

    /// One instruction and whether the frame ended in it (the line counter wrapped to the first line).
    pub fn step_frame(&mut self) -> (u32, bool) {
        let t = self.step();
        let done = self.sys.frame_done;
        self.sys.frame_done = false;
        (t, done)
    }

    /// Runs until the current frame ends.
    pub fn run_frame(&mut self) {
        self.sys.frame_done = false;
        while !self.sys.frame_done {
            self.step();
        }
        self.sys.frame_done = false;
    }

    pub fn frame_cycles(&self) -> u32 {
        u32::from(self.sys.tv.lines()) * LINE_CYCLES
    }

    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        self.sys.pads[port & 1] = buttons;
    }

    /// Sets a button by the host's key name (`Joy1Up`, `Joy2B`, `Joy1Start`...); false when the name is not a key.
    pub fn set_key(&mut self, name: &str, pressed: bool) -> bool {
        if let Some(&(_, row, col)) = SC_KEYS.iter().chain(SC_KEYS_ROW6_B).find(|k| k.0 == name) {
            if self.sys.model != Model::Sc3000 {
                return false;
            }
            let bit = 1u16 << col;
            if pressed {
                self.sys.keys[usize::from(row)] |= bit;
            } else {
                self.sys.keys[usize::from(row)] &= !bit;
            }
            return true;
        }
        let Some(rest) = name.strip_prefix("Joy") else {
            return false;
        };
        let (port, button) = match rest.split_at_checked(1) {
            Some(("1", b)) => (0, b),
            Some(("2", b)) => (1, b),
            _ => return false,
        };
        let bit = match button {
            "Up" => button::UP,
            "Down" => button::DOWN,
            "Left" => button::LEFT,
            "Right" => button::RIGHT,
            "A" => button::ONE,
            "B" => button::TWO,
            "Start" => {
                // the Master System's pause button (an NMI) and the Game Gear's start button
                if port == 0 {
                    if self.sys.model == Model::GameGear {
                        self.sys.gg_start = pressed;
                    } else if pressed {
                        self.sys.nmi = true;
                    }
                }
                return true;
            }
            _ => return false,
        };
        if pressed {
            self.sys.pads[port] |= bit;
        } else {
            self.sys.pads[port] &= !bit;
        }
        true
    }

    /// The picture: the whole 256-wide frame on the Master System, the 160 x 144 window of it on the Game Gear.
    /// Plugs a Light Phaser into controller port 0 or 1, aimed at the middle of the picture.
    pub fn plug_phaser(&mut self, port: usize) {
        self.sys.phaser = Some(Phaser {
            port: port.min(1),
            x: 128,
            y: 96,
            lit_at: None,
        });
    }

    /// Plugs a Paddle Control into controller port 0 or 1, the knob in the middle.
    pub fn plug_paddle(&mut self, port: usize) {
        self.sys.paddle = Some(Paddle {
            port: port.min(1),
            pos: 128,
            button: false,
        });
    }

    /// Turns the knob (clockwise positive); it stops at its ends.
    pub fn paddle_move(&mut self, dx: i32) {
        if let Some(p) = &mut self.sys.paddle {
            p.pos = (i32::from(p.pos) + dx).clamp(0, 255) as u8;
        }
    }

    pub fn paddle_button(&mut self, pressed: bool) {
        if let Some(p) = &mut self.sys.paddle {
            p.button = pressed;
        }
    }

    /// Moves the aim (right and down positive); it stays on the picture.
    pub fn phaser_move(&mut self, dx: i32, dy: i32) {
        let bottom = self.sys.vdp.height() as i32 - 1;
        if let Some(p) = &mut self.sys.phaser {
            p.x = (p.x + dx).clamp(0, 255);
            p.y = (p.y + dy).clamp(0, bottom);
        }
    }

    /// The trigger is the port's button 1 (fact L4).
    pub fn phaser_trigger(&mut self, pressed: bool) {
        if let Some(p) = self.sys.phaser {
            if pressed {
                self.sys.pads[p.port] |= button::ONE;
            } else {
                self.sys.pads[p.port] &= !button::ONE;
            }
        }
    }

    pub fn render_rgb(&self) -> (u32, u32, Vec<u8>) {
        let (w, h, rgb) = self.sys.vdp.frame();
        if self.sys.model == Model::GameGear {
            let (x0, y0, cw, ch) = (48usize, window_top(h), 160usize, 144usize);
            let mut out = Vec::with_capacity(cw * ch * 3);
            for y in y0..y0 + ch {
                let row = if y < h { y } else { h - 1 };
                out.extend_from_slice(&rgb[(row * w + x0) * 3..(row * w + x0 + cw) * 3]);
            }
            return (cw as u32, ch as u32, out);
        }
        if self.sys.gg_in_sms_mode && self.sys.gg_lcd {
            let out = lcd::shrink(h, rgb, self.sys.vdp.backdrop());
            return (lcd::WIDTH as u32, lcd::HEIGHT as u32, out);
        }
        let mut out = rgb.to_vec();
        if let Some(p) = self.sys.phaser {
            // a red cross shows where the gun points: the host sends the mouse's movement, not its position
            for d in -4i32..=4 {
                for (x, y) in [(p.x + d, p.y), (p.x, p.y + d)] {
                    if d.abs() > 1 && (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                        let at = (y as usize * w + x as usize) * 3;
                        out[at..at + 3].copy_from_slice(&[0xFF, 0, 0]);
                    }
                }
            }
        }
        (w as u32, h as u32, out)
    }

    pub fn take_audio(&mut self) -> Vec<f32> {
        self.sys.sound.take()
    }

    pub fn battery_ram(&self) -> Option<&[u8]> {
        self.sys.cart.battery_ram()
    }

    pub fn set_battery_ram(&mut self, data: &[u8]) {
        self.sys.cart.set_battery_ram(data);
    }

    /// Side-effect-free read of a named memory space: `main` (the CPU's), `vram`, `cram` (palette bytes, two a colour).
    pub fn peek_space(&self, space: &str, addr: u64) -> Option<u8> {
        let a = addr as usize;
        match space {
            "main" => Some(self.sys.peek(addr as u16)),
            "vram" => Some(self.sys.vdp.vram()[a & 0x3FFF]),
            "cram" => Some(self.sys.vdp.cram()[(a >> 1) & 31].to_le_bytes()[a & 1]),
            // past the end of a smaller cartridge: open bus
            "rom" => Some(self.sys.cart.rom().get(a).copied().unwrap_or(0xFF)),
            "sram" => Some(self.sys.cart.ram.get(a).copied().unwrap_or(0xFF)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
