//! The MFP's timer clock in terms of CPU clocks (spec section 8): an exact integer ratio, no accumulation.
//!
//! [H] The MFP timers count a 2.4576 MHz clock ("A millisecond timer", ST-Log 34, July 1989:
//! https://www.atarimagazines.com/st-log/issue34/60_1_A_MILLISECOND_TIMER.php), the rate at which TOS's Timer C
//! set-up (÷64, data 192) gives its documented 200 Hz. The CPU clock is the master crystal / 4.

use serde::{Deserialize, Serialize};

/// `a * b / c`, rounded down. The product of a machine that has run for less than a day fits 64 bits, whose division is
/// much cheaper than the 128-bit one the rest needs.
pub(crate) fn mul_div(a: u64, b: u64, c: u64) -> u64 {
    match a.checked_mul(b) {
        Some(product) => product / c,
        None => (u128::from(a) * u128::from(b) / u128::from(c)) as u64,
    }
}

/// `a * b / c`, rounded up (as `mul_div`).
pub(crate) fn mul_div_ceil(a: u64, b: u64, c: u64) -> u64 {
    match a.checked_mul(b) {
        Some(product) => product.div_ceil(c),
        None => (u128::from(a) * u128::from(b)).div_ceil(u128::from(c)) as u64,
    }
}

/// MFP timer clock (XTAL input), Hz.
pub const MFP_HZ: u64 = 2_457_600;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MfpClock {
    /// MFP ticks per CPU clock = `num / den` = 4 × MFP_HZ / crystal.
    num: u64,
    den: u64,
    /// Ticks are counted from CPU clock `origin`, `base` of them done by then (0 and 0 until a timer is started in
    /// `accurate` mode: a timer's prescaler then starts at the clock of the control-register write, as Hatari's does,
    /// not at the next tick of a clock that has run since power-on).
    origin: u64,
    base: u64,
}

impl MfpClock {
    pub fn new(crystal_hz: u32) -> Self {
        Self {
            num: 4 * MFP_HZ,
            den: crystal_hz as u64,
            origin: 0,
            base: 0,
        }
    }

    /// MFP ticks completed by CPU clock `cycle`.
    pub fn ticks_at(&self, cycle: u64) -> u64 {
        self.base + mul_div(cycle.saturating_sub(self.origin), self.num, self.den)
    }

    /// The first CPU clock by which `tick` MFP ticks have completed.
    pub fn cycle_for(&self, tick: u64) -> u64 {
        self.origin + mul_div_ceil(tick.saturating_sub(self.base), self.den, self.num)
    }

    /// Counts ticks from CPU clock `cycle` on, `done` of them having been counted by then.
    pub fn restart_at(&mut self, cycle: u64, done: u64) {
        self.origin = cycle;
        self.base = done;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_division_gives_what_the_long_one_does() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for n in 0..100_000 {
            // small, middling and huge factors, so that both ways are taken
            let a = random() >> (n % 48);
            let b = 1 + (random() >> 38);
            let c = 1 + (random() >> 38);
            let exact = u128::from(a) * u128::from(b);
            assert_eq!(mul_div(a, b, c), (exact / u128::from(c)) as u64);
            assert_eq!(mul_div_ceil(a, b, c), exact.div_ceil(u128::from(c)) as u64);
        }
    }
}
