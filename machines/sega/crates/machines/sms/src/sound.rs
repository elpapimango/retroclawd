//! The PSG's output at the host's sample rate: the chip steps once per 16 Z80 clocks (about 224 kHz) and the output is the
//! mean of the steps that fall into each sample, then AC-coupled like the console's output (fact S11).

use serde::{Deserialize, Serialize};

/// Output sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Z80 clocks of one PSG step.
pub const STEP_CLOCKS: u32 = 16;
/// The level of the four channels at full volume together (the mix is scaled so the sum cannot clip).
const GAIN: f32 = 0.25;
/// The high-pass pole of the AC coupling (a corner of a few hertz).
const DC_POLE: f32 = 0.9994;
/// Samples kept when nobody drains the machine (about three seconds).
const MAX_SAMPLES: usize = 2 * 3 * SAMPLE_RATE as usize;
/// How far past `MAX_SAMPLES` the buffer may grow before the oldest are dropped, so that dropping moves the buffer once in a while and
/// not once per sample (a headless run never drains it, and trimming every sample cost 15 ms a frame).
const TRIM_SLACK: usize = MAX_SAMPLES / 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sound {
    clock_hz: u64,
    /// Fraction of a sample done, in units of 1/`clock_hz` sample times `SAMPLE_RATE`.
    acc: u64,
    sum: [f32; 2],
    count: u32,
    dc_in: [f32; 2],
    dc_out: [f32; 2],
    out: Vec<f32>,
}

impl Sound {
    pub fn new(clock_hz: u64) -> Self {
        Self {
            clock_hz,
            acc: 0,
            sum: [0.0; 2],
            count: 0,
            dc_in: [0.0; 2],
            dc_out: [0.0; 2],
            out: Vec::new(),
        }
    }

    /// One PSG step with the levels the left and right speakers hear during it.
    pub fn push(&mut self, left: f32, right: f32) {
        self.sum[0] += left;
        self.sum[1] += right;
        self.count += 1;
        self.acc += u64::from(STEP_CLOCKS) * u64::from(SAMPLE_RATE);
        if self.acc >= self.clock_hz {
            self.acc -= self.clock_hz;
            for ch in 0..2 {
                let x = self.sum[ch] / self.count as f32 * GAIN;
                let y = x - self.dc_in[ch] + DC_POLE * self.dc_out[ch];
                self.dc_in[ch] = x;
                self.dc_out[ch] = y;
                self.out.push(y);
            }
            self.sum = [0.0; 2];
            self.count = 0;
            if self.out.len() > MAX_SAMPLES + TRIM_SLACK {
                self.out.drain(..self.out.len() - MAX_SAMPLES);
            }
        }
    }

    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    pub fn check_state(&self) -> Result<(), String> {
        if self.out.len() > MAX_SAMPLES + TRIM_SLACK + 2
            || self.count > 64
            || self.acc >= self.clock_hz + (1 << 20)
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
    fn a_frame_of_steps_makes_about_a_frame_of_samples() {
        let mut s = Sound::new(3_579_545);
        // one NTSC frame is 59 736 Z80 clocks: 3 733.5 steps
        for _ in 0..3734 {
            s.push(1.0, 0.0);
        }
        let n = s.take().len() / 2;
        assert!(
            (799..=801).contains(&n),
            "{n} samples for a 60 Hz frame at 48 kHz"
        );
    }

    #[test]
    fn silence_stays_silent_and_a_constant_level_decays() {
        let mut s = Sound::new(3_579_545);
        for _ in 0..200_000 {
            s.push(1.0, 0.0);
        }
        let out = s.take();
        assert!(out[0] > 0.1, "the edge passes");
        let last = out[out.len() - 2];
        assert!(
            last.abs() < 0.01,
            "the AC coupling removes the constant: {last}"
        );
        assert!(out.iter().skip(1).step_by(2).all(|r| *r == 0.0));
    }

    #[test]
    fn an_undrained_buffer_stays_bounded_and_cheap() {
        // twelve seconds of PSG steps with nobody taking the samples (a headless run, a stalled audio device)
        let mut s = Sound::new(3_579_545);
        let steps = 12 * 3_579_545 / u64::from(STEP_CLOCKS);
        let start = std::time::Instant::now();
        for _ in 0..steps {
            s.push(1.0, 0.0);
        }
        let took = start.elapsed();
        assert!(
            s.check_state().is_ok(),
            "the buffer holds {} samples",
            s.out.len()
        );
        assert!(
            s.out.len() >= MAX_SAMPLES,
            "the newest three seconds are kept"
        );
        assert!(
            took.as_secs_f64() < 2.0,
            "{steps} steps took {took:?}: trimming must not move the whole buffer per sample"
        );
    }
}
