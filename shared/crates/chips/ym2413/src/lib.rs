//! Yamaha YM2413 (OPLL): nine FM channels of two operators, or six and five rhythm sounds, playing fifteen built-in instruments and one of
//! the program's own. One sample every 72 input clocks.
//!
//! The envelope, phase and rhythm arithmetic follows ymfm's description of the chip (Aaron Giles, BSD 3-Clause, `LICENSE-ymfm`), and
//! `INSTRUMENTS` is its table: David Viens' and Hubert Lamontagne's free patches, matched to the chip by ear and measurement. The chip
//! sends its channels one after another; here they are added.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Input clocks of one output sample.
pub const CLOCKS_PER_SAMPLE: u32 = 72;

const INSTRUMENTS: [[u8; 8]; 18] = [
    [0x71, 0x61, 0x1E, 0x17, 0xEF, 0x7F, 0x00, 0x17], // violin
    [0x13, 0x41, 0x1A, 0x0D, 0xF8, 0xF7, 0x23, 0x13], // guitar
    [0x13, 0x01, 0x99, 0x00, 0xF2, 0xC4, 0x11, 0x23], // piano
    [0x31, 0x61, 0x0E, 0x07, 0x98, 0x64, 0x70, 0x27], // flute
    [0x22, 0x21, 0x1E, 0x06, 0xBF, 0x76, 0x00, 0x28], // clarinet
    [0x31, 0x22, 0x16, 0x05, 0xE0, 0x71, 0x0F, 0x18], // oboe
    [0x21, 0x61, 0x1D, 0x07, 0x82, 0x8F, 0x10, 0x07], // trumpet
    [0x23, 0x21, 0x2D, 0x14, 0xFF, 0x7F, 0x00, 0x07], // organ
    [0x41, 0x61, 0x1B, 0x06, 0x64, 0x65, 0x10, 0x17], // horn
    [0x61, 0x61, 0x0B, 0x18, 0x85, 0xFF, 0x81, 0x07], // synthesizer
    [0x13, 0x01, 0x83, 0x11, 0xFA, 0xE4, 0x10, 0x04], // harpsichord
    [0x17, 0x81, 0x23, 0x07, 0xF8, 0xF8, 0x22, 0x12], // vibraphone
    [0x61, 0x50, 0x0C, 0x05, 0xF2, 0xF5, 0x29, 0x42], // synthesizer bass
    [0x01, 0x01, 0x54, 0x03, 0xC3, 0x92, 0x03, 0x02], // acoustic bass
    [0x41, 0x41, 0x89, 0x03, 0xF1, 0xE5, 0x11, 0x13], // electric guitar
    [0x01, 0x01, 0x18, 0x0F, 0xDF, 0xF8, 0x6A, 0x6D], // bass drum
    [0x01, 0x01, 0x00, 0x00, 0xC8, 0xD8, 0xA7, 0x48], // hi-hat, snare drum
    [0x05, 0x01, 0x00, 0x00, 0xF8, 0xAA, 0x59, 0x55], // tom-tom, cymbal
];

/// -log2(sin) of a quarter wave (4.8 fixed point) and 2^(1 - x/256) (11 bits).
fn tables() -> &'static ([u16; 256], [u16; 256]) {
    static T: OnceLock<([u16; 256], [u16; 256])> = OnceLock::new();
    T.get_or_init(|| {
        (
            std::array::from_fn(|i| {
                let s = ((2 * i + 1) as f64 * std::f64::consts::PI / 1024.0).sin();
                (-s.log2() * 256.0).round() as u16
            }),
            std::array::from_fn(|i| {
                (2f64.powf(1.0 - (i as f64 + 1.0) / 256.0) * 1024.0).round() as u16
            }),
        )
    })
}

/// Envelope attenuation is in steps of 0.375 dB.
const SILENT: u16 = 0x7F;
/// Attack rates from here are immediate.
const INSTANT: u8 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    /// The old note fades quickly before the new one starts.
    Damp,
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Operator {
    /// 10.10 fixed point.
    phase: u32,
    level: u16,
    state: Phase,
    key: bool,
    /// The attack began since the last sample.
    restarted: bool,
    #[serde(skip)]
    set: Settings,
}

impl Default for Operator {
    fn default() -> Self {
        Self {
            phase: 0,
            level: SILENT,
            state: Phase::Release,
            key: false,
            restarted: false,
            set: Settings::default(),
        }
    }
}

