//! The 68000's side of the board: ROM, work RAM, the video RAM, the CPS-A and CPS-B registers, the controls and the
//! sound latches or the memory it shares with the QSound side (facts C3-C9 and C52-C57).

use std::sync::Arc;

use cps_video::Chips;
use eeprom_93c46::Eeprom93c46;
use m68k::{BusFault, FunctionCode, IackResponse, Size};
use m68000_irq::BusCycles;
use serde::{Deserialize, Serialize};

use crate::config::{Config, Extra, NO_PORT, SoundBoard};
use crate::controls::{Action, Controls};
use crate::timekeeper::{self, Timekeeper};

pub(crate) const RAM: usize = 0x1_0000;
/// Words of object RAM.
pub(crate) const OBJECTS: usize = 0x400;
/// Bytes of each of the two memories the QSound side's Z80 shares.
const SHARED: usize = cps_qsound::SHARED;
/// What Forgotten Worlds' dials count in a frame while a key turns them, and the counter's bits.
const DIAL_STEP: u16 = 20;
const DIAL: u16 = 0xFFF;
/// The interrupts, as indices of `Bus::requests`.
pub(crate) const VERTICAL_BLANK: usize = 0;
pub(crate) const RASTER: usize = 1;

/// The raster interrupt's counters, which only one CPS1 board has wired (fact C56, like P4 on the CPS2 boards).
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Raster {
    pub(crate) counters: [u16; 2],
    pub(crate) reloads: [u16; 2],
    /// Pairs of pixels from the start of a line to its interrupt.
    pub(crate) x: u16,
}

/// What a B-board has besides the ordinary parts.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Device {
    Eeprom(Eeprom93c46),
    /// The positions of the two dials and where each was when the game last set its counter to 0.
    Dials {
        at: [u16; 2],
        zero: [u16; 2],
    },
    Marine {
        clock: Timekeeper,
        raster: Raster,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    #[serde(skip)]
    rom: Arc<[u8]>,
    pub(crate) ram: Vec<u8>,
    pub(crate) chips: Chips,
    /// The sprite list the next picture shows, copied at the vertical blank.
    pub(crate) objects: Vec<u16>,
    pub(crate) latches: [u8; 2],
    /// The latches have changed since this was last cleared.
    #[serde(skip)]
    pub(crate) new_command: bool,
    /// The memory the Z80 of a QSound side has at $C000 and at $F000; empty on the other boards.
    pub(crate) shared: [Vec<u8>; 2],
    pub(crate) device: Option<Device>,
    /// The coin slots the game has shut, a bit for each: a coin put in one is not seen.
    coin_lockout: u8,
    /// The clocks the interrupts were asked for at.
    pub(crate) requests: [Option<u64>; 2],
    pub(crate) cycles: BusCycles,
    /// The clock at which the scan line started.
    pub(crate) line_start: u64,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    /// The switches held on the four input ports: the system inputs, players 1 and 2, and what else a board has.
    #[serde(skip)]
    held: [u16; 4],
    /// The keys that turn the dials to the left and to the right, and the position of the handle.
    #[serde(skip)]
    turning: [[bool; 2]; 2],
    #[serde(skip)]
    handle: u8,
    #[serde(skip)]
    controls: Option<Controls>,
    #[serde(skip, default = "open_dips")]
    pub(crate) dips: [u8; 3],
    /// The CPS-B register that answers with the chip's number.
    #[serde(skip)]
    id: (usize, u16),
    #[serde(skip)]
    palette_control: usize,
    /// Where the CPS-B chip answers, where it reads the kicks, and its multiplier's registers.
    #[serde(skip)]
    cps_b_at: u32,
    #[serde(skip)]
    ports: [usize; 3],
    #[serde(skip)]
    multiply: Option<[usize; 4]>,
    #[serde(skip)]
    eeprom_at: u32,
    /// The sound ROM, on the boards whose 68000 reads it.
    #[serde(skip)]
    sound_rom: Option<Arc<Vec<u8>>>,
}

/// The big-endian word at a byte offset; 0 past the end.
#[inline(always)]
fn pair(memory: &[u8], at: usize) -> u16 {
    match memory.get(at..at + 2) {
        Some(b) => u16::from_be_bytes([b[0], b[1]]),
        None => 0,
    }
}

