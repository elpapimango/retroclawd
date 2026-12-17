//! The two-wire serial EEPROM of a few Game Gear cartridges: a Xicor X24C01, 128 bytes (facts E1-E4).

use serde::{Deserialize, Serialize};

pub const BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    /// Waiting for a start condition.
    Idle,
    /// Taking in the word address and the read/write bit.
    Address,
    Write,
    Read,
}

/// A position in a transfer. Clock pulses 1-8 carry a byte, the ninth the acknowledge.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Eeprom {
    data: Vec<u8>,
    phase: Phase,
    scl: bool,
    sda: bool,
    /// What the chip puts on the data line while it is `driving`: `false` pulls it low.
    out: bool,
    /// The chip is answering (acknowledge or read data). Changes on falling clock edges only.
    driving: bool,
    clocks: u8,
    shift: u8,
    address: u8,
    /// Bytes of a page write, stored when the stop condition arrives.
    pending: Vec<(u8, u8)>,
    master_ack: bool,
    written: bool,
}

impl Default for Eeprom {
    fn default() -> Self {
        Self::new()
    }
}

impl Eeprom {
    pub fn new() -> Self {
        Self {
            data: vec![0xFF; BYTES],
            phase: Phase::Idle,
            scl: true,
            sda: true,
            out: true,
            driving: false,
            clocks: 0,
            shift: 0,
            address: 0,
            pending: Vec::new(),
            master_ack: false,
            written: false,
        }
    }

    /// The levels the console puts on the clock and data lines.
    pub fn set_lines(&mut self, scl: bool, sda: bool) {
        let (was_scl, was_sda) = (self.scl, self.sda);
        (self.scl, self.sda) = (scl, sda);
        if was_scl && scl {
            if was_sda && !sda {
                self.begin(Phase::Address);
                self.pending.clear();
            } else if !was_sda && sda {
                for &(at, value) in &self.pending {
                    self.data[usize::from(at)] = value;
                    self.written = true;
                }
                self.pending.clear();
                self.begin(Phase::Idle);
            }
        } else if !was_scl && scl {
            self.rise();
        } else if was_scl && !scl {
            self.fall();
        }
    }

    fn begin(&mut self, phase: Phase) {
        self.phase = phase;
        self.out = true;
        self.driving = false;
        self.clocks = 0;
        self.shift = 0;
    }

    fn rise(&mut self) {
        if self.phase == Phase::Idle || self.clocks >= 9 {
            return;
        }
        if self.clocks < 8 {
            self.shift = self.shift << 1 | u8::from(self.sda);
        } else {
            self.master_ack = !self.sda;
        }
        self.clocks += 1;
    }

    fn fall(&mut self) {
        match (self.phase, self.clocks) {
            (Phase::Idle, _) | (_, 0) => {}
            // The eighth bit is in: acknowledge it, or let go of the line for the console's acknowledge.
            (Phase::Address | Phase::Write, 8) => (self.out, self.driving) = (false, true),
            (Phase::Read, 8) => self.driving = false,
            (Phase::Address, 9) => {
                self.address = self.shift >> 1;
                if self.shift & 1 != 0 {
                    self.send_byte();
                } else {
                    self.begin(Phase::Write);
                }
            }
            (Phase::Write, 9) => {
                // only the two low address bits count up, so a page write stays in its four bytes (fact E3)
                self.pending.retain(|&(at, _)| at != self.address);
                self.pending.push((self.address, self.shift));
                self.address = self.address & !3 | (self.address + 1) & 3;
                self.begin(Phase::Write);
            }
            (Phase::Read, 9) => {
                if self.master_ack {
                    self.address = (self.address + 1) % BYTES as u8;
                    self.send_byte();
                } else {
                    self.begin(Phase::Idle);
                }
            }
            (Phase::Read, n) => self.out = self.data[usize::from(self.address)] >> (7 - n) & 1 != 0,
            _ => {}
        }
    }

    fn send_byte(&mut self) {
        self.begin(Phase::Read);
        self.out = self.data[usize::from(self.address)] & 0x80 != 0;
        self.driving = true;
    }