/// What the registers say of an operator.
#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    half_wave: bool,
    tremolo: bool,
    vibrato: bool,
    /// Twice the frequency multiplier.
    multiple: u32,
    /// Total level and key scaling, in 0.09375 dB.
    total: u32,
    sustain: u16,
    /// By `Phase`.
    rates: [u8; 5],
}

/// How much a rate moves the envelope at each of eight steps.
fn increment(rate: u8, step: u32) -> u16 {
    const PATTERN: [[u8; 8]; 4] = [
        [0, 1, 0, 1, 0, 1, 0, 1],
        [0, 1, 0, 1, 1, 1, 0, 1],
        [0, 1, 1, 1, 0, 1, 1, 1],
        [0, 1, 1, 1, 1, 1, 1, 1],
    ];
    let extra = u16::from(PATTERN[usize::from(rate & 3)][step as usize & 7]);
    match rate {
        0 | 1 => 0,
        2..=5 => u16::from(PATTERN[0][step as usize & 7]),
        6 | 7 => u16::from(PATTERN[2][step as usize & 7]),
        8..=47 => extra,
        48..=59 => {
            let base = 1 << ((rate - 48) / 4);
            // the faster steps come on the even ones of the pattern's odd places
            base << extra_fast(rate & 3, step)
        }
        _ => 8,
    }
}

/// Whether a step of a rate of 48 and more doubles.
fn extra_fast(quarter: u8, step: u32) -> u16 {
    u16::from(match quarter {
        0 => false,
        1 => step & 3 == 3,
        2 => step & 1 == 1,
        _ => step & 3 != 0,
    })
}

impl Operator {
    fn attack(&mut self) {
        self.state = Phase::Attack;
        self.restarted = true;
        if self.set.rates[Phase::Attack as usize] >= INSTANT {
            self.level = 0;
        }
    }

    fn set_key(&mut self, key: bool) {
        if key == self.key {
            return;
        }
        self.key = key;
        if !key {
            self.state = Phase::Release;
        } else if self.level < SILENT - 3 {
            self.state = Phase::Damp;
        } else if self.state != Phase::Attack {
            self.attack();
        }
    }

    fn clock_level(&mut self, counter: u32) {
        self.clock_envelope(counter);
        if self.state == Phase::Damp && self.level >= SILENT - 3 {
            self.attack();
        }
    }

    fn clock_phase(&mut self, block_freq: u32, vibrato: i32) {
        let mut fnum = ((block_freq & 0x1FF) << 1) as i32;
        if self.set.vibrato {
            fnum += vibrato * (fnum >> 7) / 8;
        }
        let step = (((fnum as u32) << (block_freq >> 9)) * self.set.multiple) >> 1;
        self.phase = self.phase.wrapping_add(step) & 0xF_FFFF;
    }

    fn clock_envelope(&mut self, counter: u32) {
        // Near 46.5 dB the sound is cut.
        if self.level >= 0x7C && self.state != Phase::Attack {
            self.level = SILENT;
        }
        if self.state == Phase::Attack && self.level == 0 {
            self.state = Phase::Decay;
        }
        if self.state == Phase::Decay && self.level >> 3 == self.set.sustain {
            self.state = Phase::Sustain;
        }
        let attack = self.state == Phase::Attack;
        let mut rate = self.set.rates[self.state as usize];
        let (fraction, burst) = match (rate < 48, attack) {
            (true, true) => (13, 4),
            (true, false) => (13, 1),
            (false, true) => (11, 1),
            (false, false) => {
                rate -= 8;
                (11, 1)
            }
        };
        let shift = u32::from(rate >> 2);
        let counter = counter.wrapping_shl(shift);
        if counter & ((1 << fraction) - 1) >= burst << shift {
            return;
        }
        let by = increment(rate, counter >> shift.max(fraction));
        if !attack {
            self.level = (self.level + by).min(SILENT);
        } else if rate < INSTANT {
            let level = i32::from(self.level);
            self.level = (level + ((!level * i32::from(by)) >> 4)) as u16;
        }
    }

    /// The operator's 13-bit signed wave at a phase of 0-1023.
    fn wave(&self, phase: u32, tremolo: u32) -> i32 {
        if self.level == SILENT {
            return 0;
        }
        let negative = phase & 0x200 != 0;
        let (logsin, exp) = tables();
        let at = if negative && self.set.half_wave {
            0
        } else if phase & 0x100 != 0 {
            !phase & 0xFF
        } else {
            phase & 0xFF
        };
        let am = if self.set.tremolo { tremolo } else { 0 };
        let envelope = (u32::from(self.level) * 4 + self.set.total + am).min(0x1FC);
        let total = u32::from(logsin[at as usize]) + envelope * 4;
        let out = ((u32::from(exp[total as usize & 0xFF]) << 2) >> (total >> 8)) as i32;
        if negative && !self.set.half_wave {
            -out
        } else {
            out
        }
    }

