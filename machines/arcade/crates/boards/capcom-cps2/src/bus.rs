//! The 68000's side of the board: the encrypted ROM, RAM, object RAM, the CPS-A and CPS-B registers with the raster
//! counters, the controls and the EEPROM (facts P3-P15).

use std::sync::Arc;

use cps_video::Chips;
use eeprom_93c46::Eeprom93c46;
use m68k::{BusFault, FunctionCode, IackResponse, Size};
use m68000_irq::BusCycles;
use serde::{Deserialize, Serialize};

use crate::config::Controls;
use crate::{CLOCK, LINE, MASTER_HZ, PIXEL};

pub(crate) const RAM: usize = 0x1_0000;
/// The memory at $660000 and the word after it.
const EXTRA_RAM: usize = 0x4002;
/// Bytes of one bank of object RAM.
pub(crate) const OBJECT_BANK: usize = 0x2000;

/// CPS-B registers, in bytes (P4, P14).
pub(crate) mod cps_b {
    pub const FACTORS: [usize; 2] = [0x00, 0x02];
    pub const PRODUCT: [usize; 2] = [0x04, 0x06];
    pub const RASTER_X: usize = 0x0E;
    pub const RASTER_LINES: [usize; 2] = [0x10, 0x12];
    pub const LAYER_CONTROL: usize = 0x26;
    pub const PALETTE_CONTROL: usize = 0x30;
    pub const ENABLE: [u16; 3] = [0x02, 0x04, 0x08];
}

/// The object output registers, as word indices (P7).
pub(crate) mod output {
    pub const PRIORITY: usize = 2;
    pub const X_OFFSET: usize = 4;
    pub const Y_OFFSET: usize = 5;
}

