//! Konami's SCC (K051649): five channels that each play a wave of 32 signed bytes. Facts SC1-SC5 in
//! `machines/msx/docs/hardware-facts.md`.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Channels 4 and 5 share the last of the four waves.
const WAVE_OF: [usize; 5] = [0, 1, 2, 3, 3];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Channel {
    period: u16,
    volume: u8,
    counter: u16,
    position: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scc {
    waves: [[i8; 32]; 4],
    channels: [Channel; 5],
    enabled: u8,
}

impl Scc {
    pub fn new() -> Self {
        Self::default()
    }

    /// The chip's 256 addresses (`$9800-$98FF` in the cartridge): waves, then registers, which cannot be read.
    pub fn read(&self, address: u8) -> u8 {
        let a = usize::from(address);
        match a {
            0x00..0x80 => self.waves[a >> 5][a & 31] as u8,
            0xA0..0xC0 => self.waves[3][a & 31] as u8,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, address: u8, value: u8) {
        let a = usize::from(address);
        match a {
            0x00..0x80 => self.waves[a >> 5][a & 31] = value as i8,
            0x80..0xA0 => match a & 15 {
                r @ 0..10 => {
                    let c = &mut self.channels[r / 2];
                    c.period = if r & 1 == 0 {
                        c.period & 0xF00 | u16::from(value)
                    } else {
                        c.period & 0xFF | u16::from(value & 15) << 8
                    };
                    c.counter = c.period;
                }
                r @ 10..15 => self.channels[r - 10].volume = value & 15,
                _ => self.enabled = value & 31,
            },
            _ => {}
        }
    }

    /// Runs the chip for `clocks` of the CPU's clocks: a channel goes to its wave's next byte every period + 1 of them, and
    /// stands still with a period below 9.
    pub fn tick(&mut self, clocks: u32) {
        for c in &mut self.channels {
            if c.period < 9 {
                continue;
            }
            let mut left = clocks;
            while left > u32::from(c.counter) {
                left -= u32::from(c.counter) + 1;
                c.counter = c.period;
                c.position = (c.position + 1) & 31;
            }
            c.counter -= left as u16;
        }
    }

    /// All channels together, between -1 and 1.
    pub fn output(&self) -> f32 {
        let sum: i32 = self
            .channels
            .iter()
            .enumerate()
            .filter(|(i, _)| self.enabled >> i & 1 != 0)
            .map(|(i, c)| {
                i32::from(self.waves[WAVE_OF[i]][usize::from(c.position)]) * i32::from(c.volume)
            })
            .sum();
        sum as f32 / (5 * 128 * 15) as f32
    }

    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        const NAMES: [(&str, &str); 5] = [
            ("period0", "volume0"),
            ("period1", "volume1"),
            ("period2", "volume2"),
            ("period3", "volume3"),
            ("period4", "volume4"),
        ];
        let mut out = vec![("enabled", u64::from(self.enabled))];
        for (c, (p, v)) in self.channels.iter().zip(NAMES) {
            out.extend([(p, c.period.into()), (v, c.volume.into())]);
        }
        out
    }

    /// Every index a loaded state brings is in range.
    pub fn check_state(&self) -> Result<(), String> {
        if self
            .channels
            .iter()
            .any(|c| c.period > 0xFFF || c.counter > c.period || c.position > 31 || c.volume > 15)
        {
            return Err("the SCC's state is out of range".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_repeats_after_32_times_its_period_and_one() {
        let mut s = Scc::new();
        s.write(0, 100);
        for (r, v) in [(0x80, 99), (0x81, 0), (0x8A, 15), (0x8F, 1)] {
            s.write(r, v);
        }
        let heard: Vec<bool> = (0..6400)
            .map(|_| {
                let o = s.output() > 0.0;
                s.tick(1);
                o
            })
            .collect();
        assert_eq!(heard.iter().filter(|h| **h).count(), 200);
        assert!(heard[..100].iter().all(|h| *h) && heard[3200] && !heard[3199]);
        // the same in one go
        let mut t = Scc::new();
        t.write(0x80, 99);
        t.tick(32 * 100 + 50);
        assert_eq!((t.channels[0].position, t.channels[0].counter), (0, 49));
    }

    #[test]
    fn the_fifth_channel_plays_the_fourth_wave_and_registers_do_not_read() {
        let mut s = Scc::new();
        s.write(0x60, 0x80);
        assert_eq!(
            [s.read(0x60), s.read(0xA0), s.read(0x8F)],
            [0x80, 0x80, 0xFF]
        );
        s.write(0x8E, 15);
        s.write(0x8F, 0x10);
        assert!(s.output() < 0.0);
        s.write(0xA0, 1);
        assert_eq!(s.read(0x60), 0x80, "the mirror is for reading");
    }

    #[test]
    fn short_periods_stand_still() {
        let mut s = Scc::new();
        s.write(0x80, 8);
        s.tick(10_000);
        assert_eq!(s.channels[0].position, 0);
    }
}