    fn position(&self) -> u32 {
        self.phase >> 10
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Channel {
    /// The modulator and the carrier.
    ops: [Operator; 2],
    /// The modulator's last two outputs and the one before they were taken.
    feedback: [i32; 2],
    modulator: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ym2413 {
    address: u8,
    #[serde(with = "serde_bytes_array")]
    regs: [u8; 0x40],
    channels: [Channel; 9],
    counter: u32,
    tremolo: u16,
    vibrato: u16,
    noise: u32,
    /// The operators' settings are those of the registers.
    #[serde(skip)]
    ready: bool,
}

mod serde_bytes_array {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8; 0x40], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 0x40], D::Error> {
        Vec::<u8>::deserialize(d)?
            .try_into()
            .map_err(|_| D::Error::custom("the YM2413 has 64 registers"))
    }
}

impl Default for Ym2413 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2413 {
    pub fn new() -> Self {
        Self {
            address: 0,
            regs: [0; 0x40],
            channels: Default::default(),
            counter: 0,
            tremolo: 0,
            vibrato: 0,
            noise: 1,
            ready: false,
        }
    }

    pub fn write_address(&mut self, value: u8) {
        self.address = value;
    }

    pub fn write_data(&mut self, value: u8) {
        if let Some(register) = self.regs.get_mut(usize::from(self.address)) {
            *register = value;
            self.ready = false;
        }
    }

    pub fn registers(&self) -> &[u8; 0x40] {
        &self.regs
    }

    /// Refuses a state that no chip can be in.
    pub fn check_state(&self) -> Result<(), String> {
        let sound = self.channels.iter().all(|c| {
            c.ops.iter().all(|o| o.level <= SILENT)
                && [c.modulator, c.feedback[0], c.feedback[1]]
                    .iter()
                    .all(|v| v.abs() < 1 << 13)
        });
        if sound && self.tremolo < 210 * 64 {
            Ok(())
        } else {
            Err("the YM2413's state is out of range".to_string())
        }
    }

    fn rhythm(&self) -> bool {
        self.regs[0x0E] & 0x20 != 0
    }

    fn block_freq(&self, channel: usize) -> u32 {
        u32::from(self.regs[0x20 + channel] & 0x0F) << 8 | u32::from(self.regs[0x10 + channel])
    }

    fn patch(&self, channel: usize) -> [u8; 8] {
        if self.rhythm() && channel >= 6 {
            return INSTRUMENTS[9 + channel];
        }
        match self.regs[0x30 + channel] >> 4 {
            0 => *self.regs.first_chunk().expect("64 registers"),
            n => INSTRUMENTS[usize::from(n) - 1],
        }
    }

    fn apply_registers(&mut self) {
        let drums = if self.rhythm() { self.regs[0x0E] } else { 0 };
        for channel in 0..9 {
            let on = self.regs[0x20 + channel] & 0x10 != 0;
            let drum = |bit: u8| drums >> bit & 1 != 0;
            let keys = match channel {
                6 => [drum(4), drum(4)],
                7 => [drum(0), drum(3)],
                8 => [drum(2), drum(1)],
                _ => [false; 2],
            };
            for (op, key) in keys.into_iter().enumerate() {
                let set = self.settings(channel, op);
                let operator = &mut self.channels[channel].ops[op];
                operator.set = set;
                operator.set_key(on || key);
            }
        }
        self.ready = true;
    }

