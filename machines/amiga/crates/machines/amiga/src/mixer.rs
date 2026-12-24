//! The audio output: the chip's sample, which changes at colour clock rate, averaged over each output sample (a box filter), as stereo 16-bit,
//! then through the A500's output filters (fact Y9, [O]: measured against the reference with sine tones, LED off and on): a one-pole low-pass at
//! 4470 Hz always, and while the power LED is lit (CIA-A PA1 low) two more one-poles at 4200 Hz.

/// Output rate (the host's `AUDIO_SAMPLE_RATE`).
pub const RATE: u32 = 44_100;

/// The cut-off of the always-on stage and of each of the two LED stages (fact Y9).
const FIXED_HZ: f64 = 4470.0;
const LED_HZ: f64 = 4200.0;

fn alpha(hz: f64) -> f32 {
    (1.0 - (-2.0 * std::f64::consts::PI * hz / f64::from(RATE)).exp()) as f32
}

/// One channel of the filter chain: the three one-pole states.
#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Chain {
    s: [f32; 3],
}

impl Chain {
    fn run(&mut self, x: f32, led: bool) -> f32 {
        self.s[0] += alpha(FIXED_HZ) * (x - self.s[0]);
        if !led {
            // keep the LED stages following the signal so switching them on does not click
            self.s[1] = self.s[0];
            self.s[2] = self.s[0];
            return self.s[0];
        }
        self.s[1] += alpha(LED_HZ) * (self.s[0] - self.s[1]);
        self.s[2] += alpha(LED_HZ) * (self.s[1] - self.s[2]);
        self.s[2]
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Mixer {
    left: i64,
    right: i64,
    count: i64,
    phase: u32,
    /// Colour clocks per second (PAL).
    cc_hz: u32,
    out: Vec<i16>,
    led: bool,
    chain: [Chain; 2],
}

impl Mixer {
    pub(crate) fn new(cc_hz: u32) -> Self {
        Self {
            cc_hz,
            ..Self::default()
        }
    }

    /// The power LED (and so the second filter) is on.
    pub(crate) fn set_led(&mut self, on: bool) {
        self.led = on;
    }

    /// One colour clock of output, `(left, right)` before the 16-bit clamp. True when it completed an output sample.
    pub(crate) fn push(&mut self, l: i32, r: i32) -> bool {
        self.left += i64::from(l);
        self.right += i64::from(r);
        self.count += 1;
        self.phase += RATE;
        let complete = self.phase >= self.cc_hz;
        if complete {
            self.phase -= self.cc_hz;
            let n = self.count.max(1);
            let l = self.chain[0].run((self.left / n) as f32, self.led);
            let r = self.chain[1].run((self.right / n) as f32, self.led);
            self.out.push(l.round().clamp(-32768.0, 32767.0) as i16);
            self.out.push(r.round().clamp(-32768.0, 32767.0) as i16);
            self.left = 0;
            self.right = 0;
            self.count = 0;
        }
        complete
    }

    /// Mixes another source at the output rate (the CD32's CD sound, which no filter of the Amiga touches) into the last sample.
    pub(crate) fn add_to_last(&mut self, l: i32, r: i32) {
        if let Some([left, right]) = self.out.last_chunk_mut() {
            *left = (i32::from(*left) + l).clamp(-32768, 32767) as i16;
            *right = (i32::from(*right) + r).clamp(-32768, 32767) as i16;
        }
    }

    pub(crate) fn drain(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gain of the chain at `hz` for a full-scale sine, from the output's RMS over its last half second.
    fn gain(hz: f64, led: bool) -> f64 {
        let mut m = Mixer::new(3_546_895);
        m.set_led(led);
        let a = 16256.0;
        for n in 0..3_546_895u64 {
            let x = (a * (2.0 * std::f64::consts::PI * hz * n as f64 / 3_546_895.0).sin()) as i32;
            m.push(x, 0);
        }
        let out = m.drain();
        let left: Vec<f64> = out
            .iter()
            .step_by(2)
            .skip(out.len() / 4)
            .map(|v| f64::from(*v))
            .collect();
        let rms = (left.iter().map(|v| v * v).sum::<f64>() / left.len() as f64).sqrt();
        rms / (a / 2f64.sqrt())
    }

    /// Fact Y9 [O]: the gains measured in the reference with sine tones (RMS of the filtered tone over the unfiltered one).
    #[test]
    fn the_output_filters_attenuate_like_the_measured_figures() {
        for (hz, off, on) in [
            (447.0, 0.995, 0.985),
            (1788.0, 0.929, 0.791),
            (3575.0, 0.781, 0.449),
        ] {
            let (g_off, g_on) = (gain(hz, false), gain(hz, true));
            assert!(
                (g_off - off).abs() < 0.03,
                "{hz} Hz LED off: {g_off:.3} against {off}"
            );
            assert!(
                (g_on - on).abs() < 0.03,
                "{hz} Hz LED on: {g_on:.3} against {on}"
            );
        }
    }

    #[test]
    fn a_sample_is_made_from_the_clocks_it_spans_and_the_rate_is_44100() {
        let mut m = Mixer::new(3_546_895);
        for _ in 0..3_546_895 {
            m.push(1000, -1000);
        }
        // one second of colour clocks makes 44100 stereo frames (the filters settle on a constant input)
        let out = m.drain();
        assert_eq!(out.len(), 2 * 44_100);
        assert!((i32::from(out[out.len() - 2]) - 1000).abs() <= 1);
        assert!((i32::from(out[out.len() - 1]) + 1000).abs() <= 1);
    }
}
