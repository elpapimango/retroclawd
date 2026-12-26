//! MOS 6532 RIOT: 128 bytes of RAM, two 8-bit ports and the interval timer, as the Atari 2600 wires it.
//! Source: the MOS 6532 data sheet; Steve Wright, "Stella Programmer's Guide" (1979), section 4 (timer).
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;

#[derive(Clone, Serialize, Deserialize)]
pub struct Riot {
    #[serde(with = "BigArray")]
    ram: [u8; 128],
    /// Levels driven from outside: port A the joysticks, port B the console switches (both active low).
    pub port_a_in: u8,
    pub port_b_in: u8,
    port_a_out: u8,
    port_a_dir: u8,
    port_b_out: u8,
    port_b_dir: u8,
    timer: u8,
    /// The prescaler's period in CPU cycles: 1, 8, 64 or 1024.
    interval: u16,
    /// Cycles left until the next decrement.
    count: u16,
    /// Set when the timer passed zero; it then counts every cycle.
    underflow: bool,
}

impl Default for Riot {
    fn default() -> Self {
        Self {
            ram: [0; 128],
            port_a_in: 0xff,
            port_b_in: 0xff,
            port_a_out: 0,
            port_a_dir: 0,
            port_b_out: 0,
            port_b_dir: 0,
            timer: 0,
            interval: 1024,
            count: 1024,
            underflow: false,
        }
    }
}

impl Riot {
    pub fn ram(&self, offset: u16) -> u8 {
        self.ram[usize::from(offset & 0x7f)]
    }
    pub fn set_ram(&mut self, offset: u16, value: u8) {
        self.ram[usize::from(offset & 0x7f)] = value;
    }

    /// One CPU cycle.
    pub fn tick(&mut self) {
        self.count -= 1;
        if self.count == 0 {
            if self.timer == 0 {
                self.underflow = true;
            }
            self.timer = self.timer.wrapping_sub(1);
            self.count = if self.underflow { 1 } else { self.interval };
        }
    }

    /// A read of an I/O or timer register (`A2` chooses the timer), without side effects.
    pub fn peek(&self, address: u16) -> u8 {
        if address & 4 == 0 {
            match address & 3 {
                0 => self.port_a_in & (self.port_a_out | !self.port_a_dir),
                1 => self.port_a_dir,
                2 => (self.port_b_out & self.port_b_dir) | (self.port_b_in & !self.port_b_dir),
                _ => self.port_b_dir,
            }
        } else if address & 1 == 0 {
            self.timer
        } else {
            u8::from(self.underflow) << 7
        }
    }

    pub fn read(&mut self, address: u16) -> u8 {
        let value = self.peek(address);
        // Reading the timer ends the count-every-cycle state: it goes back to its prescaler.
        if address & 4 != 0 && address & 1 == 0 && self.underflow && self.timer != 0xff {
            self.underflow = false;
            self.count = self.interval;
        }
        value
    }

    pub fn write(&mut self, address: u16, value: u8) {
        if address & 4 == 0 {
            match address & 3 {
                0 => self.port_a_out = value,
                1 => self.port_a_dir = value,
                2 => self.port_b_out = value,
                _ => self.port_b_dir = value,
            }
        } else if address & 0x10 != 0 {
            self.interval = [1, 8, 64, 1024][usize::from(address & 3)];
            self.timer = value;
            self.underflow = false;
            // the first decrement follows at once
            self.count = 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_counts_down_by_its_interval_then_every_cycle() {
        let mut riot = Riot::default();
        riot.write(0x296, 2); // TIM64T
        riot.tick();
        assert_eq!(riot.peek(0x284), 1);
        for _ in 0..64 {
            riot.tick();
        }
        assert_eq!(riot.peek(0x284), 0);
        for _ in 0..64 {
            riot.tick();
        }
        assert_eq!((riot.peek(0x284), riot.peek(0x285)), (0xff, 0x80));
        riot.tick();
        assert_eq!(riot.peek(0x284), 0xfe);
    }
}
