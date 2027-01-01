//! The OKI MSM6295: four voices of 4-bit ADPCM from a 256 KB sample ROM (facts C30-C34 in
//! `machines/arcade/docs/hardware-facts.md`). The chip holds no ROM: the board hands it in.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

const VOICES: usize = 4;
const STEPS: usize = 49;
/// The voice attenuation in 32nds, by the command's low nibble (C33).
const VOLUME: [i32; 16] = [32, 22, 16, 11, 8, 6, 4, 3, 2, 0, 0, 0, 0, 0, 0, 0];
/// How the step index moves, by the nibble's magnitude bits (C32).
const INDEX_SHIFT: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
/// floor(16 * 1.1^step) (C32).
const STEP_SIZE: [i32; STEPS] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Voice {
    playing: bool,
    /// The first byte of the sample.
    start: u32,
    /// The next nibble and the number of nibbles.
    at: u32,
    nibbles: u32,
    signal: i32,
    step: i32,
    volume: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Okim6295 {
    voices: [Voice; VOICES],
    /// The sample number of a start command waiting for its second byte.
    pending: Option<u8>,
}

impl Okim6295 {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Each voice for a debugger: whether it plays, where its sample starts, the next nibble, how many there are, the
    /// step and the volume.
    #[must_use]
    pub fn voices(&self) -> [[u32; 6]; VOICES] {
        self.voices.map(|v| {
            let [step, volume] = [v.step, v.volume].map(i32::cast_unsigned);
            [u32::from(v.playing), v.start, v.at, v.nibbles, step, volume]
        })
    }

    /// Whether every field of a deserialized chip is one it could have reached.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.pending.is_none_or(|n| n < 0x80)
            && self.voices.iter().all(|v| {
                v.start < 0x4_0000
                    && v.nibbles <= 0x8_0000
                    && v.at <= v.nibbles
                    && (-2048..=2047).contains(&v.signal)
                    && (0..STEPS as i32).contains(&v.step)
                    && (0..=32).contains(&v.volume)
            })
    }

    /// The status byte: bits 0-3 say which voices play (C34).
    #[must_use]
    pub fn status(&self) -> u8 {
        self.voices
            .iter()
            .enumerate()
            .fold(0xF0, |s, (n, v)| s | u8::from(v.playing) << n)
    }

    /// A command byte (C30, C31). `rom` holds the sample table and the samples.
    pub fn write(&mut self, value: u8, rom: &[u8]) {
        if let Some(sample) = self.pending.take() {
            self.start(sample, value, rom);
        } else if value & 0x80 != 0 {
            self.pending = Some(value & 0x7F);
        } else {
            for (n, voice) in self.voices.iter_mut().enumerate() {
                if value >> (3 + n) & 1 != 0 {
                    voice.playing = false;
                }
            }
        }
    }

    fn start(&mut self, sample: u8, value: u8, rom: &[u8]) {
        let entry = usize::from(sample) * 8;
        let address = |at: usize| {
            (0..3).fold(0u32, |a, i| {
                a << 8 | u32::from(rom.get(at + i).copied().unwrap_or(0))
            }) & 0x3_FFFF
        };
        let (start, stop) = (address(entry), address(entry + 3));
        for (n, voice) in self.voices.iter_mut().enumerate() {
            // a voice that is still playing ignores the command
            if value >> (4 + n) & 1 != 0 && !voice.playing && start < stop {
                *voice = Voice {
                    playing: true,
                    start,
                    at: 0,
                    nibbles: 2 * (stop - start + 1),
                    signal: 0,
                    step: 0,
                    volume: VOLUME[usize::from(value & 15)],
                };
            }
        }
    }

    /// The next output sample, one every 132 or 165 input clocks: a voice at full volume spans -2048..2047.
    pub fn sample(&mut self, rom: &[u8]) -> i32 {
        let mut out = 0;
        for v in self.voices.iter_mut().filter(|v| v.playing) {
            let byte = rom.get((v.start + v.at / 2) as usize).copied().unwrap_or(0);
            // the high nibble first
            let nibble = byte >> (4 * (1 - (v.at & 1)));
            let step = STEP_SIZE[v.step as usize];
            let mut delta = step / 8;
            for (bit, part) in [(4, step), (2, step / 2), (1, step / 4)] {
                if nibble & bit != 0 {
                    delta += part;
                }
            }
            if nibble & 8 != 0 {
                delta = -delta;
            }
            v.signal = (v.signal + delta).clamp(-2048, 2047);
            v.step = (v.step + INDEX_SHIFT[usize::from(nibble & 7)]).clamp(0, STEPS as i32 - 1);
            out += v.signal * v.volume / 32;
            v.at += 1;
            v.playing = v.at < v.nibbles;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM whose sample 1 is the bytes `data` at $400.
    fn rom(data: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; 0x400 + data.len()];
        let stop = 0x400 + data.len() as u32 - 1;
        rom[8..11].copy_from_slice(&[0, 0x04, 0x00]);
        rom[11..14].copy_from_slice(&stop.to_be_bytes()[1..]);
        rom[0x400..].copy_from_slice(data);
        rom
    }

    #[test]
    fn a_sample_plays_its_nibbles_high_first_and_ends() {
        let rom = rom(&[0x78, 0x88]);
        let mut chip = Okim6295::new();
        chip.write(0x81, &rom);
        chip.write(0x20, &rom);
        assert_eq!(chip.status(), 0xF2);
        // nibble 7 at step size 16: 16 + 8 + 4 + 2; nibble 8 is then minus an eighth of the next size (34)
        assert_eq!(chip.sample(&rom), 30);
        assert_eq!(chip.sample(&rom), 26);
        chip.sample(&rom);
        assert_eq!(chip.status(), 0xF2);
        chip.sample(&rom);
        assert_eq!(chip.status(), 0xF0);
        assert_eq!(chip.sample(&rom), 0);
    }

    #[test]
    fn a_stop_command_silences_its_voices_and_a_busy_voice_keeps_its_sample() {
        let rom = rom(&[0x77; 16]);
        let mut chip = Okim6295::new();
        for value in [0x81, 0x10] {
            chip.write(value, &rom);
        }
        chip.sample(&rom);
        for value in [0x81, 0x19] {
            chip.write(value, &rom);
        }
        assert!(chip.sample(&rom) > 30, "voice 0 went on, not restarted");
        chip.write(0x08, &rom);
        assert_eq!(chip.status(), 0xF0);
    }

    #[test]
    fn attenuation_scales_and_a_bad_entry_plays_nothing() {
        let rom = rom(&[0x77, 0x77]);
        let mut chip = Okim6295::new();
        chip.write(0x81, &rom);
        chip.write(0x12, &rom);
        assert_eq!(chip.sample(&rom), 30 * 16 / 32);
        chip.write(0x82, &rom);
        chip.write(0x20, &rom);
        assert_eq!(chip.status() & 2, 0);
        assert!(chip.valid());
    }

    #[test]
    fn the_step_sizes_are_the_documented_series() {
        for (n, &size) in STEP_SIZE.iter().enumerate() {
            assert_eq!(size, (16.0 * 1.1f64.powi(n as i32)) as i32, "step {n}");
        }
    }
}