fn open_dips() -> [u8; 3] {
    [0xFF; 3]
}

impl Bus {
    pub(crate) fn new(rom: Arc<Vec<u8>>, config: &Config) -> Bus {
        let qsound = config.sound != SoundBoard::Fm;
        let mut eeprom_at = u32::MAX;
        let device = match config.extra {
            Extra::Pang3 => {
                eeprom_at = 0x80_017A;
                Some(Device::Eeprom(Eeprom93c46::new(config.clock_hz)))
            }
            Extra::Marine => Some(Device::Marine {
                clock: Timekeeper::new(),
                raster: Raster {
                    counters: [0; 2],
                    reloads: [0x1FF; 2],
                    x: 0,
                },
            }),
            Extra::Nothing if qsound => {
                eeprom_at = 0xF1_C006;
                Some(Device::Eeprom(Eeprom93c46::bytewide(config.clock_hz)))
            }
            Extra::Nothing if config.controls == Controls::Dials => Some(Device::Dials {
                at: [0; 2],
                zero: [0; 2],
            }),
            Extra::Nothing => None,
        };
        Bus {
            rom: rom.as_slice().into(),
            ram: vec![0; RAM],
            chips: Chips::default(),
            objects: vec![0; OBJECTS],
            latches: [0; 2],
            new_command: false,
            shared: [(); 2].map(|()| vec![0; if qsound { SHARED } else { 0 }]),
            device,
            coin_lockout: 0,
            held: [0; 4],
            turning: [[false; 2]; 2],
            handle: 0,
            controls: Some(config.controls),
            eeprom_at,
            sound_rom: None,
            cps_b_at: config.cps_b_at,
            ports: config.ports,
            multiply: config.cps_b.multiply,
            requests: [None; 2],
            cycles: BusCycles::default(),
            line_start: 0,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            dips: open_dips(),
            id: config.cps_b.id,
            palette_control: config.cps_b.palette_control,
        }
    }