    fn settings(&self, channel: usize, op: usize) -> Settings {
        const MULTIPLES: [u8; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
        // At the highest octave, by the top four bits of the frequency.
        const KEY_SCALE: [i32; 16] = [
            0, 24, 32, 37, 40, 43, 45, 47, 48, 50, 51, 52, 53, 54, 55, 56,
        ];
        let patch = self.patch(channel);
        let flags = patch[op];
        let block_freq = self.block_freq(channel);
        let volume = self.regs[0x30 + channel];
        let drums = self.rhythm() && channel >= 7;
        let level = match (op, drums) {
            (1, _) => u32::from(volume & 0x0F) * 4,
            (_, true) => u32::from(volume >> 4) * 4,
            _ => u32::from(patch[2] & 0x3F),
        };
        let mut total = level * 8;
        let scale = patch[2 + op] >> 6;
        if scale != 0 {
            let octave = (block_freq >> 9) as i32;
            let base = KEY_SCALE[(block_freq >> 5) as usize & 0x0F] - 8 * (7 - octave);
            total += (base.max(0) as u32) << scale;
        }
        let key_rate = (block_freq >> 8) as u8 >> if flags & 0x10 != 0 { 0 } else { 2 };
        let rate = |r: u8| match r {
            0 => 0,
            r => (r * 4 + key_rate).min(63),
        };
        let release = patch[6 + op] & 0x0F;
        let held = flags & 0x20 != 0;
        let slow = self.regs[0x20 + channel] & 0x20 != 0;
        let after_key = match (op, drums) {
            // a modulator holds until the next note
            (0, false) => 0,
            _ if slow => 5,
            (0, true) => release,
            _ if held => release,
            _ => 7,
        };
        Settings {
            half_wave: patch[3] >> (3 + op) & 1 != 0,
            tremolo: flags & 0x80 != 0,
            vibrato: flags & 0x40 != 0,
            multiple: u32::from(MULTIPLES[usize::from(flags & 0x0F)]),
            total,
            sustain: u16::from(patch[6 + op] >> 4),
            rates: [
                rate(12),
                rate(patch[4 + op] >> 4),
                rate(patch[4 + op] & 0x0F),
                rate(if held { 0 } else { release }),
                rate(after_key),
            ],
        }
    }

    /// One sample: the melody and the rhythm output, a channel's full swing being 255 (rhythm sounds count twice).
    pub fn sample(&mut self) -> [i32; 2] {
        if !self.ready {
            self.apply_registers();
        }
        self.counter = self.counter.wrapping_add(1);
        self.noise = self.noise << 1
            | ((self.noise >> 22 ^ self.noise >> 8 ^ self.noise >> 7 ^ self.noise) & 1);
        let at = u32::from(self.tremolo);
        self.tremolo = if at >= 210 * 64 - 1 { 0 } else { at as u16 + 1 };
        let tremolo = if at < 105 * 64 {
            at
        } else {
            210 * 64 + 63 - at
        } >> 7;
        const VIBRATO: [i32; 8] = [8, 4, 0, -4, -8, -4, 0, 4];
        let vibrato = VIBRATO[usize::from(self.vibrato >> 10 & 7)];
        self.vibrato = self.vibrato.wrapping_add(1);

        let drums = self.rhythm();
        let hold_phase = self.regs[0x0F] & 4 != 0;
        for n in 0..9 {
            let block_freq = self.block_freq(n);
            let channel = &mut self.channels[n];
            channel.feedback = [channel.feedback[1], channel.modulator];
            for op in &mut channel.ops {
                op.clock_level(self.counter);
            }
            let restarted = channel
                .ops
                .each_mut()
                .map(|op| std::mem::take(&mut op.restarted));
            // A carrier's start restarts its modulator's wave with it; a modulator's own start, later when the last note's level
            // had to fade first, restarts nothing. Heard so in Nuked OPLL (the sega family's fm_probe.asm).
            let single = drums && n >= 7;
            let reset = [restarted[usize::from(!single)], restarted[1]];
            for (op, reset) in channel.ops.iter_mut().zip(reset) {
                if reset || hold_phase {
                    op.phase = 0;
                }
                op.clock_phase(block_freq, vibrato);
            }
        }

        let melodic = if drums { 6 } else { 9 };
        let mut melody = 0;
        for n in 0..melodic {
            melody += self.fm(n, tremolo, false);
        }
        let mut drums = 0;
        if melodic == 6 {
            let [hat, snare] = [0, 1].map(|op| &self.channels[7].ops[op]);
            let [tom, cymbal] = [0, 1].map(|op| &self.channels[8].ops[op]);
            let (h, c) = (hat.position(), cymbal.position());
            let ring = ((h >> 2 ^ h >> 7) | (h >> 3 ^ c >> 5) | (c >> 5 ^ c >> 3)) & 1;
            let noise = self.noise >> 23 & 1;
            let seven = (hat.wave(ring << 9 | 0xD0 >> (2 * (noise ^ ring)), tremolo) >> 5)
                + (snare.wave((0x100 << (h >> 8 & 1)) ^ noise << 8, tremolo) >> 5);
            let eight = (tom.wave(tom.position(), tremolo) >> 5)
                + (cymbal.wave(0x100 | ring << 9, tremolo) >> 5);
            drums = 2 * (seven.clamp(-257, 256) + eight.clamp(-257, 256));
            drums += 2 * self.fm(6, tremolo, true);
        }
        [melody, drums]
    }

    /// A channel whose first operator modulates the second.
    fn fm(&mut self, n: usize, tremolo: u32, at_once: bool) -> i32 {
        let feedback = self.patch(n)[3] & 7;
        let channel = &mut self.channels[n];
        let [modulator, carrier] = &channel.ops;
        if channel.modulator == 0
            && channel.feedback == [0; 2]
            && modulator.level == SILENT
            && carrier.level == SILENT
        {
            return 0;
        }
        let own = match feedback {
            0 => 0,
            f => (channel.feedback[0] + channel.feedback[1]) >> (10 - f),
        };
        channel.modulator = modulator.wave(modulator.position().wrapping_add_signed(own), tremolo);
        // the melody's carriers hear the modulator a sample late
        let by = if at_once {
            channel.modulator
        } else {
            channel.feedback[1]
        } >> 1;
        carrier.wave(carrier.position().wrapping_add_signed(by), tremolo) >> 5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(writes: &[(u8, u8)]) -> Ym2413 {
        let mut chip = Ym2413::new();
        for &(register, value) in writes {
            chip.write_address(register);
            chip.write_data(value);
        }
        chip
    }

    fn play(chip: &mut Ym2413, samples: usize) -> Vec<i32> {
        (0..samples).map(|_| chip.sample().iter().sum()).collect()
    }

    /// A4 with the octave and frequency of the data sheet's table (F-number 288, block 4: 440 Hz at 3.58 MHz).
    const A4: [(u8, u8); 3] = [(0x30, 0x80), (0x10, 0x20), (0x20, 0x19)];

    #[test]
    fn the_note_has_the_data_sheets_frequency() {
        // the program's own instrument, a carrier alone
        let mut chip = chip(&[
            (1, 0x21),
            (2, 0x3F),
            (4, 0xF0),
            (5, 0xF0),
            (0x30, 0),
            A4[1],
            A4[2],
        ]);
        let out = play(&mut chip, 49_716);
        let rises = out.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((435..=445).contains(&rises), "{rises} Hz");
        let peak = out.iter().max().unwrap();
        assert!((200..=255).contains(peak), "{peak}");
    }

    #[test]
    fn a_released_note_fades_and_a_volume_step_is_3_db() {
        let peak = |volume: u8| {
            let mut chip = chip(&[(0x30, 0x80 | volume), A4[1], A4[2]]);
            play(&mut chip, 5000).into_iter().max().unwrap() as f64
        };
        let ratio = peak(0) / peak(4);
        assert!((3.8..4.2).contains(&ratio), "12 dB: {ratio}");
        let mut chip = chip(&A4);
        play(&mut chip, 5000);
        chip.write_address(0x20);
        chip.write_data(0x09);
        play(&mut chip, 49_716);
        assert!(play(&mut chip, 1000).iter().all(|&v| v == 0));
    }

    #[test]
    fn every_drum_sounds_and_stops() {
        for bit in 0..5 {
            let mut chip = chip(&[
                (0x16, 0x20),
                (0x26, 0x05),
                (0x17, 0x50),
                (0x27, 0x05),
                (0x18, 0xC0),
                (0x28, 0x01),
                (0x0E, 0x20 | 1 << bit),
            ]);
            let peak = play(&mut chip, 4000).into_iter().max().unwrap();
            assert!(peak > 50, "drum {bit}: {peak}");
            chip.write_address(0x0E);
            chip.write_data(0x20);
            play(&mut chip, 100_000);
            assert!(
                play(&mut chip, 1000).iter().all(|&v| v == 0),
                "drum {bit} stops"
            );
        }
    }

    #[test]
    fn the_rates_steps_are_the_chips() {
        let row = |rate| (0..8).map(|s| increment(rate, s)).collect::<Vec<_>>();
        assert_eq!(row(13), [0, 1, 0, 1, 1, 1, 0, 1]);
        assert_eq!(row(48), [1; 8]);
        assert_eq!(row(49), [1, 1, 1, 2, 1, 1, 1, 2]);
        assert_eq!(row(54), [2, 4, 2, 4, 2, 4, 2, 4]);
        assert_eq!(row(59), [4, 8, 8, 8, 4, 8, 8, 8]);
    }
}
