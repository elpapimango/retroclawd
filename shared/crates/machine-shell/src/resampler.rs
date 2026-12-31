//! From the level a sound chip holds for so many clocks to samples at the host's rate.

use serde::{Deserialize, Serialize};

/// The high-pass pole of the output capacitor: a corner of a few hertz.
const DC_POLE: f32 = 0.9994;

/// The mean level of each sample's clocks, AC-coupled as the machines' outputs are.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Resampler {
    clock_hz: u64,
    rate: u32,
    /// Clocks of the sample so far, times `rate`.
    acc: u64,
    sum: f64,
    dc_in: f32,
    dc_out: f32,
    out: Vec<f32>,
}

impl Resampler {
    pub fn new(clock_hz: u64, rate: u32) -> Self {
        Self {
            clock_hz,
            rate,
            acc: 0,
            sum: 0.0,
            dc_in: 0.0,
            dc_out: 0.0,
            out: Vec::new(),
        }
    }

    /// The chip held `level` for `clocks` clocks.
    pub fn push(&mut self, level: f32, clocks: u32) {
        let mut left = u64::from(clocks) * u64::from(self.rate);
        while left > 0 {
            let part = left.min(self.clock_hz - self.acc);
            self.acc += part;
            self.sum += f64::from(level) * part as f64;
            left -= part;
            if self.acc == self.clock_hz {
                let x = (self.sum / self.clock_hz as f64) as f32;
                self.dc_out = x - self.dc_in + DC_POLE * self.dc_out;
                self.dc_in = x;
                self.out.push(self.dc_out);
                (self.acc, self.sum) = (0, 0.0);
            }
        }
        // nobody drains the machine: keep the newest three seconds, moving the buffer once a second at most
        let keep = 3 * self.rate as usize;
        if self.out.len() > keep + self.rate as usize {
            self.out.drain(..self.out.len() - keep);
        }
    }

    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    /// Whether a loaded state can be used in the place of `self`.
    pub fn check_state(&self, now: &Resampler) -> Result<(), String> {
        let sane = [self.dc_in, self.dc_out].iter().all(|v| v.is_finite()) && self.sum.is_finite();
        if self.clock_hz != now.clock_hz
            || self.rate != now.rate
            || self.acc >= self.clock_hz
            || !sane
        {
            return Err("the sound state is out of range".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_clocks_is_a_second_of_samples_however_it_is_cut() {
        for step in [1u32, 4, 17, 997, 100_000] {
            let mut r = Resampler::new(1_000_000, 48_000);
            let mut left = 1_000_000;
            while left > 0 {
                let n = step.min(left);
                r.push(0.0, n);
                left -= n;
            }
            assert_eq!(r.take().len(), 48_000, "step {step}");
        }
    }

    #[test]
    fn a_step_passes_and_a_constant_level_fades() {
        let mut r = Resampler::new(48_000, 48_000);
        r.push(1.0, 40_000);
        let out = r.take();
        assert!(out[0] > 0.9 && out[out.len() - 1].abs() < 0.001);
    }

    #[test]
    fn an_undrained_buffer_stays_bounded() {
        let mut r = Resampler::new(48_000, 48_000);
        r.push(1.0, 48_000 * 60);
        r.push(1.0, 1);
        assert!(r.take().len() <= 4 * 48_000 + 1);
    }
}