/// The raster interrupt's counters (P4).
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Raster {
    pub counters: [u16; 2],
    pub reloads: [u16; 2],
    /// Pixel pairs from the start of a line to the interrupt.
    pub x: u16,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Bus {
    /// The ROM as data reads see it, and as program fetches do.
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    #[serde(skip)]
    program: Arc<Vec<u8>>,
    pub(crate) ram: Vec<u8>,
    extra_ram: Vec<u8>,
    /// The memory shared with the Z80, at even and odd addresses of the Z80 alike.
    pub(crate) shared: Vec<u8>,
    pub(crate) chips: Chips,
    pub(crate) output: [u16; 6],
    objects: Vec<u8>,
    /// Which bank of the object RAM is at $700000 and is shown.
    object_bank: bool,
    pub(crate) raster: Raster,
    pub(crate) eeprom: Eeprom93c46,
    /// The 68000 lets the Z80 run.
    pub(crate) z80_runs: bool,
    /// The coin slots that are shut, in the bits of the inputs.
    shut: u16,
    /// The times the vertical blank and the raster interrupt were asked for, in 68000 clocks.
    pub(crate) requests: [Option<u64>; 2],
    pub(crate) cycles: BusCycles,
    /// When the line running began, in master clocks.
    pub(crate) line_start: u64,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    /// The three input ports, 1 for a control held, and the lines that read 0 with nothing connected.
    #[serde(skip)]
    pub(crate) held: [u16; 3],
    /// The bits of the third port that are coin slots.
    #[serde(skip)]
    pub(crate) coins: u16,
}

fn word_of(memory: &[u8], at: usize) -> u16 {
    match memory.get(at..at + 2) {
        Some(b) => u16::from_be_bytes([b[0], b[1]]),
        None => 0,
    }
}

fn store(memory: &mut [u8], at: usize, value: u16, mask: u16) {
    if let Some(bytes) = memory.get_mut(at..at + 2) {
        let old = u16::from_be_bytes([bytes[0], bytes[1]]);
        bytes.copy_from_slice(&(old & !mask | value & mask).to_be_bytes());
    }
}

impl Bus {
    pub(crate) fn new(rom: Arc<Vec<u8>>, program: Arc<Vec<u8>>, controls: Controls) -> Bus {
        Bus {
            rom,
            program,
            ram: vec![0; RAM],
            extra_ram: vec![0; EXTRA_RAM],
            shared: vec![0; cps_qsound::SHARED],
            chips: Chips::default(),
            output: [0; 6],
            objects: vec![0; 2 * OBJECT_BANK],
            object_bank: false,
            raster: Raster {
                counters: [0; 2],
                reloads: [0x1FF; 2],
                x: 0,
            },
            eeprom: Eeprom93c46::new(MASTER_HZ),
            z80_runs: true,
            shut: 0,
            requests: [None; 2],
            cycles: BusCycles::default(),
            line_start: 0,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            held: controls.always_held(),
            coins: controls.coins(),
        }
    }

    /// Takes what a loaded state does not carry from the bus of the running board.
    pub(crate) fn attach(&mut self, other: &Bus) {
        self.rom = other.rom.clone();
        self.program = other.program.clone();
        self.held = other.held;
        self.coins = other.coins;
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    pub(crate) fn fits(&self, now: u64) -> bool {
        self.ram.len() == RAM
            && self.extra_ram.len() == EXTRA_RAM
            && self.shared.len() == cps_qsound::SHARED
            && self.chips.fits()
            && self.objects.len() == 2 * OBJECT_BANK
            && self.eeprom.valid(16, now)
    }

    /// The bank of object RAM the next picture's sprites come from.
    pub(crate) fn shown_objects(&self) -> &[u8] {
        &self.objects[self.object_at(false)..][..OBJECT_BANK]
    }

    /// Where a bank of object RAM is: the one at $700000, or the `other`.
    fn object_at(&self, other: bool) -> usize {
        usize::from(self.object_bank ^ other) * OBJECT_BANK
    }

    fn time(&self) -> u64 {
        self.cycles.now() * CLOCK
    }

    fn cps_b_read(&self, offset: usize) -> u16 {
        let register = |at: usize| self.chips.cps_b[at / 2];
        let product =
            || u32::from(register(cps_b::FACTORS[0])) * u32::from(register(cps_b::FACTORS[1]));
        if offset == cps_b::PRODUCT[0] {
            product() as u16
        } else if offset == cps_b::PRODUCT[1] {
            (product() >> 16) as u16
        } else if offset == cps_b::RASTER_X {
            let pair = self.time().saturating_sub(self.line_start) % LINE / PIXEL / 2;
            self.raster.x.wrapping_sub(pair as u16) << 1 & 0x1FE | register(offset) & 1
        } else if let Some(n) = cps_b::RASTER_LINES.iter().position(|&at| at == offset) {
            self.raster.counters[n]
        } else {
            0xFFFF
        }
    }

    fn cps_b_write(&mut self, offset: usize, value: u16, mask: u16) {
        let register = &mut self.chips.cps_b[offset / 2];
        *register = *register & !mask | value & mask;
        let value = *register;
        if offset == cps_b::RASTER_X {
            self.raster.x = value >> 1 & 0xFF;
        } else if let Some(n) = cps_b::RASTER_LINES.iter().position(|&at| at == offset) {
            self.raster.reloads[n] = value & 0x1FF;
            if value & 0x8000 != 0 {
                self.raster.counters[n] = value & 0x1FF;
            }
        }
    }

    /// The word at an even address as a data access reads it, without side effects.
    pub(crate) fn word(&self, addr: u32) -> u16 {
        let at = addr as usize & 0xFF_FFFE;
        match at {
            0x00_0000..=0x3F_FFFF => word_of(&self.rom, at),
            0xFF_0000..=0xFF_FFFF => word_of(&self.ram, at - 0xFF_0000),
            0x90_0000..=0x92_FFFF => word_of(&self.chips.gfx_ram, at - 0x90_0000),
            0x40_0000..=0x40_000B => self.output[(at - 0x40_0000) / 2],
            0x61_8000..=0x61_9FFF => 0xFF00 | u16::from(self.shared[(at - 0x61_8000) / 2]),
            0x66_0000..=0x66_4001 => word_of(&self.extra_ram, at - 0x66_0000),
            0x70_8000..=0x70_FFFF => {
                word_of(&self.objects, self.object_at(true) + at % OBJECT_BANK)
            }
            0x80_0140..=0x80_017F | 0x80_4140..=0x80_417F => self.cps_b_read(at & 0x3E),
            0x80_4000 => !self.held[0],
            0x80_4010 => !self.held[1],
            0x80_4020 => {
                let held = self.held[2] & !(self.shut & self.coins);
                !held & !1 | u16::from(self.eeprom.output(self.time()))
            }
            // the volume control turned all the way up
            0x80_4030 => 0xE021,
            0x80_40B0..=0x80_40B3 => 0xFFFF,
            _ => 0,
        }
    }

    /// The word at an even address as a program fetch reads it.
    pub(crate) fn program_word(&self, addr: u32) -> u16 {
        let at = addr as usize & 0xFF_FFFE;
        match at {
            0x00_0000..=0x3F_FFFF => word_of(&self.program, at),
            _ => self.word(addr),
        }
    }

    /// Writes a byte of RAM for a debugger; `false` anywhere else.
    pub(crate) fn poke(&mut self, addr: u32, value: u8) -> bool {
        let known = matches!(
            addr,
            0x61_8000..=0x61_9FFF | 0x66_0000..=0x66_4001 | 0x70_8000..=0x70_FFFF
                | 0x90_0000..=0x92_FFFF | 0xFF_0000..=0xFF_FFFF
        );
        if !known {
            return false;
        }
        let shift = if addr & 1 == 0 { 8 } else { 0 };
        self.put(addr, u16::from(value) << shift, 0x00FF << shift);
        // the high bytes of the shared memory's window have no memory behind them
        self.word(addr).to_be_bytes()[(addr & 1) as usize] == value
    }

    #[cfg(feature = "debug")]
    fn log_write(&mut self, addr: u32, size: Size, value: u32) {
        use crate::{LOG_CPS_A, LOG_CPS_B, LOG_EEPROM, LOG_IO, LOG_OBJECTS};
        let value = if size == Size::Byte {
            value & 0xFF
        } else {
            value & 0xFFFF
        };
        let chip = match addr & 0xFF_FFFE {
            0x40_0000..=0x40_000B | 0x80_40E0 => LOG_OBJECTS,
            0x80_0100..=0x80_013F | 0x80_4100..=0x80_413F => LOG_CPS_A,
            0x80_0140..=0x80_017F | 0x80_4140..=0x80_417F => LOG_CPS_B,
            // the high byte has the EEPROM's lines, the low one the coin slots and the Z80's reset
            0x80_4040 => {
                if size != Size::Byte {
                    self.write_log.push(LOG_IO, self.time(), addr, value);
                }
                if size == Size::Byte && addr & 1 != 0 {
                    LOG_IO
                } else {
                    LOG_EEPROM
                }
            }
            0x80_4000..=0x80_40FF => LOG_IO,
            _ => return,
        };
        self.write_log.push(chip, self.time(), addr, value);
    }

    /// Writes the bytes `mask` selects of the word at an even address.
    fn put(&mut self, addr: u32, value: u16, mask: u16) {
        let at = addr as usize & 0xFF_FFFE;
        let merge = |r: &mut u16| *r = *r & !mask | value & mask;
        match at {
            0xFF_0000..=0xFF_FFFF => store(&mut self.ram, at - 0xFF_0000, value, mask),
            0x90_0000..=0x92_FFFF => self.chips.write_ram(at - 0x90_0000, value, mask),
            0x40_0000..=0x40_000B => merge(&mut self.output[(at - 0x40_0000) / 2]),
            0x61_8000..=0x61_9FFF if mask & 0xFF != 0 => {
                self.shared[(at - 0x61_8000) / 2] = value as u8;
            }
            0x66_0000..=0x66_4001 => store(&mut self.extra_ram, at - 0x66_0000, value, mask),
            0x70_0000..=0x70_1FFF | 0x70_8000..=0x70_FFFF => {
                let bank = self.object_at(at >= 0x70_8000);
                store(&mut self.objects, bank + at % OBJECT_BANK, value, mask);
            }
            0x80_0100..=0x80_013F | 0x80_4100..=0x80_413F => {
                self.chips
                    .write_cps_a((at >> 1) & 31, value, mask, cps_b::PALETTE_CONTROL);
            }
            0x80_0140..=0x80_017F | 0x80_4140..=0x80_417F => {
                self.cps_b_write(at & 0x3E, value, mask);
            }
            0x80_4040 => {
                if mask & 0xFF00 != 0 {
                    let line = |bit: u16| value >> bit & 1 != 0;
                    let now = self.time();
                    self.eeprom.set_lines(line(14), line(13), line(12), now);
                }
                if mask & 0xFF != 0 {
                    self.z80_runs = value & 8 != 0;
                    self.shut = !value << 8 & 0xF000;
                }
            }
            0x80_40E0 if mask & 0xFF != 0 => self.object_bank = value & 1 != 0,
            _ => {}
        }
    }
}

impl m68k::Bus for Bus {
    #[cfg(feature = "debug")]
    write_log::note_program_operands!();

    fn read(&mut self, addr: u32, size: Size, fc: FunctionCode) -> Result<u32, BusFault> {
        #[cfg(feature = "debug")]
        if fc.0 & 3 != 2 {
            write_log::reads::note(addr, size.bytes(), 0xFF_FFFF);
        }
        self.cycles.access();
        let program = matches!(
            fc,
            FunctionCode::USER_PROGRAM | FunctionCode::SUPERVISOR_PROGRAM
        );
        let word = if program {
            self.program_word(addr)
        } else {
            self.word(addr)
        };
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

    /// The acknowledge cycle drops both requests (P3).
    fn iack(&mut self, _level: u8) -> IackResponse {
        self.requests = [None; 2];
        IackResponse::Autovector
    }
}
