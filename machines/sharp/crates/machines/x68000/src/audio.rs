//! The sound output: the FM chip's samples (62 500 a second) and the ADPCM converter's level, mixed and brought to the host's rate.

use serde::{Deserialize, Serialize};

/// Output samples a second.
pub const RATE: u32 = 44_100;
const FM_RATE: u32 = 62_500;

/// The levels of the two sources in the mix (fact A3).
const FM_GAIN: i32 = 128;
const ADPCM_GAIN: i32 = 2 * 256;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Mixer {
    /// The sample before and its place between two output samples.
    last: [i32; 2],
    phase: u32,
    #[serde(skip)]
    out: Vec<i16>,
}

impl Mixer {
    /// One FM sample with the ADPCM level of its time; `left` and `right` say where the ADPCM voice goes.
    pub(crate) fn push(&mut self, fm: (i32, i32), adpcm: i32, (left, right): (bool, bool)) {
        let voice = |on: bool| if on { adpcm * ADPCM_GAIN } else { 0 };
        let now = [
            (fm.0 * FM_GAIN + voice(left)) >> 8,
            (fm.1 * FM_GAIN + voice(right)) >> 8,
        ];
        // output samples fall between the last sample and this one
        self.phase += RATE;
        if self.phase >= FM_RATE {
            self.phase -= FM_RATE;
            let back = i64::from(self.phase);
            for (a, b) in self.last.iter().zip(now) {
                let v = i64::from(b) - (i64::from(b) - i64::from(*a)) * back / i64::from(RATE);
                self.out.push(v.clamp(-32768, 32767) as i16);
            }
        }
        self.last = now;
        // nobody listens: keep a second at most
        if self.out.len() > 2 * RATE as usize {
            self.out.drain(..RATE as usize);
        }
    }

    pub(crate) fn drain(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_in_is_a_second_out() {
        let mut m = Mixer::default();
        for _ in 0..FM_RATE {
            m.push((512, -512), 0, (true, true));
        }
        let out = m.drain();
        assert_eq!(out.len(), 2 * RATE as usize);
        assert_eq!(out[2000..2002], [256, -256]);
    }
}
