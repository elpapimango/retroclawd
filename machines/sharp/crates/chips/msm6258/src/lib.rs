//! OKI MSM6258 speech processor, playback side: 4-bit ADPCM in, 12-bit samples out (data sheet, "ADPCM algorithm").
//!
//! The machine gives the clock divider and the master clock; the chip asks for a byte every two samples.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

const STEPS: usize = 49;

/// Step sizes: 16 times 1.1 to the power n, rounded down (data sheet, table of step sizes).
fn step_size(n: usize) -> i32 {
    const S: [i32; STEPS] = [
        16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118,
        130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658,
        724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
    ];
    S[n.min(STEPS - 1)]
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Msm6258 {
    playing: bool,
    signal: i32,
    step: u8,
    data: u8,
    high: bool,
    clocks: u32,
    /// The data register is empty: a DMA request.
    request: bool,
}

impl Msm6258 {
    /// Whether a deserialized chip is in a state it can reach.
    #[must_use]
    pub fn valid(&self) -> bool {
        usize::from(self.step) < STEPS && self.signal.unsigned_abs() <= 1 << 15
    }

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The command register: bit 0 stops, bit 1 starts playback (bit 2, recording, has no input here).
    pub fn command(&mut self, v: u8) {
        if v & 1 != 0 {
            self.playing = false;
            self.request = false;
            self.signal = 0;
        } else if v & 2 != 0 && !self.playing {
            self.playing = true;
            self.signal = -2;
            self.step = 0;
            self.high = false;
            self.clocks = 0;
            self.request = true;
        }
    }

    /// Status: bit 7 is set while the chip is in standby or recording, not while it plays.
    #[must_use]
    pub fn status(&self) -> u8 {
        if self.playing { 0x40 } else { 0xC0 }
    }

    pub fn write_data(&mut self, v: u8) {
        self.data = v;
        self.request = false;
    }

    #[must_use]
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// The data request line, on while the chip waits for a byte.
    #[must_use]
    pub fn request(&self) -> bool {
        self.playing && self.request
    }

    /// The sample on the converter now, 12 bits signed.
    #[must_use]
    pub fn output(&self) -> i32 {
        self.signal
    }

    /// Master clocks until the next sample; `None` when stopped.
    #[must_use]
    pub fn next_sample(&self, divider: u32) -> Option<u32> {
        self.playing
            .then(|| divider.saturating_sub(self.clocks).max(1))
    }

    /// Lets `clocks` master clocks pass with one sample every `divider` (512, 768 or 1024).
    pub fn tick(&mut self, clocks: u32, divider: u32) {
        if !self.playing {
            return;
        }
        self.clocks += clocks;
        while self.clocks >= divider {
            self.clocks -= divider;
            let nibble = if self.high {
                self.data >> 4
            } else {
                self.data & 15
            };
            self.decode(nibble);
            if self.high {
                self.request = true;
            }
            self.high = !self.high;
        }
    }

    fn decode(&mut self, n: u8) {
        let s = step_size(usize::from(self.step));
        let mut d = s >> 3;
        for (bit, part) in [(4, s), (2, s >> 1), (1, s >> 2)] {
            if n & bit != 0 {
                d += part;
            }
        }
        self.signal = (self.signal + if n & 8 != 0 { -d } else { d }).clamp(-2048, 2047);
        let shift: i32 = [-1, -1, -1, -1, 2, 4, 6, 8][usize::from(n & 7)];
        self.step = (i32::from(self.step) + shift).clamp(0, STEPS as i32 - 1) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_table_is_the_formula() {
        for n in 0..STEPS {
            let f = (16.0 * 1.1f64.powi(n as i32)).floor() as i32;
            assert_eq!(step_size(n), f, "{n}");
        }
    }

    #[test]
    fn a_byte_is_asked_for_every_two_samples_low_nibble_first() {
        let mut c = Msm6258::new();
        c.command(2);
        assert!(c.request());
        c.write_data(0x07);
        assert!(!c.request());
        c.tick(512, 512);
        assert_eq!(c.output(), 16 + 8 + 4);
        assert!(!c.request());
        c.tick(512, 512);
        assert!(c.request());
    }

    #[test]
    fn stop_silences_it() {
        let mut c = Msm6258::new();
        c.command(2);
        c.write_data(0x77);
        c.tick(2048, 512);
        c.command(1);
        assert_eq!((c.output(), c.playing(), c.status()), (0, false, 0xC0));
    }
}