    /// Takes what a loaded state does not carry from the bus of the running board.
    pub(crate) fn attach(&mut self, other: &Bus) {
        self.rom = other.rom.clone();
        self.id = other.id;
        self.palette_control = other.palette_control;
        self.cps_b_at = other.cps_b_at;
        self.ports = other.ports;
        self.eeprom_at = other.eeprom_at;
        self.sound_rom = other.sound_rom.clone();
        self.controls = other.controls;
        self.multiply = other.multiply;
        self.held = other.held;
        self.turning = other.turning;
        self.handle = other.handle;
        self.dips = other.dips;
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    /// Whether a loaded state is one that `other`, the running board's bus, can be in at `clock`.
    pub(crate) fn fits(&self, other: &Bus, clock: u64) -> bool {
        let device = match (&self.device, &other.device) {
            (None, None) => true,
            (Some(Device::Eeprom(new)), Some(Device::Eeprom(_))) => {
                let width = if other.has_sound_ram() { 8 } else { 16 };
                new.valid(width, clock)
            }
            (Some(Device::Dials { .. }), Some(Device::Dials { .. })) => true,
            (Some(Device::Marine { raster, .. }), Some(Device::Marine { .. })) => raster.x <= 0xFF,
            _ => false,
        };
        device
            && self.ram.len() == RAM
            && self.chips.fits()
            && self.objects.len() == OBJECTS
            && std::iter::zip(&self.shared, &other.shared).all(|(a, b)| a.len() == b.len())
    }

    fn has_sound_ram(&self) -> bool {
        !self.shared[0].is_empty()
    }

    /// Lets the 68000 read the sound ROM.
    pub(crate) fn show_sound_rom(&mut self, rom: Arc<Vec<u8>>) {
        self.sound_rom = Some(rom);
    }

    /// Presses or releases a control; `false` for a name the cabinet does not have.
    pub(crate) fn set_key(&mut self, key: &str, down: bool) -> bool {
        match self.controls.and_then(|controls| controls.find(key)) {
            Some(Action::Switch(port, bit)) => {
                let held = &mut self.held[port];
                *held = *held & !(1 << bit) | u16::from(down) << bit;
            }
            Some(Action::Dial(player, right)) => {
                self.turning[player][usize::from(right)] = down;
            }
            Some(Action::Handle(on)) if down => {
                self.handle = self.handle.wrapping_add(if on { 1 } else { 3 }) & 3;
            }
            Some(Action::Handle(_)) => {}
            None => return false,
        }
        true
    }

    /// Turns the dials whose keys are held, once a frame.
    pub(crate) fn turn_dials(&mut self) {
        if let Some(Device::Dials { at, .. }) = &mut self.device {
            for (at, [left, right]) in at.iter_mut().zip(self.turning) {
                let step = DIAL_STEP * u16::from(right);
                *at = at.wrapping_add(step.wrapping_sub(DIAL_STEP * u16::from(left)));
            }
        }
    }

    /// What input port `n` reads: a closed switch, or a coin in an open slot, is 0.
    fn port(&self, n: usize) -> u16 {
        let shut = match n {
            0 if self.controls != Some(Controls::Console) => u16::from(self.coin_lockout & 3),
            2 | 3 if self.controls.is_some_and(|c| usize::from(c.players()) > n) => {
                u16::from(self.coin_lockout >> n & 1) << 6
            }
            _ => 0,
        };
        let read = !(self.held[n] & !shut);
        match n {
            // the handle's positions, one bit changing at a time
            1 if self.controls == Some(Controls::Handle) => {
                read & !3 | [0, 1, 3, 2][usize::from(self.handle & 3)]
            }
            1 => read,
            _ => read & 0xFF,
        }
    }

    fn is_cps_b(&self, addr: u32) -> bool {
        (self.cps_b_at..self.cps_b_at + 0x40).contains(&addr)
    }

    /// A register of the CPS-B chip, by its offset in bytes.
    fn cps_b_read(&self, offset: usize) -> u16 {
        if offset == self.id.0 {
            return self.id.1;
        }
        if let Some([a, b, low, high]) = self.multiply {
            let product = u32::from(self.chips.cps_b[a / 2]) * u32::from(self.chips.cps_b[b / 2]);
            if offset == low {
                return product as u16;
            }
            if offset == high {
                return (product >> 16) as u16;
            }
        }
        if offset == self.ports[0] {
            return self.port(2);
        }
        if offset == self.ports[1] {
            return self.port(3);
        }
        match (&self.device, offset) {
            (Some(Device::Marine { raster, .. }), 0x0E) => {
                // a pair of pixels of 8 MHz is 2.5 clocks
                let pair = (self.cycles.now().saturating_sub(self.line_start) * 2 / 5) as u16;
                raster.x.wrapping_sub(pair) << 1 & 0x1FE | self.chips.cps_b[offset / 2] & 1
            }
            (Some(Device::Marine { raster, .. }), 0x10 | 0x12) => {
                raster.counters[(offset / 2) & 1] & 0x1FF
            }
            _ => 0xFFFF,
        }
    }

    /// The word at an even address, without side effects.
    #[inline(always)]
    pub(crate) fn word(&self, addr: u32) -> u16 {
        let at = addr as usize & 0xFF_FFFE;
        // nearly every access is one of these two
        match at {
            0x00_0000..=0x3F_FFFF => pair(&self.rom, at),
            0xFF_0000.. => pair(&self.ram, at - 0xFF_0000),
            _ => self.other_word(at as u32),
        }
    }

    /// The word at an even address outside ROM and work RAM.
    #[inline(never)]
    fn other_word(&self, addr: u32) -> u16 {
        let at = addr as usize;
        match addr {
            // player 2 in the high byte, player 1 in the low one; a pressed control reads 0
            0x80_0000..=0x80_0007 => self.port(1),
            0x80_0018..=0x80_001F => {
                let value = match (addr >> 1) & 3 {
                    0 => self.port(0),
                    n => u16::from(self.dips[n as usize - 1]),
                };
                value << 8 | 0xFF
            }
            a if a == self.eeprom_at => match &self.device {
                Some(Device::Eeprom(chip)) => u16::from(chip.output(self.cycles.now())),
                _ => 0,
            },
            a if self.is_cps_b(a) => self.cps_b_read(at & 0x3E),
            0x90_0000..=0x92_FFFF => pair(&self.chips.gfx_ram, at - 0x90_0000),
            // the counters of the dials, 8 bits and then 4
            0x80_0052 | 0x80_0054 | 0x80_005A | 0x80_005C => match &self.device {
                Some(Device::Dials { at: now, zero }) => {
                    let n = usize::from(addr & 8 != 0);
                    let count = now[n].wrapping_sub(zero[n]) & DIAL;
                    if addr & 4 == 0 {
                        count & 0xFF
                    } else {
                        count >> 8
                    }
                }
                _ => 0,
            },
            0xF0_0000..=0xF0_FFFF => match &self.sound_rom {
                Some(rom) => 0xFF00 | u16::from(rom[(at - 0xF0_0000) / 2]),
                None => 0,
            },
            0xF1_8000..=0xF1_9FFF | 0xF1_E000..=0xF1_FFFF if self.has_sound_ram() => {
                0xFF00 | u16::from(self.shared[at >> 14 & 1][at / 2 % SHARED])
            }
            0xF1_C000 if self.has_sound_ram() => self.port(2),
            0xF1_C002 if self.has_sound_ram() => self.port(3),
            _ => 0,
        }
    }

    pub(crate) fn poke(&mut self, addr: u32, value: u8) -> bool {
        if !matches!(addr, 0x90_0000..=0x92_FFFF | 0xFF_0000..=0xFF_FFFF) {
            return false;
        }
        let shift = if addr & 1 == 0 { 8 } else { 0 };
        self.put(addr, u16::from(value) << shift, 0x00FF << shift);
        // the last 64 KB of the video RAM's window have no memory behind them
        self.word(addr).to_be_bytes()[(addr & 1) as usize] == value
    }

    #[cfg(feature = "debug")]
    fn log_write(&mut self, addr: u32, size: Size, value: u32) {
        use crate::{LOG_CPS_A, LOG_CPS_B, LOG_EEPROM, LOG_IO};
        let chip = match addr & 0xFF_FFFE {
            a if a == self.eeprom_at => LOG_EEPROM,
            0x80_0100..=0x80_013F => LOG_CPS_A,
            a if self.is_cps_b(a) => LOG_CPS_B,
            0x80_0000..=0x80_01FF | 0xF1_C000..=0xF1_C00F => LOG_IO,
            _ => return,
        };
        let value = if size == Size::Byte {
            value & 0xFF
        } else {
            value & 0xFFFF
        };
        self.write_log.push(chip, self.cycles.now(), addr, value);
    }

    /// Writes the bytes `mask` selects of the word at an even address.
    fn put(&mut self, addr: u32, value: u16, mask: u16) {
        let at = addr as usize & !1;
        let store = |m: &mut [u8], at: usize| {
            let old = u16::from_be_bytes([m[at], m[at + 1]]);
            m[at..at + 2].copy_from_slice(&(old & !mask | value & mask).to_be_bytes());
        };
        let merge = |r: &mut u16| *r = *r & !mask | value & mask;
        match addr & 0xFF_FFFE {
            // bits 10 and 11 open the two coin slots
            0x80_0030..=0x80_0037 if mask & 0xFF00 != 0 => {
                self.coin_lockout = self.coin_lockout & !3 | (!value >> 10) as u8 & 3;
            }
            0x80_0100..=0x80_013F => {
                let register = (at >> 1) & 31;
                self.chips
                    .write_cps_a(register, value, mask, self.palette_control);
            }
            a if self.cps_b_at <= a && a < self.cps_b_at + 0x40 => {
                let register = &mut self.chips.cps_b[(at >> 1) & 31];
                merge(register);
                let value = *register;
                self.cps_b_written(at & 0x3E, value, mask);
            }
            0x80_0180..=0x80_0187 => {
                let command = if mask & 0x00FF != 0 {
                    value as u8
                } else {
                    (value >> 8) as u8
                };
                self.new_command |= self.latches[0] != command;
                self.latches[0] = command;
            }
            0x80_0188..=0x80_018F if mask & 0x00FF != 0 => {
                self.new_command |= self.latches[1] != value as u8;
                self.latches[1] = value as u8;
            }
            0x90_0000..=0x92_FFFF => self.chips.write_ram(at - 0x90_0000, value, mask),
            0xFF_0000..=0xFF_FFFF => {
                let at = at - 0xFF_0000;
                if let Some(register) = timekeeper::register(at + 1)
                    && let Some(Device::Marine { clock, .. }) = &mut self.device
                    && mask & 0x00FF != 0
                {
                    clock.write(&mut self.ram, register, value as u8);
                }
                store(&mut self.ram, at);
            }
            0x80_0040 | 0x80_0048 if mask & 0x00FF != 0 => {
                if let Some(Device::Dials { at: now, zero }) = &mut self.device {
                    let n = usize::from(addr & 8 != 0);
                    zero[n] = now[n];
                }
            }
            0xF1_8000..=0xF1_9FFF | 0xF1_E000..=0xF1_FFFF
                if mask & 0x00FF != 0 && self.has_sound_ram() =>
            {
                self.shared[at >> 14 & 1][at / 2 % SHARED] = value as u8;
            }
            0xF1_C004 if mask & 0x00FF != 0 => self.open_later_slots(value >> 1, value >> 3),
            0xF1_C006 if mask & 0x00FF != 0 => self.write_eeprom(value),
            _ => {}
        }
    }

    /// Bit 0 of each value opens the coin slot of player 3 and of player 4.
    fn open_later_slots(&mut self, third: u16, fourth: u16) {
        let open = (third & 1) << 2 | (fourth & 1) << 3;
        self.coin_lockout = self.coin_lockout & 3 | (!open & 0xC) as u8;
    }

    fn write_eeprom(&mut self, value: u16) {
        if let Some(Device::Eeprom(chip)) = &mut self.device {
            let line = |bit: u16| value >> bit & 1 != 0;
            chip.set_lines(line(7), line(6), line(0), self.cycles.now());
        }
    }

    /// What else happens when a register of the CPS-B chip takes a value.
    fn cps_b_written(&mut self, offset: usize, value: u16, mask: u16) {
        if self.ports[2] != NO_PORT && offset == self.ports[2] && mask & 0x00FF != 0 {
            // Mercs has one slot more, on another bit
            if self.id == (0x20, 0x0402) {
                self.open_later_slots(value, 0);
            } else {
                self.open_later_slots(value >> 1, value >> 3);
            }
        }
        if self.cps_b_at + offset as u32 == self.eeprom_at && mask & 0x00FF != 0 {
            self.write_eeprom(value);
        }
        if let Some(Device::Marine { raster, .. }) = &mut self.device {
            match offset {
                0x0E => raster.x = value >> 1 & 0xFF,
                0x10 | 0x12 => {
                    let n = (offset / 2) & 1;
                    raster.reloads[n] = value & 0x1FF;
                    if value & 0x8000 != 0 {
                        raster.counters[n] = raster.reloads[n];
                    }
                }
                _ => {}
            }
        }
    }

    /// The cabinet's test switch: bit 6 of the system inputs (C6).
    pub(crate) fn set_test_switch(&mut self, on: bool) {
        if self.controls != Some(Controls::Console) {
            self.held[0] = self.held[0] & !0x40 | u16::from(on) << 6;
        }
    }
}

impl m68k::Bus for Bus {
    #[cfg(feature = "debug")]
    write_log::note_program_operands!();

