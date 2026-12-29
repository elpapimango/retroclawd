//! The M48T35: a clock in the last eight bytes of a battery-backed RAM (fact C57). Ganbare! Marine Kun has one behind the
//! low bytes of its work RAM, so the memory itself is the board's.

use serde::{Deserialize, Serialize};

/// Where the clock's registers start in the memory, control first.
const REGISTERS: usize = 0x7FF8;
const CONTROL: usize = 0;
const DAY: usize = 4;
/// Control bits: the program writes, or reads, the clock and does not want it to move.
const WRITING: u8 = 0x80;
const READING: u8 = 0x40;
/// Set in the seconds to stop the clock.
const STOPPED: u8 = 0x80;
/// In the day register: the program's own bit.
const CENTURY_ON: u8 = 0x20;

/// The bits of the seconds, minutes, hours, day of the week, date, month and year that count, and their first value.
const COUNTERS: [(u8, u8); 7] = [
    (0x7F, 0x00),
    (0x7F, 0x00),
    (0x3F, 0x00),
    (0x07, 0x01),
    (0x3F, 0x01),
    (0x1F, 0x01),
    (0xFF, 0x00),
];

/// The control register and the counters, as the chip shows them.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Timekeeper {
    registers: [u8; 8],
}

/// The register a byte of the 64 KB of work RAM is, if it is one.
pub(crate) fn register(at: usize) -> Option<usize> {
    (at & 1 != 0)
        .then(|| (at / 2).checked_sub(REGISTERS))
        .flatten()
}

fn place(register: usize) -> usize {
    2 * (REGISTERS + register) + 1
}

/// Adds one to the counter bits of a register in decimal digits; `true` when it went past `last` and began again.
fn count(register: &mut u8, (mask, first): (u8, u8), last: u8) -> bool {
    let mut value = (*register & mask).wrapping_add(1);
    if value & 0x0F > 9 {
        value = value.wrapping_add(6);
    }
    let over = value > last;
    if over {
        value = first;
    }
    *register = *register & !mask | value & mask;
    over
}

impl Timekeeper {
    /// Midnight at the start of the year 2000, a Saturday.
    pub(crate) fn new() -> Timekeeper {
        Timekeeper {
            registers: [0, 0, 0, 0, 7, 1, 1, 0],
        }
    }

    /// Sets the clock: seconds, minutes, hours, day of the week from 1 for Sunday, date, month and year of the century, each in
    /// decimal digits.
    pub(crate) fn set(&mut self, time: [u8; 7]) {
        self.registers[1..].copy_from_slice(&time);
    }

    /// The program writes `value` to a register; the memory takes the byte itself afterwards.
    pub(crate) fn write(&mut self, ram: &mut [u8], register: usize, value: u8) {
        match register {
            CONTROL => {
                let writing = value & WRITING != 0;
                if self.registers[CONTROL] & WRITING != 0 && !writing {
                    for n in 0..8 {
                        self.registers[n] = ram[place(n)];
                    }
                }
                if self.registers[CONTROL] & READING != 0 && !writing {
                    self.show(ram);
                }
                self.registers[CONTROL] = value;
            }
            DAY => {
                self.registers[DAY] = self.registers[DAY] & !CENTURY_ON | value & CENTURY_ON;
            }
            _ => {}
        }
    }

    fn show(&self, ram: &mut [u8]) {
        for (n, &register) in self.registers.iter().enumerate() {
            ram[place(n)] = register;
        }
    }

    /// A second has passed.
    pub(crate) fn tick(&mut self, ram: &mut [u8]) {
        let [control, seconds, .., month, year] = self.registers;
        if control & WRITING != 0 || seconds & STOPPED != 0 {
            return;
        }
        let digits = |b: u8| (b >> 4) * 10 + (b & 15);
        let days = match digits(month & 0x1F) {
            2 if digits(year).is_multiple_of(4) => 0x29,
            2 => 0x28,
            4 | 6 | 9 | 11 => 0x30,
            _ => 0x31,
        };
        let last = [0x59, 0x59, 0x23, 0x07, days, 0x12, 0x99];
        for n in 0..7 {
            // the day of the week goes on with the date, which carries to the month
            if !count(&mut self.registers[1 + n], COUNTERS[n], last[n]) && n != 3 {
                break;
            }
        }
        if self.registers[CONTROL] & READING == 0 {
            self.show(ram);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_carries_and_stands_still_while_it_is_read() {
        let mut ram = vec![0; 0x1_0000];
        let mut clock = Timekeeper::new();
        let shown = |ram: &[u8]| -> [u8; 7] { std::array::from_fn(|n| ram[place(1 + n)]) };
        clock.set([0x59, 0x59, 0x23, 0x07, 0x28, 0x02, 0x95]);
        clock.tick(&mut ram);
        assert_eq!(shown(&ram), [0, 0, 0, 1, 1, 3, 0x95]);
        clock.set([0x09, 0, 0, 1, 0x28, 0x02, 0x96]);
        clock.write(&mut ram, CONTROL, READING);
        clock.tick(&mut ram);
        assert_eq!(shown(&ram), [0, 0, 0, 1, 1, 3, 0x95]);
        clock.write(&mut ram, CONTROL, 0);
        assert_eq!(shown(&ram)[0], 0x10);
        // the program sets the minutes
        clock.write(&mut ram, CONTROL, WRITING);
        ram[place(2)] = 0x34;
        clock.write(&mut ram, CONTROL, 0);
        clock.tick(&mut ram);
        assert_eq!(shown(&ram)[..2], [0x11, 0x34]);
        assert_eq!(register(0xFFF1), Some(0));
        assert_eq!((register(0xFFF0), register(0xFFEF)), (None, None));
    }
}
