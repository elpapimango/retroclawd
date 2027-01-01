//! When a 68000 takes an autovectored interrupt (fact C9 in `machines/arcade/docs/hardware-facts.md`): a board's bus
//! notes its cycles here and asks whether a request came in time for the next instruction. Time is in 68000 clocks.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Where the 68000 starts its first instruction, in clocks after the raster starts.
pub const FIRST_INSTRUCTION_AT: u64 = 34;
/// Clocks from the start of interrupt processing to its acknowledge cycle.
const IACK_AT: u64 = 10;

/// The bus cycles of the instruction that runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BusCycles {
    now: u64,
    /// Where the latest bus cycle began.
    last_access: u64,
    /// Where the bus cycle before that one ended, or the instruction before it where that is later.
    earlier_end: u64,
}

impl BusCycles {
    /// The next instruction starts at `clock`: a request that stands now has reached the 68000, as one that stands
    /// at the end of a bus cycle has.
    pub fn begin(&mut self, clock: u64) {
        self.now = clock;
        self.last_access = clock.saturating_sub(4);
    }

    /// One bus cycle of 4 clocks.
    pub fn access(&mut self) {
        self.earlier_end = self.last_access + 4;
        self.last_access = self.now;
        self.now = self.now.wrapping_add(4);
    }

    /// Clocks the 68000 works without the bus.
    pub fn internal(&mut self, clocks: u32) {
        self.now += u64::from(clocks);
    }

    /// The same instructions ran again for `clocks`.
    pub fn skip(&mut self, clocks: u64) {
        for at in [&mut self.now, &mut self.last_access, &mut self.earlier_end] {
            *at += clocks;
        }
    }

    /// The clock inside the instruction.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// The clock a request had to stand at to be taken after the last instruction. A new request reaches the 68000
    /// only when a bus cycle or an instruction ends. It samples before the last bus cycle of an instruction, so the
    /// end before that cycle counts, or the cycle's own end where the instruction goes on working inside (a shift, a
    /// multiply).
    pub fn sampled_at(&self) -> u64 {
        let last_end = self.last_access + 4;
        if self.now > last_end {
            last_end
        } else {
            self.earlier_end
        }
    }
}

/// The clocks an interrupt taken at `clock` waits in its acknowledge cycle for the E clock, a tenth of the CPU clock
/// running from power-on.
pub fn e_clock_wait(clock: u64) -> u32 {
    let phase = ((clock + IACK_AT) % 10) as u32;
    let edge = if phase < 7 { 10 } else { 20 };
    edge - phase + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_must_stand_before_the_last_cycle_or_after_it_when_work_follows() {
        let mut bus = BusCycles::default();
        bus.begin(100);
        assert_eq!(bus.now(), 100);
        bus.access();
        // one cycle: what counts is the instruction's start
        assert_eq!(bus.sampled_at(), 100);
        bus.internal(2);
        assert_eq!(bus.sampled_at(), 104);
        bus.access();
        assert_eq!(bus.sampled_at(), 104);
        bus.access();
        assert_eq!(bus.sampled_at(), 110);
    }

    #[test]
    fn the_acknowledge_waits_for_the_next_e_clock_at_least_four_clocks_on() {
        let waits: Vec<u32> = (0..10).map(e_clock_wait).collect();
        assert_eq!(waits, [11, 10, 9, 8, 7, 6, 5, 14, 13, 12]);
    }
}