    fn read(&mut self, addr: u32, size: Size, _fc: FunctionCode) -> Result<u32, BusFault> {
        #[cfg(feature = "debug")]
        if _fc.0 & 3 != 2 {
            write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        }
        self.cycles.access();
        let word = self.word(addr);
        Ok(u32::from(match size {
            Size::Byte if addr & 1 == 0 => word >> 8,
            Size::Byte => word & 0xFF,
            _ => word,
        }))
    }

    fn write(
        &mut self,
        addr: u32,
        size: Size,
        value: u32,
        _fc: FunctionCode,
    ) -> Result<(), BusFault> {
        self.cycles.access();
        #[cfg(feature = "debug")]
        self.log_write(addr, size, value);
        let value = value as u16;
        match size {
            Size::Byte if addr & 1 == 0 => self.put(addr, value << 8, 0xFF00),
            Size::Byte => self.put(addr, value & 0xFF, 0x00FF),
            _ => self.put(addr, value, 0xFFFF),
        }
        Ok(())
    }

    fn sync(&mut self, internal_clocks: u32) {
        self.cycles.internal(internal_clocks);
    }

    /// The acknowledge cycle drops the requests (C7).
    fn iack(&mut self, _level: u8) -> IackResponse {
        self.requests = [None; 2];
        IackResponse::Autovector
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus(game: &str) -> Bus {
        let config = crate::config::config(game).unwrap();
        Bus::new(Arc::new(vec![0; 2]), &config)
    }

    #[test]
    fn a_dial_counts_from_where_the_game_set_it_to_0() {
        let mut bus = bus("forgottn");
        assert!(bus.set_key("Dial2Left", true));
        bus.turn_dials();
        let count = |bus: &Bus| bus.word(0x80_005C) << 8 | bus.word(0x80_005A);
        assert_eq!(count(&bus), 0x1000 - DIAL_STEP);
        bus.put(0x80_0048, 0, 0x00FF);
        assert_eq!(count(&bus), 0);
        bus.turn_dials();
        assert_eq!((count(&bus), bus.word(0x80_0052)), (0x1000 - DIAL_STEP, 0));
    }

    #[test]
    fn the_later_players_have_their_own_ports_and_slots() {
        let mut bus = bus("captcomm");
        assert!(bus.set_key("Joy3Up", true) && bus.set_key("Coin4", true));
        assert_eq!((bus.word(0x80_0176), bus.word(0x80_0178)), (0xF7, 0xBF));
        // slot 3 open and slot 4 shut
        bus.put(0x80_0174, 0x0002, 0xFFFF);
        assert_eq!(bus.word(0x80_0178), 0xFF);
        let mut bus = super::tests::bus("slammast");
        assert!(bus.set_key("Joy4A", true));
        assert_eq!((bus.word(0xF1_C000), bus.word(0xF1_C002)), (0xFF, 0xEF));
        // the two memories shared with the Z80
        bus.put(0xF1_8002, 0x1234, 0xFFFF);
        bus.put(0xF1_FFFE, 0x0056, 0x00FF);
        assert_eq!((bus.shared[0][1], bus.shared[1][0xFFF]), (0x34, 0x56));
        assert_eq!(bus.word(0xF1_FFFE), 0xFF56);
    }

    #[test]
    fn the_handle_turns_through_four_positions() {
        let mut bus = bus("mpumpkin");
        let read = |bus: &Bus| bus.word(0x80_0000);
        assert_eq!(read(&bus), 0xFFFC);
        let turn = |bus: &mut Bus, key| {
            bus.set_key(key, true);
            bus.set_key(key, false);
            read(bus) & 3
        };
        assert_eq!([(); 4].map(|()| turn(&mut bus, "Joy1Right")), [1, 3, 2, 0]);
        assert_eq!(turn(&mut bus, "Joy1Left"), 2);
    }

    #[test]
    fn a_coin_put_in_a_shut_slot_is_not_seen() {
        let mut bus = bus("willow");
        // both coins and a start button held
        for key in ["Coin1", "Coin2", "Start1"] {
            assert!(bus.set_key(key, true));
        }
        let held = |bus: &Bus| !(bus.word(0x80_0018) >> 8) as u8;
        assert_eq!(held(&bus), 0x13);
        bus.put(0x80_0030, 0x0000, 0xFF00);
        assert_eq!(held(&bus), 0x10);
        bus.put(0x80_0030, 0x0400, 0xFF00);
        assert_eq!(held(&bus), 0x11);
        // a write of the low byte alone changes nothing
        bus.put(0x80_0030, 0x0000, 0x00FF);
        assert_eq!(held(&bus), 0x11);
    }
    #[test]
    fn the_champion_editions_chip_multiplies_and_reads_the_kicks() {
        let mut bus = bus("sf2ce");
        bus.put(0x80_0140, 0x1234, 0xFFFF);
        bus.put(0x80_0142, 0x0100, 0xFFFF);
        assert_eq!((bus.word(0x80_0146), bus.word(0x80_0144)), (0x0012, 0x3400));
        assert!(bus.set_key("Joy1E", true) && bus.set_key("Joy2D", true));
        assert_eq!(bus.word(0x80_0176), 0x00ED);
        // the revisions of 910228 have the whole chip elsewhere
        let mut moved = super::tests::bus("sf2ee");
        assert_eq!(moved.word(0x80_01D0), 0x0408);
        moved.put(0x80_01DC, 0x1234, 0xFFFF);
        assert_eq!(moved.chips.cps_b[14], 0x1234);
        assert_eq!(moved.word(0x80_0150), 0);
    }
}
