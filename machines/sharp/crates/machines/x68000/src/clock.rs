//! Conversion between the CPU's clock and a chip's.

use serde::{Deserialize, Serialize};

/// A chip clocked at `num / den` of the CPU's clock, brought up to date from time to time.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Ticker {
    num: u64,
    den: u64,
    /// The CPU clock it has been brought to, and the part of a chip clock left over, in `1 / den`.
    at: u64,
    rest: u64,
}

impl Ticker {
    pub(crate) fn new(chip_hz: u32, cpu_hz: u32) -> Self {
        let (mut a, mut b) = (chip_hz, cpu_hz);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Self {
            num: u64::from(chip_hz / a),
            den: u64::from(cpu_hz / a),
            at: 0,
            rest: 0,
        }
    }

    /// Whether a deserialized ticker runs at the rate of `like` and is about as far as `now`.
    pub(crate) fn valid(&self, like: &Self, now: u64) -> bool {
        (self.num, self.den) == (like.num, like.den)
            && self.rest < self.den
            && self.at.abs_diff(now) < 50_000_000
    }

    /// The chip clocks from the last call to CPU clock `now`.
    pub(crate) fn advance(&mut self, now: u64) -> u32 {
        let n = now.saturating_sub(self.at) * self.num + self.rest;
        self.at = self.at.max(now);
        self.rest = n % self.den;
        (n / self.den) as u32
    }

    /// The first CPU clock at which `clocks` more chip clocks have passed.
    pub(crate) fn when(&self, clocks: u32) -> u64 {
        self.at
            + (u64::from(clocks) * self.den)
                .saturating_sub(self.rest)
                .div_ceil(self.num)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_gets_its_clocks_and_is_woken_on_time() {
        for cpu in [10_000_000, 16_666_667, 25_000_000] {
            let mut t = Ticker::new(4_000_000, cpu);
            let mut sum = 0u64;
            for now in (0..=u64::from(cpu)).step_by(7).chain([u64::from(cpu)]) {
                sum += u64::from(t.advance(now));
            }
            assert_eq!(sum, 4_000_000);
            let at = t.when(5);
            assert_eq!(t.clone().advance(at - 1), 4);
            assert_eq!(t.advance(at), 5);
        }
    }
}
