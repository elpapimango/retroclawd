//! The CD32's save memory (fact AK9): a 1 KiB I2C EEPROM of the 24C08 kind. The two lines are open drain with pull-ups: a line is low
//! when either side pulls it low. The address byte is `1010 x A9 A8 R/W`; a write takes a word address and up to 16 bytes of one page.

use serde::{Deserialize, Serialize};

pub const SIZE: usize = 1024;
const PAGE: u16 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Phase {
    /// Waiting for a start condition.
    Idle,
    /// Receiving the device address, the word address, or data.
    Device,
    Word,
    Data,
    /// Sending data.
    Send,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Eeprom {
    mem: Vec<u8>,
    phase: Phase,
    scl: bool,
    sda: bool,
    /// The byte going in or out, and how many of its bits (0-7) or its acknowledge (8) are done.
    shift: u8,
    bits: u8,
    addr: u16,
    /// The EEPROM pulls SDA low.
    pull: bool,
    /// Acknowledge the byte just received, and go on in this phase.
    next: Phase,
    /// Written since the host last saved it.
    dirty: bool,
}

impl Default for Eeprom {
    fn default() -> Self {
        Self {
            mem: vec![0; SIZE],
            phase: Phase::Idle,
            scl: true,
            sda: true,
            shift: 0,
            bits: 0,
            addr: 0,
            pull: false,
            next: Phase::Idle,
            dirty: false,
        }
    }
}

impl Eeprom {
    #[must_use]
    pub fn contents(&self) -> &[u8] {
        &self.mem
    }

    /// Replaces the contents with a file's.
    ///
    /// # Errors
    /// The file is not 1024 bytes.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != SIZE {
            return Err(format!(
                "a CD32 save memory file is {SIZE} bytes, this one is {}",
                bytes.len()
            ));
        }
        self.mem.copy_from_slice(bytes);
        self.dirty = false;
        Ok(())
    }

    #[must_use]
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// The level of the data line, given the level the host leaves it at.
    #[must_use]
    pub fn sda(&self, host: bool) -> bool {
        host && !self.pull
    }

    /// The host sets the levels it leaves the lines at (true: released or driven high).
    pub fn lines(&mut self, scl: bool, sda: bool) {
        let (was_scl, was_sda) = (self.scl, self.sda);
        self.scl = scl;
        self.sda = sda;
        if was_scl && scl {
            if was_sda && !sda {
                // start: a device address follows
                (self.phase, self.bits, self.pull) = (Phase::Device, 0, false);
            } else if !was_sda && sda {
                (self.phase, self.pull) = (Phase::Idle, false);
            }
            return;
        }
        match (was_scl, scl) {
            (false, true) => self.clock_high(sda),
            (true, false) => self.clock_low(),
            _ => {}
        }
    }

    /// The receiver samples the data line.
    fn clock_high(&mut self, sda: bool) {
        match self.phase {
            Phase::Idle => {}
            Phase::Send => {
                if self.bits == 8 && sda {
                    // the host does not acknowledge: it has had its last byte
                    self.phase = Phase::Idle;
                }
            }
            _ if self.bits < 8 => {
                self.shift = self.shift << 1 | u8::from(sda);
                self.bits += 1;
                if self.bits == 8 {
                    self.byte_received();
                }
            }
            _ => {}
        }
    }

    /// The lines change while the clock is low: the next bit or the acknowledge goes out.
    fn clock_low(&mut self) {
        match self.phase {
            Phase::Idle => self.pull = false,
            Phase::Send => {
                self.bits += 1;
                if self.bits == 9 {
                    self.addr = (self.addr + 1) % SIZE as u16;
                    self.start_sending();
                } else {
                    // after the eighth bit the line is the host's for its acknowledge
                    self.pull = self.bits < 8 && self.shift & (0x80 >> self.bits) == 0;
                }
            }
            _ if self.bits == 8 => {
                // the acknowledge of the byte just received
                self.pull = self.next != Phase::Idle;
                self.bits = 9;
            }
            _ if self.bits == 9 => {
                self.pull = false;
                self.bits = 0;
                self.phase = self.next;
                if self.phase == Phase::Send {
                    self.start_sending();
                }
            }
            _ => {}
        }
    }

    fn start_sending(&mut self) {
        self.shift = self.mem[usize::from(self.addr) % SIZE];
        self.bits = 0;
        self.pull = self.shift & 0x80 == 0;
    }

    fn byte_received(&mut self) {
        let b = self.shift;
        self.next = match self.phase {
            Phase::Device if b & 0xF0 != 0xA0 => Phase::Idle,
            Phase::Device if b & 1 == 1 => Phase::Send,
            Phase::Device => {
                self.addr = u16::from(b >> 1 & 3) << 8 | self.addr & 0xFF;
                Phase::Word
            }
            Phase::Word => {
                self.addr = self.addr & 0x300 | u16::from(b);
                Phase::Data
            }
            Phase::Data => {
                let cell = &mut self.mem[usize::from(self.addr) % SIZE];
                self.dirty |= *cell != b;
                *cell = b;
                // a page write wraps inside its 16 bytes
                self.addr = self.addr & !(PAGE - 1) | (self.addr + 1) & (PAGE - 1);
                Phase::Data
            }
            Phase::Idle | Phase::Send => Phase::Idle,
        };
    }

    /// # Errors
    /// The state names something this memory does not have.
    pub fn validate(&self) -> Result<(), String> {
        if self.mem.len() != SIZE || usize::from(self.addr) >= SIZE || self.bits > 9 {
            return Err("the save memory is not a CD32's".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus master as the ROM's: it changes the data line while the clock is low.
    struct Master(Eeprom);

    impl Master {
        fn bit(&mut self, b: bool) -> bool {
            self.0.lines(false, b);
            self.0.lines(true, b);
            let level = self.0.sda(b);
            self.0.lines(false, b);
            level
        }
        fn start(&mut self) {
            self.0.lines(false, true);
            self.0.lines(true, true);
            self.0.lines(true, false);
            self.0.lines(false, false);
        }
        fn stop(&mut self) {
            self.0.lines(false, false);
            self.0.lines(true, false);
            self.0.lines(true, true);
        }
        /// True when the EEPROM acknowledges.
        fn send(&mut self, v: u8) -> bool {
            for i in (0..8).rev() {
                self.bit(v >> i & 1 == 1);
            }
            !self.bit(true)
        }
        fn receive(&mut self, ack: bool) -> u8 {
            let v = (0..8).fold(0, |v, _| v << 1 | u8::from(self.bit(true)));
            self.bit(!ack);
            v
        }
        fn read(&mut self, at: u16, n: usize) -> Vec<u8> {
            self.start();
            assert!(self.send(0xA0 | (((at >> 8) as u8) << 1)));
            assert!(self.send(at as u8));
            self.start();
            assert!(self.send(0xA1 | (((at >> 8) as u8) << 1)));
            let v = (0..n).map(|i| self.receive(i + 1 < n)).collect();
            self.stop();
            v
        }
        fn write(&mut self, at: u16, data: &[u8]) {
            self.start();
            assert!(self.send(0xA0 | (((at >> 8) as u8) << 1)));
            assert!(self.send(at as u8));
            for b in data {
                assert!(self.send(*b));
            }
            self.stop();
        }
    }

    #[test]
    fn what_is_written_is_read_back_across_the_four_blocks() {
        let mut m = Master(Eeprom::default());
        assert!(!m.0.dirty());
        for block in 0..4u16 {
            let data: Vec<u8> = (0..16).map(|i| (block * 50 + i) as u8 ^ 0x5A).collect();
            m.write(block << 8 | 0x30, &data);
            assert_eq!(m.read(block << 8 | 0x30, 16), data);
        }
        assert!(m.0.dirty());
        assert_eq!(m.read(0x2FF, 2), [0, 0], "reads run on into the next block");
    }

    #[test]
    fn a_page_write_wraps_in_its_page() {
        let mut m = Master(Eeprom::default());
        m.write(0x0E, &[1, 2, 3]);
        assert_eq!(m.read(0x00, 1), [3]);
        assert_eq!(m.read(0x0E, 3), [1, 2, 0]);
    }

    #[test]
    fn another_devices_address_is_not_acknowledged() {
        let mut m = Master(Eeprom::default());
        m.start();
        assert!(!m.send(0x90));
        assert!(!m.send(0x00));
        m.stop();
        m.write(5, &[9]);
        assert_eq!(m.read(5, 1), [9]);
    }
}
