//! The NEC uPD71059 interrupt control unit, the same as Intel's 8259A, as a single chip on an 8086-type bus (Intel's
//! 8259A datasheet, order number 231468). Left out: cascading, the special mask mode, and the CALL sequence for an
//! 8080.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Which initialization word the chip waits for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
enum Setup {
    /// None has been written since power-on.
    #[default]
    None,
    Icw2,
    Icw3,
    Icw4,
    Done,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Upd71059 {
    /// The levels of the eight inputs.
    lines: u8,
    /// Interrupts asked for, in service, and masked: a bit for each input.
    requests: u8,
    in_service: u8,
    mask: u8,
    /// The input with the highest priority.
    first: u8,
    base: u8,
    setup: Setup,
    single: bool,
    wants_icw4: bool,
    level_triggered: bool,
    auto_end: bool,
    /// Address 0 reads the interrupts in service, not those asked for.
    reads_in_service: bool,
    /// The next read of address 0 is an acknowledge.
    poll: bool,
}

impl Upd71059 {
    /// The registers and the levels of the inputs, for a debugger.
    pub fn registers(&self) -> [(&'static str, u64); 11] {
        [
            ("lines", self.lines.into()),
            ("requests", self.requests.into()),
            ("in_service", self.in_service.into()),
            ("mask", self.mask.into()),
            ("first", self.first.into()),
            ("base", self.base.into()),
            ("single", self.single.into()),
            ("level_triggered", self.level_triggered.into()),
            ("auto_end", self.auto_end.into()),
            ("reads_in_service", self.reads_in_service.into()),
            ("poll", self.poll.into()),
        ]
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Sets input `n`. An edge asks for an interrupt; it is given up when the line falls before the acknowledge.
    pub fn set_line(&mut self, n: u8, level: bool) {
        let bit = 1 << (n & 7);
        if level && self.lines & bit == 0 {
            self.requests |= bit;
            self.lines |= bit;
        } else if !level {
            self.lines &= !bit;
            self.requests &= !bit;
        }
    }

    /// The input whose interrupt is passed on: the first by priority that is asked for and not masked, unless one of
    /// at least its priority is in service.
    fn current(&self) -> Option<u8> {
        if self.setup != Setup::Done || self.requests & !self.mask == 0 {
            return None;
        }
        (0..8)
            .map(|n| (self.first + n) & 7)
            .find(|n| (self.in_service | self.requests & !self.mask) >> n & 1 != 0)
            .filter(|n| self.in_service >> n & 1 == 0)
    }

    /// The INT output.
    pub fn output(&self) -> bool {
        self.current().is_some()
    }

    fn accept(&mut self, n: u8) {
        if !self.level_triggered {
            self.requests &= !(1 << n);
        }
        if !self.auto_end {
            self.in_service |= 1 << n;
        }
    }

    /// The acknowledge: the vector number. Without an interrupt it is that of input 7.
    pub fn acknowledge(&mut self) -> u8 {
        let n = self.current();
        if let Some(n) = n {
            self.accept(n);
        }
        self.base + n.unwrap_or(7)
    }

    pub fn read(&mut self, address: u8) -> u8 {
        if address & 1 != 0 {
            return self.mask;
        }
        if std::mem::take(&mut self.poll) {
            let n = self.current();
            if let Some(n) = n {
                self.accept(n);
            }
            return n.map_or(0, |n| 0x80 | n);
        }
        if self.reads_in_service {
            self.in_service & !self.mask
        } else {
            self.requests
        }
    }

    pub fn write(&mut self, address: u8, value: u8) {
        if address & 1 != 0 {
            self.write_data(value);
        } else if value & 0x10 != 0 {
            // ICW1 starts the setup
            let level_triggered = value & 0x08 != 0;
            *self = Upd71059 {
                lines: self.lines,
                requests: if level_triggered { self.lines } else { 0 },
                setup: Setup::Icw2,
                single: value & 0x02 != 0,
                wants_icw4: value & 0x01 != 0,
                level_triggered,
                ..Upd71059::default()
            };
        } else if self.setup == Setup::Done {
            if value & 0x08 != 0 {
                // OCW3
                if value & 0x02 != 0 {
                    self.reads_in_service = value & 0x01 != 0;
                }
                self.poll |= value & 0x04 != 0;
            } else {
                self.end_or_rotate(value);
            }
        }
    }

    fn write_data(&mut self, value: u8) {
        let last = if self.wants_icw4 {
            Setup::Icw4
        } else {
            Setup::Done
        };
        match self.setup {
            Setup::None => {}
            Setup::Icw2 => {
                self.base = value & 0xF8;
                self.setup = if self.single { last } else { Setup::Icw3 };
            }
            Setup::Icw3 => self.setup = last,
            Setup::Icw4 => {
                self.auto_end = value & 0x02 != 0;
                self.setup = Setup::Done;
            }
            Setup::Done => self.mask = value,
        }
    }

    /// OCW2: the end of an interrupt, a change of the priorities, or both.
    fn end_or_rotate(&mut self, value: u8) {
        let named = value & 7;
        let highest = (0..8)
            .map(|n| (self.first + n) & 7)
            .find(|n| self.in_service >> n & 1 != 0);
        let ended = match value >> 5 {
            1 | 5 => highest,
            3 | 7 => Some(named).filter(|n| self.in_service >> n & 1 != 0),
            // set priority
            6 => {
                self.first = (named + 1) & 7;
                None
            }
            // rotation at an automatic end is not modelled
            _ => None,
        };
        if let Some(n) = ended {
            self.in_service &= !(1 << n);
            if value & 0x80 != 0 {
                self.first = (n + 1) & 7;
            }
        }
    }

    /// Whether the values are ones the chip can hold, for a state that was loaded.
    pub fn valid(&self) -> bool {
        self.first < 8 && self.base & 7 == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Single, edge triggered, vectors from $20, with ICW4 = `icw4`.
    fn chip(icw4: u8) -> Upd71059 {
        let mut chip = Upd71059::new();
        chip.write(0, 0x17);
        chip.write(1, 0x20);
        chip.write(1, icw4);
        chip
    }

    #[test]
    fn the_first_input_goes_first_and_holds_back_the_others_until_its_end() {
        let mut chip = chip(0x01);
        chip.set_line(2, true);
        chip.set_line(0, true);
        assert!(chip.output());
        assert_eq!(chip.acknowledge(), 0x20);
        assert!(!chip.output());
        chip.write(0, 0x0B);
        assert_eq!(chip.read(0), 1);
        chip.write(0, 0x20);
        assert_eq!(chip.acknowledge(), 0x22);
        // a specific end
        chip.write(0, 0x62);
        assert_eq!(chip.read(0), 0);
        // the edge is used up, and there is nothing to acknowledge
        assert!(!chip.output());
        assert_eq!(chip.acknowledge(), 0x27);
    }

    #[test]
    fn an_automatic_end_needs_no_command() {
        let mut chip = chip(0x0F);
        chip.set_line(0, true);
        assert_eq!(chip.acknowledge(), 0x20);
        chip.set_line(2, true);
        assert_eq!(chip.acknowledge(), 0x22);
    }

    #[test]
    fn a_masked_or_withdrawn_request_is_not_passed_on() {
        let mut chip = chip(0x0F);
        chip.write(1, 0xFB);
        chip.set_line(0, true);
        assert!(!chip.output());
        chip.set_line(2, true);
        assert!(chip.output());
        chip.set_line(2, false);
        assert!(!chip.output());
        assert_eq!(chip.read(0), 1);
        assert_eq!(chip.read(1), 0xFB);
    }

    #[test]
    fn a_rotation_puts_the_input_served_last() {
        let mut chip = chip(0x01);
        chip.set_line(1, true);
        chip.acknowledge();
        chip.write(0, 0xA0);
        chip.set_line(0, true);
        chip.set_line(5, true);
        assert_eq!(chip.acknowledge(), 0x25);
    }
}