    /// The level of the data line as the console reads it: its own, unless the chip is answering.
    pub fn sda(&self) -> bool {
        if self.driving { self.out } else { self.sda }
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Restores contents saved earlier (a shorter or longer file fills what fits).
    pub fn set_data(&mut self, data: &[u8]) {
        let n = self.data.len().min(data.len());
        self.data[..n].copy_from_slice(&data[..n]);
    }

    /// Whether the game has stored anything: only then does it get a save file.
    pub fn written(&self) -> bool {
        self.written
    }

    pub fn check_state(&self) -> Result<(), String> {
        if self.data.len() != BYTES
            || usize::from(self.address) >= BYTES
            || self.clocks > 9
            || self.pending.iter().any(|&(at, _)| usize::from(at) >= BYTES)
        {
            return Err("the state's EEPROM is out of range".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(e: &mut Eeprom) {
        e.set_lines(false, true);
        e.set_lines(true, true);
        e.set_lines(true, false);
        e.set_lines(false, false);
    }

    fn stop(e: &mut Eeprom) {
        e.set_lines(false, false);
        e.set_lines(true, false);
        e.set_lines(true, true);
    }

    /// One clock with the console driving `bit`; returns the line while the clock is high.
    fn clock(e: &mut Eeprom, bit: bool) -> bool {
        e.set_lines(false, bit);
        e.set_lines(true, bit);
        let level = e.sda();
        e.set_lines(false, bit);
        level
    }

    /// Sends a byte and returns whether the chip acknowledged it.
    fn send(e: &mut Eeprom, byte: u8) -> bool {
        for i in (0..8).rev() {
            clock(e, byte >> i & 1 != 0);
        }
        !clock(e, true)
    }

    fn receive(e: &mut Eeprom, acknowledge: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            byte = byte << 1 | u8::from(clock(e, true));
        }
        clock(e, !acknowledge);
        byte
    }

    fn write(e: &mut Eeprom, address: u8, bytes: &[u8]) {
        start(e);
        assert!(send(e, address << 1), "the address is acknowledged");
        for &b in bytes {
            assert!(send(e, b), "a data byte is acknowledged");
        }
        stop(e);
    }

    fn read(e: &mut Eeprom, address: u8, count: usize) -> Vec<u8> {
        start(e);
        assert!(send(e, address << 1 | 1));
        let out = (0..count).map(|i| receive(e, i + 1 < count)).collect();
        stop(e);
        out
    }

    #[test]
    fn a_new_chip_reads_erased() {
        assert_eq!(read(&mut Eeprom::new(), 0, 2), [0xFF, 0xFF]);
    }

    #[test]
    fn a_written_byte_is_read_back() {
        let mut e = Eeprom::new();
        assert!(!e.written());
        write(&mut e, 0x2A, &[0x5C]);
        assert!(e.written());
        assert_eq!(read(&mut e, 0x2A, 1), [0x5C]);
        assert_eq!(e.data()[0x2A], 0x5C);
    }

    #[test]
    fn a_page_write_stays_in_its_four_bytes() {
        let mut e = Eeprom::new();
        write(&mut e, 6, &[1, 2, 3]);
        assert_eq!(read(&mut e, 4, 5), [3, 0xFF, 1, 2, 0xFF]);
    }

    #[test]
    fn a_read_goes_round_the_whole_chip() {
        let mut e = Eeprom::new();
        write(&mut e, 127, &[0x11]);
        write(&mut e, 0, &[0x22]);
        assert_eq!(read(&mut e, 127, 2), [0x11, 0x22]);
    }

    #[test]
    fn nothing_is_stored_without_a_stop() {
        let mut e = Eeprom::new();
        start(&mut e);
        send(&mut e, 0);
        send(&mut e, 0x33);
        assert_eq!(read(&mut e, 0, 1), [0xFF]);
    }

    #[test]
    fn a_chip_that_was_not_started_does_not_answer() {
        assert!(!send(&mut Eeprom::new(), 0));
    }
}
