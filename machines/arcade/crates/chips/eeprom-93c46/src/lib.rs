//! The 93C46 serial EEPROM, wired for 64 words of 16 bits or 128 of 8 (facts P15 and C53 in
//! `machines/arcade/docs/hardware-facts.md`). Time is counted in the clocks of whoever drives it.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

const BITS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    /// Not selected, or done until it is selected again.
    Idle,
    Start,
    Command,
    Reading,
    /// Collecting the word to write, to one address or to all of them.
    Writing {
        all: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eeprom93c46 {
    cells: Vec<u16>,
    state: State,
    select: bool,
    clock: bool,
    /// Bits taken in the current state, and what they were.
    count: u32,
    shift: u32,
    address: u8,
    /// Writing and erasing are refused until they are switched on.
    unlocked: bool,
    /// The time at which a write or erase is done.
    ready_at: u64,
    clocks_a_ms: u64,
}

impl Eeprom93c46 {
    /// A new, erased chip of 16 bit words driven with a clock of `clock_hz`.
    pub fn new(clock_hz: u64) -> Self {
        Self::with_width(clock_hz, 16)
    }

    /// The same with words of 8 bits.
    pub fn bytewide(clock_hz: u64) -> Self {
        Self::with_width(clock_hz, 8)
    }

    fn with_width(clock_hz: u64, width: u32) -> Self {
        Eeprom93c46 {
            cells: vec![u16::MAX >> (16 - width); BITS / width as usize],
            state: State::Idle,
            select: false,
            clock: false,
            count: 0,
            shift: 0,
            address: 0,
            unlocked: false,
            ready_at: 0,
            clocks_a_ms: clock_hz / 1000,
        }
    }

    pub fn cells(&self) -> &[u16] {
        &self.cells
    }

    /// Puts back what the chip held; a wrong length changes nothing.
    pub fn restore(&mut self, cells: &[u16]) -> bool {
        let fits = cells.len() == self.cells.len() && cells.iter().all(|&c| c <= self.erased());
        if fits {
            self.cells.copy_from_slice(cells);
        }
        fits
    }

    /// What an erased cell holds.
    fn erased(&self) -> u16 {
        u16::MAX >> (16 - self.width())
    }

    /// Bits of a word: 16 or 8.
    fn width(&self) -> u32 {
        (BITS / self.cells.len().max(1)) as u32
    }

    fn address_bits(&self) -> u32 {
        self.cells.len().trailing_zeros()
    }

    /// Whether a loaded state is one a chip of `width` bits can be in.
    pub fn valid(&self, width: u32, now: u64) -> bool {
        self.cells.len() == BITS / width as usize
            && self.cells.iter().all(|&c| c <= self.erased())
            && usize::from(self.address) < self.cells.len()
            && self.count < 1 << 16
            && self.ready_at <= now.saturating_add(self.clocks_a_ms * 8)
    }

    /// The data output at time `now`; it floats high unless the chip drives it.
    pub fn output(&self, now: u64) -> bool {
        match self.state {
            State::Reading => self.shift >> 31 != 0,
            // selected again after a write, it shows whether it is done
            State::Start => now >= self.ready_at,
            _ => true,
        }
    }

    /// Sets the three input lines at time `now`.
    pub fn set_lines(&mut self, select: bool, clock: bool, data: bool, now: u64) {
        let rising = clock && !self.clock;
        self.clock = clock;
        // a clock edge that comes with the select edge still belongs to the time before it
        if rising && self.select {
            self.take_bit(data, now);
        }
        if select != self.select {
            self.select = select;
            self.state = if select { State::Start } else { State::Idle };
        }
    }

    fn take_bit(&mut self, data: bool, now: u64) {
        let next = self.shift << 1 | u32::from(data);
        match self.state {
            State::Idle => {}
            State::Start => {
                if data && now >= self.ready_at {
                    self.enter(State::Command);
                }
            }
            State::Command => {
                self.shift = next;
                self.count += 1;
                if self.count == 2 + self.address_bits() {
                    self.command(next, now);
                }
            }
            State::Reading => {
                // the chip shifts out a word and then ones
                self.shift = if self.count == 0 {
                    u32::from(self.cells[usize::from(self.address)]) << (32 - self.width())
                } else {
                    self.shift << 1 | 1
                };
                self.count = (self.count + 1).min(64);
            }
            State::Writing { all } => {
                self.shift = next;
                self.count += 1;
                if self.count == self.width() {
                    self.state = State::Idle;
                    let word = next as u16 & self.erased();
                    if self.unlocked && all {
                        self.cells.iter_mut().for_each(|c| *c &= word);
                        self.ready_at = now + 8 * self.clocks_a_ms;
                    } else if self.unlocked {
                        self.cells[usize::from(self.address)] = word;
                        self.ready_at = now + self.clocks_a_ms * 7 / 4;
                    }
                }
            }
        }
    }

    fn enter(&mut self, state: State) {
        self.state = state;
        self.count = 0;
        self.shift = 0;
    }

    fn command(&mut self, command: u32, now: u64) {
        let bits = self.address_bits();
        self.address = (command & ((1 << bits) - 1)) as u8;
        match (command >> bits & 3, self.address >> (bits - 2)) {
            (1, _) => self.enter(State::Writing { all: false }),
            (2, _) => self.enter(State::Reading),
            (3, _) => {
                self.enter(State::Idle);
                if self.unlocked {
                    self.cells[usize::from(self.address)] = self.erased();
                    self.ready_at = now + self.clocks_a_ms;
                }
            }
            (_, 1) => self.enter(State::Writing { all: true }),
            (_, 2) => {
                self.enter(State::Idle);
                if self.unlocked {
                    let erased = self.erased();
                    self.cells.fill(erased);
                    self.ready_at = now + 8 * self.clocks_a_ms;
                }
            }
            (_, on) => {
                self.enter(State::Idle);
                self.unlocked = on == 3;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selects the chip and clocks in `count` bits of `bits`, the highest first.
    fn send(chip: &mut Eeprom93c46, bits: u32, count: u32, now: u64) {
        chip.set_lines(false, false, false, now);
        chip.set_lines(true, false, false, now);
        for n in (0..count).rev() {
            let bit = bits >> n & 1 != 0;
            chip.set_lines(true, false, bit, now);
            chip.set_lines(true, true, bit, now);
        }
        chip.set_lines(true, false, false, now);
    }

    fn read(chip: &mut Eeprom93c46, address: u32, now: u64) -> u16 {
        send(chip, 0b110 << 6 | address, 9, now);
        assert!(!chip.output(now), "a 0 comes before the word");
        (0..16).fold(0, |word, _| {
            chip.set_lines(true, true, false, now);
            chip.set_lines(true, false, false, now);
            word << 1 | u16::from(chip.output(now))
        })
    }

    #[test]
    fn a_word_is_written_only_when_unlocked_and_takes_its_time() {
        let mut chip = Eeprom93c46::new(1_000_000);
        let write = (0b101 << 6 | 5) << 16 | 0x1234;
        send(&mut chip, write, 25, 0);
        assert_eq!(read(&mut chip, 5, 0), 0xFFFF);
        send(&mut chip, 0b100_110000, 9, 0);
        send(&mut chip, write, 25, 100);
        // selected again, the output tells when the chip is done
        chip.set_lines(false, false, false, 100);
        chip.set_lines(true, false, false, 100);
        assert!(!chip.output(1849));
        assert!(chip.output(1850));
        assert_eq!(read(&mut chip, 5, 1850), 0x1234);
        assert_eq!(read(&mut chip, 4, 1850), 0xFFFF);
        // erase it, then lock
        send(&mut chip, 0b111 << 6 | 5, 9, 2000);
        assert_eq!(read(&mut chip, 5, 3000), 0xFFFF);
        send(&mut chip, 0b100_000000, 9, 3000);
        send(&mut chip, write, 25, 3000);
        assert_eq!(read(&mut chip, 5, 9000), 0xFFFF);
        assert!(chip.valid(16, 9000) && !chip.valid(8, 9000));
    }

    #[test]
    fn a_bytewide_chip_has_seven_address_bits_and_eight_data_bits() {
        let mut chip = Eeprom93c46::bytewide(1_000_000);
        assert_eq!(chip.cells().len(), 128);
        send(&mut chip, 0b100_1100000, 10, 0);
        send(&mut chip, (0b101 << 7 | 0x65) << 8 | 0x3C, 18, 0);
        assert_eq!(chip.cells()[0x65], 0x3C);
        send(&mut chip, 0b110 << 7 | 0x65, 10, 1750);
        let byte = (0..8).fold(0, |byte, _| {
            chip.set_lines(true, true, false, 1750);
            chip.set_lines(true, false, false, 1750);
            byte << 1 | u8::from(chip.output(1750))
        });
        assert_eq!(byte, 0x3C);
        assert!(!chip.restore(&[0x100; 128]) && chip.restore(&[0xAB; 128]));
    }

    #[test]
    fn everything_is_written_and_erased_at_once() {
        let mut chip = Eeprom93c46::new(1_000_000);
        send(&mut chip, 0b100_110000, 9, 0);
        send(&mut chip, 0b100_010000 << 16 | 0xA5A5, 25, 0);
        assert!(chip.cells().iter().all(|&c| c == 0xA5A5));
        send(&mut chip, 0b100_100000, 9, 8000);
        assert!(chip.cells().iter().all(|&c| c == 0xFFFF));
    }
}
