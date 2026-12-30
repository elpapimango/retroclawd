//! The TIA's two sound channels: a 5-bit frequency divider in front of 4, 5 and 9-bit polynomial counters,
//! chosen by `AUDC`, and a 4-bit volume. Stella Programmer's Guide, "Channel"; the circuit is clocked twice a line.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Channel {
    pub control: u8,
    pub frequency: u8,
    pub volume: u8,
    count: u8,
    /// Divides the audio clock by 3 for the modes 12 to 15.
    third: u8,
    poly4: u8,
    poly5: u8,
    poly9: u16,
    /// Position in the 31-step pattern (18 high, 13 low).
    div31: u8,
    out: bool,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            control: 0,
            frequency: 0,
            volume: 0,
            count: 0,
            third: 0,
            poly4: 0x0f,
            poly5: 0x1f,
            poly9: 0x1ff,
            div31: 0,
            out: false,
        }
    }
}

impl Channel {
    pub fn clock(&mut self) {
        if self.control >= 12 {
            self.third = (self.third + 1) % 3;
            if self.third != 0 {
                return;
            }
        }
        if self.count < self.frequency & 0x1f {
            self.count += 1;
            return;
        }
        self.count = 0;
        // x^5 + x^3 + 1
        let bit5 = (self.poly5 ^ (self.poly5 >> 2)) & 1;
        self.poly5 = (self.poly5 >> 1) | (bit5 << 4);
        self.div31 = (self.div31 + 1) % 31;
        let edge31 = self.div31 == 0 || self.div31 == 18;
        match self.control & 0x0f {
            0 | 11 => self.out = true,
            1 => self.step4(),
            2 => {
                if edge31 {
                    self.step4();
                }
            }
            3 => {
                if self.poly5 & 1 != 0 {
                    self.step4();
                }
            }
            4 | 5 | 12 | 13 => self.out = !self.out,
            6 | 10 | 14 => self.out = self.div31 < 18,
            7 | 9 => self.out = self.poly5 & 1 != 0,
            8 => {
                // x^9 + x^5 + 1
                let bit = (self.poly9 ^ (self.poly9 >> 4)) & 1;
                self.poly9 = (self.poly9 >> 1) | (bit << 8);
                self.out = self.poly9 & 1 != 0;
            }
            _ => {
                if self.poly5 & 1 != 0 {
                    self.out = !self.out;
                }
            }
        }
    }

    /// x^4 + x^3 + 1
    fn step4(&mut self) {
        let bit = (self.poly4 ^ (self.poly4 >> 1)) & 1;
        self.poly4 = (self.poly4 >> 1) | (bit << 3);
        self.out = self.poly4 & 1 != 0;
    }

    /// The volume when the waveform is high, 0 to 15.
    fn level(&self) -> u8 {
        if self.out { self.volume & 0x0f } else { 0 }
    }
}

/// Both voices on the chip's one output, 0.0 to 0.5. They pull it together through resistors, so it is not a straight line: with
/// `s` the sum of the volumes it is `2 s / (30 + s)` of the full level. That is Stella's output to the last bit for every sum tried
/// (`scenarios/consoles/sound.py`); ProSystem's is straight.
#[must_use]
pub fn mix(voices: &[Channel; 2]) -> f32 {
    let sum = f32::from(voices[0].level() + voices[1].level());
    sum / (30.0 + sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_volumes_are_louder_than_their_share() {
        let level = |a, b| {
            let voice = |volume| Channel {
                out: true,
                volume,
                ..Channel::default()
            };
            (mix(&[voice(a), voice(b)]) * 2.0 * 32767.0) as i32
        };
        assert_eq!(
            [(0, 0), (1, 0), (2, 0), (15, 0), (8, 8), (15, 15)].map(|(a, b)| level(a, b)),
            [0, 2114, 4095, 21844, 22794, 32767]
        );
    }
}
