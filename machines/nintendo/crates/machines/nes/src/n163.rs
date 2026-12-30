//! Mapper 19, Namco's 163 (and 129): PRG and CHR banks that can also be the console's nametable memory, an interrupt counter of CPU
//! cycles, and up to eight wavetable voices played from the chip's own 128 bytes of RAM. Written from the nesdev wiki.

use serde::{Deserialize, Serialize};

/// The chip's RAM, kept at the end of the cartridge's work RAM: a battery keeps both.
pub(crate) const RAM: usize = 0x80;

/// CPU cycles for one voice's turn.
const TURN: u8 = 15;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct N163 {
    prg: [u8; 3],
    /// Pattern banks (`$8000-$BFFF`), then the four nametables (`$C000-$DFFF`).
    chr: [u8; 12],
    /// `$E800` bits 6 and 7: the lower and upper pattern table cannot use nametable memory.
    chr_only: [bool; 2],
    counter: u16,
    enable: bool,
    pending: bool,
    /// `$F800`: work RAM protection, and the address of the chip's RAM with its automatic step.
    protect: u8,
    address: u8,
    silent: bool,
    turn: u8,
    voice: u8,
    levels: [i8; 8],
}

/// Where a PPU address leads.
pub(crate) enum Target {
    Chr(usize),
    /// An offset into the console's nametable memory.
    Ciram(usize),
}

impl N163 {
    pub(crate) fn read(&self, addr: u16, ram: &[u8]) -> Option<u8> {
        match addr & 0xF800 {
            0x4800 => Some(ram[usize::from(self.address & 0x7F)]),
            0x5000 => Some(self.counter as u8),
            0x5800 => Some((self.counter >> 8) as u8 | u8::from(self.enable) << 7),
            _ => None,
        }
    }

    fn step_address(&mut self) {
        if self.address & 0x80 != 0 {
            self.address = 0x80 | self.address.wrapping_add(1) & 0x7F;
        }
    }

    /// What reading `addr` changes.
    pub(crate) fn read_done(&mut self, addr: u16) {
        if addr & 0xF800 == 0x4800 {
            self.step_address();
        }
    }

    pub(crate) fn write(&mut self, addr: u16, v: u8, ram: &mut [u8]) {
        match addr & 0xF800 {
            0x4800 => {
                ram[usize::from(self.address & 0x7F)] = v;
                self.step_address();
            }
            0x5000 => {
                self.counter = self.counter & 0x7F00 | u16::from(v);
                self.pending = false;
            }
            0x5800 => {
                self.counter = self.counter & 0x00FF | u16::from(v & 0x7F) << 8;
                self.enable = v & 0x80 != 0;
                self.pending = false;
            }
            0x8000..=0xDFFF => self.chr[usize::from((addr - 0x8000) >> 11)] = v,
            0xE000 => {
                self.prg[0] = v & 0x3F;
                self.silent = v & 0x40 != 0;
            }
            0xE800 => {
                self.prg[1] = v & 0x3F;
                self.chr_only = [v & 0x40 != 0, v & 0x80 != 0];
            }
            0xF000 => self.prg[2] = v & 0x3F,
            0xF800 => {
                self.protect = v;
                self.address = v;
            }
            _ => {}
        }
    }

    /// Whether the work RAM byte at `$6000-$7FFF` takes a write: bits 0-3 protect 2 KiB each, and the high bits must be `$4x`.
    pub(crate) fn ram_writable(&self, addr: u16) -> bool {
        self.protect & 0xF0 == 0x40 && self.protect >> (addr >> 11 & 3) & 1 == 0
    }

    pub(crate) fn prg_bank(&self, slot: usize, banks: usize) -> usize {
        self.prg.get(slot).map_or(banks - 1, |&b| usize::from(b)) % banks
    }

    /// The PPU address `$0000-$2FFF`.
    pub(crate) fn target(&self, addr: u16) -> Target {
        let slot = usize::from(addr >> 10) % 12;
        let (bank, offset) = (usize::from(self.chr[slot]), usize::from(addr & 0x3FF));
        let ciram = bank >= 0xE0 && (slot >= 8 || !self.chr_only[slot / 4]);
        if ciram {
            Target::Ciram((bank & 1) * 0x400 + offset)
        } else {
            Target::Chr(bank * 0x400 + offset)
        }
    }

    pub(crate) fn irq(&self) -> bool {
        self.pending
    }

    /// One CPU cycle.
    pub(crate) fn tick(&mut self, ram: &mut [u8]) {
        if self.enable && self.counter < 0x7FFF {
            self.counter += 1;
            self.pending |= self.counter == 0x7FFF;
        }
        self.turn += 1;
        if self.turn < TURN {
            return;
        }
        self.turn = 0;
        if self.silent {
            return;
        }
        // the voices in use are the last ones; each takes its turn, from the last down
        let voice = usize::from(self.voice & 7);
        self.levels[voice] = play(&mut ram[0..RAM], voice);
        let first = 7 - (ram[0x7F] >> 4 & 7);
        self.voice = if self.voice <= first {
            7
        } else {
            self.voice - 1
        };
    }

    /// The mean of the voices in use, -120 to 105.
    pub(crate) fn sound(&self, ram: &[u8]) -> f64 {
        if self.silent {
            return 0.0;
        }
        let voices = usize::from(ram[0x7F] >> 4 & 7) + 1;
        let sum: i32 = self.levels[8 - voices..]
            .iter()
            .map(|&l| i32::from(l))
            .sum();
        f64::from(sum) / voices as f64
    }
}

/// Moves one voice on and gives its level: a four-bit sample about its middle times the volume.
fn play(ram: &mut [u8], voice: usize) -> i8 {
    let r = 0x40 + voice * 8;
    let byte = |n: usize| u32::from(ram[r + n]);
    let frequency = byte(0) | byte(2) << 8 | (byte(4) & 3) << 16;
    let length = (0x100 - (byte(4) & 0xFC)) << 16;
    let phase = (byte(1) | byte(3) << 8 | byte(5) << 16).wrapping_add(frequency) % length;
    let place = ((phase >> 16) + byte(6)) & 0xFF;
    let volume = (byte(7) & 0x0F) as i8;
    ram[r + 1] = phase as u8;
    ram[r + 3] = (phase >> 8) as u8;
    ram[r + 5] = (phase >> 16) as u8;
    let sample = ram[place as usize / 2] >> (4 * (place & 1)) & 0x0F;
    (sample as i8 - 8) * volume
}
