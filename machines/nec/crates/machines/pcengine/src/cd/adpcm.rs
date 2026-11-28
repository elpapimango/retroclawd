//! The ADPCM block's RAM side: its 64 KB, the address latch, the read and write addresses, the length and the transfer
//! of records from the drive into it (fact D6, and the developer library's use of the registers, HUC in the facts file).
//! Playback (the MSM5205 decoding) comes in slice 5.

use serde::{Deserialize, Serialize};

pub const ADPCM_RAM: usize = 0x1_0000;

/// `$180D` bits (fact D6).
const SET_WR: u8 = 0x02;
const SET_RD: u8 = 0x08;
const SET_SZ: u8 = 0x10;
const RESET: u8 = 0x80;

#[derive(Clone, Serialize, Deserialize)]
pub struct Adpcm {
    ram: Vec<u8>,
    /// `$1808/$1809`: the address latch.
    latch: u16,
    read_addr: u16,
    write_addr: u16,
    length: u16,
    /// What a read of `$180A` gives: the byte fetched by the read before (the library discards the first read after
    /// setting the read address).
    read_buffer: u8,
    control: u8,
    rate: u8,
}

impl Default for Adpcm {
    fn default() -> Self {
        Self::new()
    }
}

impl Adpcm {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ram: vec![0; ADPCM_RAM],
            latch: 0,
            read_addr: 0,
            write_addr: 0,
            length: 0,
            read_buffer: 0,
            control: 0,
            rate: 0,
        }
    }

    /// A read of `$1808-$180F` (`reg` 8-15); `$180B` (DMA) and `$180F` (fade) are the unit's.
    pub fn read(&mut self, reg: u8) -> u8 {
        match reg {
            0x0A => {
                let v = self.read_buffer;
                self.read_buffer = self.ram[usize::from(self.read_addr)];
                self.read_addr = self.read_addr.wrapping_add(1);
                v
            }
            // status: nothing plays and no access is ever busy here (bits 0, 2, 3, 7, fact D6)
            0x0C => 0,
            0x0D => self.control,
            0x0E => self.rate,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x08 => self.latch = (self.latch & 0xFF00) | u16::from(v),
            0x09 => self.latch = (self.latch & 0x00FF) | u16::from(v) << 8,
            0x0A => self.dma_byte(v),
            0x0D => {
                let rising = v & !self.control;
                if v & RESET != 0 {
                    self.read_addr = 0;
                    self.write_addr = 0;
                    self.length = 0;
                }
                if rising & SET_WR != 0 {
                    self.write_addr = self.latch;
                }
                if rising & SET_RD != 0 {
                    self.read_addr = self.latch;
                }
                if rising & SET_SZ != 0 {
                    self.length = self.latch;
                }
                self.control = v;
            }
            0x0E => self.rate = v,
            _ => {}
        }
    }

    /// A byte into the RAM at the write address (a write of `$180A`, or a record byte the transfer from the drive brings).
    pub fn dma_byte(&mut self, v: u8) {
        self.ram[usize::from(self.write_addr)] = v;
        self.write_addr = self.write_addr.wrapping_add(1);
    }

    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// Brings playback up to date (slice 5).
    pub fn run(&mut self, _master: u32) {}

    /// The interrupt bits playback raises (slice 5).
    #[must_use]
    pub fn irq_bits(&self) -> u8 {
        0
    }

    #[must_use]
    pub fn length(&self) -> u16 {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(a: &mut Adpcm, bit: u8, addr: u16) {
        a.write(0x08, addr as u8);
        a.write(0x09, (addr >> 8) as u8);
        a.write(0x0D, bit);
        a.write(0x0D, 0);
    }

    #[test]
    fn the_ram_is_written_and_read_through_the_address_registers() {
        let mut a = Adpcm::new();
        set(&mut a, SET_WR, 0x1234);
        for v in [1u8, 2, 3] {
            a.write(0x0A, v);
        }
        set(&mut a, SET_RD, 0x1234);
        a.read(0x0A); // the first read gives the old buffer
        assert_eq!([a.read(0x0A), a.read(0x0A), a.read(0x0A)], [1, 2, 3]);
    }

    #[test]
    fn dma_from_the_drive_fills_the_ram() {
        let mut a = Adpcm::new();
        set(&mut a, SET_WR, 0xFFFE);
        for v in [7u8, 8, 9] {
            a.dma_byte(v);
        }
        assert_eq!((a.ram()[0xFFFE], a.ram()[0xFFFF], a.ram()[0]), (7, 8, 9));
    }

    #[test]
    fn set_length_takes_the_latch() {
        let mut a = Adpcm::new();
        set(&mut a, SET_SZ, 0x8000);
        assert_eq!(a.length(), 0x8000);
    }
}
