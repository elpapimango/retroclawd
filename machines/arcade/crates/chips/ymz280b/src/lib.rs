//! Yamaha's YMZ280B (PCMD8): eight voices of 4-bit ADPCM, 8-bit or 16-bit PCM from a ROM of up to 16 MB, each with its
//! own pitch, level, pan and loop (facts V40-V48 in `machines/arcade/docs/hardware-facts.md`). The caller runs the chip
//! one output step at a time, [`CLOCKS_PER_STEP`] of its clock each.
#![forbid(unsafe_code)]

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Clocks of the chip's input (16.9344 MHz) in one output step: 88 200 steps a second.
pub const CLOCKS_PER_STEP: u64 = 192;
/// What a full-scale sample at full level comes out as on one side.
pub const FULL_SCALE: i32 = 32768 * 128;
pub const VOICES: usize = 8;

/// A voice moves on to its next sample when its position passes this.
const ONE: u16 = 512;
const FIRST_STEP: i32 = 0x7F;
const LAST_STEP: i32 = 0x6000;
/// What the step size is multiplied by after a code, in 256ths, by the code's lower three bits.
const STEP_SCALE: [i32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];

/// The registers that are not a voice's.
mod reg {
    pub const MEMORY_HIGH: u8 = 0x84;
    pub const MEMORY_MIDDLE: u8 = 0x85;
    pub const MEMORY_LOW: u8 = 0x86;
    pub const IRQ_MASK: u8 = 0xFE;
    pub const CONTROL: u8 = 0xFF;
}
/// The bits of the control register.
mod control {
    pub const KEY_ON: u8 = 0x80;
    pub const MEMORY: u8 = 0x40;
    pub const IRQ: u8 = 0x10;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Format {
    #[default]
    Adpcm,
    Pcm8,
    Pcm16,
}

/// The ADPCM decoder's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Decoder {
    signal: i32,
    step: i32,
}

impl Decoder {
    const START: Decoder = Decoder {
        signal: 0,
        step: FIRST_STEP,
    };

    fn take(&mut self, code: u8) {
        let size = i32::from(code & 7);
        let change = self.step * (2 * size + 1);
        let change = if code & 8 == 0 { change } else { -change };
        self.signal = (self.signal + change / 8).clamp(-32768, 32767);
        self.step = ((self.step * STEP_SCALE[size as usize]) >> 8).clamp(FIRST_STEP, LAST_STEP);
    }
}

/// The addresses count half bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Voice {
    format: Format,
    key: bool,
    looping: bool,
    pitch: u16,
    level: u8,
    pan: u8,
    /// Start, loop start, loop end and end, in the order of their registers.
    addresses: [u32; 4],

    playing: bool,
    /// The sample data ended: the output dies away.
    fading: bool,
    address: u32,
    decoder: Decoder,
    /// The decoder as it was when the loop's start was first passed.
    at_loop: Decoder,
    looped: bool,
    /// The two samples the output lies between, and how far it is from the first, in 512ths.
    samples: [i32; 2],
    position: u16,
}

const START: usize = 0;
const LOOP_START: usize = 1;
const LOOP_END: usize = 2;
const END: usize = 3;

impl Voice {
    fn new() -> Self {
        Voice {
            format: Format::Adpcm,
            key: false,
            looping: false,
            pitch: 0,
            level: 0,
            pan: 0,
            addresses: [0; 4],
            playing: false,
            fading: false,
            address: 0,
            decoder: Decoder::START,
            at_loop: Decoder::START,
            looped: false,
            samples: [0; 2],
            position: ONE,
        }
    }

    fn silent(&self) -> bool {
        !self.playing && !self.fading && self.samples == [0; 2]
    }

    /// 512ths of a sample the voice moves in an output step.
    fn stride(&self) -> u16 {
        let bits = if self.format == Format::Adpcm {
            0xFF
        } else {
            0x1FF
        };
        (self.pitch & bits) + 1
    }

    /// The fewest output steps before the one that plays the last sample.
    fn steps_to_end(&self) -> u32 {
        // a loop may begin past the end
        let end = if self.looping {
            self.addresses[END].min(self.addresses[LOOP_END])
        } else {
            self.addresses[END]
        };
        let length = match self.format {
            Format::Adpcm => 1,
            Format::Pcm8 => 2,
            Format::Pcm16 => 4,
        };
        let samples = end.saturating_sub(self.address).div_ceil(length).max(1);
        let way = u64::from(samples) * u64::from(ONE);
        let steps = way.saturating_sub(self.position.into());
        steps.div_ceil(self.stride().into()) as u32
    }

    /// The level on the left and the right side.
    fn levels(&self) -> [i32; 2] {
        let level = i32::from(self.level);
        match i32::from(self.pan) {
            0 => [level, 0],
            pan @ 1..8 => [level, level * (pan - 1) / 7],
            pan => [level * (15 - pan).min(7) / 7, level],
        }
    }

    fn key_on(&mut self) {
        self.playing = true;
        self.fading = false;
        self.address = self.addresses[START];
        self.decoder = Decoder::START;
        self.at_loop = Decoder::START;
        self.looped = false;
    }

    fn stop(&mut self) {
        self.playing = false;
        self.fading = false;
    }

    /// The next sample, and whether it was the voice's last one.
    fn next_sample(&mut self, rom: &Rom) -> (i32, bool) {
        if !self.playing {
            let last = self.samples[1];
            let sample = if self.fading { last * 15 / 16 } else { 0 };
            self.fading = sample != 0;
            return (sample, false);
        }
        let at = self.address / 2;
        let sample = match self.format {
            Format::Adpcm => {
                let byte = rom.byte(at);
                let low = self.address & 1 != 0;
                self.decoder.take(if low { byte & 15 } else { byte >> 4 });
                self.address += 1;
                self.decoder.signal
            }
            Format::Pcm8 => {
                self.address += 2;
                i32::from(rom.byte(at) as i8) * 256
            }
            Format::Pcm16 => {
                self.address += 4;
                i32::from(i16::from_le_bytes([rom.byte(at), rom.byte(at + 1)]))
            }
        };
        if self.looping {
            if self.address == self.addresses[LOOP_START] && !self.looped {
                self.at_loop = self.decoder;
            }
            if self.address >= self.addresses[LOOP_END] && self.key {
                self.address = self.addresses[LOOP_START];
                self.decoder = self.at_loop;
                self.looped = true;
            }
        }
        let ended = self.address >= self.addresses[END];
        if ended {
            self.playing = false;
            self.fading = true;
        }
        (sample, ended)
    }
}

/// The sample memory; it repeats through the chip's 16 MB.
#[derive(Debug, Clone, Default)]
struct Rom(Arc<Vec<u8>>);

impl Rom {
    fn byte(&self, at: u32) -> u8 {
        let mask = self.0.len().next_power_of_two() - 1;
        self.0.get(at as usize & mask).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ymz280b {
    #[serde(skip)]
    rom: Rom,
    voices: [Voice; VOICES],
    selected: u8,
    /// Voices that played to their end since the status was last read, a bit each.
    ended: u8,
    /// The registers from $80 on as last written; the voices' are in `voices`.
    upper: Vec<u8>,
    /// Where the CPU reads the sample memory, and the byte read ahead.
    memory_at: u32,
    read_ahead: u8,
}

/// Registers from $80 on.
const UPPER: usize = 0x80;

impl Ymz280b {
    pub fn new(rom: Arc<Vec<u8>>) -> Self {
        Ymz280b {
            rom: Rom(rom),
            voices: std::array::from_fn(|_| Voice::new()),
            selected: 0,
            ended: 0,
            upper: vec![0; UPPER],
            memory_at: 0,
            read_ahead: 0,
        }
    }

    /// Takes the sample memory, which a saved state does not hold, from `other`.
    pub fn attach(&mut self, other: &Ymz280b) {
        self.rom = other.rom.clone();
    }

    /// Whether a loaded state is one the chip can be in.
    pub fn valid(&self) -> bool {
        let sample = |s: &i32| (-32768..=32767).contains(s);
        let decoder = |d: &Decoder| sample(&d.signal) && (FIRST_STEP..=LAST_STEP).contains(&d.step);
        self.upper.len() == UPPER
            && self.memory_at < 1 << 24
            && self.voices.iter().all(|v| {
                v.pitch < 512
                    && v.pan < 16
                    && v.position <= 2 * ONE
                    && v.address < 1 << 26
                    && v.addresses.iter().all(|&a| a < 1 << 25)
                    && v.samples.iter().all(sample)
                    && decoder(&v.decoder)
                    && decoder(&v.at_loop)
            })
    }

    fn upper(&self, register: u8) -> u8 {
        self.upper[usize::from(register) - UPPER]
    }

    fn control(&self, bit: u8) -> bool {
        self.upper(reg::CONTROL) & bit != 0
    }

    /// The chip asks for an interrupt.
    pub fn interrupt(&self) -> bool {
        self.control(control::IRQ) && self.ended & self.upper(reg::IRQ_MASK) != 0
    }

    /// At least this many output steps pass before a voice's end brings an interrupt; `None` when none can before the
    /// next register write.
    pub fn quiet_steps(&self) -> Option<u32> {
        let asked = self.upper(reg::IRQ_MASK);
        self.voices
            .iter()
            .enumerate()
            .filter(|(n, v)| self.control(control::IRQ) && asked >> n & 1 != 0 && v.playing)
            .map(|(_, v)| v.steps_to_end())
            .min()
    }

    /// The status as the next read gives it, without its effect.
    pub fn peek_status(&self) -> u8 {
        self.ended
    }

    /// Reads which voices ended, and forgets them.
    pub fn read_status(&mut self) -> u8 {
        std::mem::take(&mut self.ended)
    }

    /// The data port's byte, without the effect of a read.
    pub fn peek_data(&self) -> u8 {
        if self.control(control::MEMORY) {
            self.read_ahead
        } else {
            0xFF
        }
    }

    /// Reads the sample memory through the data port: a byte behind, moving on.
    pub fn read_data(&mut self) -> u8 {
        let byte = self.peek_data();
        if self.control(control::MEMORY) {
            self.read_ahead = self.rom.byte(self.memory_at);
            self.memory_at = (self.memory_at + 1) & 0xFF_FFFF;
        }
        byte
    }

    /// Chooses the register the next write goes to.
    pub fn select(&mut self, register: u8) {
        self.selected = register;
    }

    pub fn write(&mut self, value: u8) {
        if let Some(at) = usize::from(self.selected).checked_sub(UPPER) {
            let old = std::mem::replace(&mut self.upper[at], value);
            self.write_upper(old, value);
        } else {
            self.write_voice(value);
        }
    }

    fn write_voice(&mut self, value: u8) {
        let key_allowed = self.control(control::KEY_ON);
        let voice = &mut self.voices[usize::from(self.selected >> 2 & 7)];
        let which = usize::from(self.selected & 3);
        let bits = u32::from(value);
        // the high, middle and low bytes of the addresses, which the chip counts in bytes
        let mut address = |shift: u32| {
            let a = &mut voice.addresses[which];
            *a = *a & !(0x1FE << shift) | bits << (shift + 1);
        };
        match self.selected >> 5 {
            1 => address(16),
            2 => address(8),
            3 => address(0),
            _ => match which {
                0 => voice.pitch = voice.pitch & 0x100 | u16::from(value),
                1 => {
                    voice.pitch = voice.pitch & 0xFF | u16::from(value & 1) << 8;
                    voice.looping = value & 0x10 != 0;
                    let format = match value >> 5 & 3 {
                        0 => None,
                        1 => Some(Format::Adpcm),
                        2 => Some(Format::Pcm8),
                        _ => Some(Format::Pcm16),
                    };
                    // without a format the key counts as released
                    let key = value & 0x80 != 0 && format.is_some();
                    voice.format = format.unwrap_or(voice.format);
                    if key && !voice.key && key_allowed {
                        voice.key_on();
                    } else if !key && voice.key {
                        voice.stop();
                    }
                    voice.key = key;
                }
                2 => voice.level = value,
                _ => voice.pan = value & 15,
            },
        }
    }

    fn write_upper(&mut self, old: u8, value: u8) {
        match self.selected {
            reg::MEMORY_LOW => {
                let high = [reg::MEMORY_HIGH, reg::MEMORY_MIDDLE].map(|r| self.upper(r));
                self.memory_at = u32::from_be_bytes([0, high[0], high[1], value]);
                if self.control(control::MEMORY) {
                    self.read_ahead = self.rom.byte(self.memory_at);
                }
            }
            reg::CONTROL => match (old & control::KEY_ON != 0, value & control::KEY_ON != 0) {
                (true, false) => self.voices.iter_mut().for_each(Voice::stop),
                (false, true) => {
                    for voice in self.voices.iter_mut().filter(|v| v.key && v.looping) {
                        voice.playing = true;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// One output step: the left and the right side, [`FULL_SCALE`] for one voice at its loudest.
    pub fn step(&mut self) -> [i32; 2] {
        let mut out = [0; 2];
        for (n, voice) in self.voices.iter_mut().enumerate() {
            if voice.silent() {
                // the next sound starts at once
                voice.position = ONE;
                continue;
            }
            if voice.position >= ONE {
                voice.position -= ONE;
                let (sample, ended) = voice.next_sample(&self.rom);
                voice.samples = [voice.samples[1], sample];
                self.ended |= u8::from(ended) << n;
            }
            let [from, to] = voice.samples;
            let at = i32::from(voice.position);
            let between = (from * (i32::from(ONE) - at) + to * at) >> 9;
            for (side, level) in out.iter_mut().zip(voice.levels()) {
                *side += between * level / 2;
            }
            voice.position += voice.stride();
        }
        out
    }

    /// The registers from $80 on as last written, for a debugger.
    pub fn upper_registers(&self) -> &[u8] {
        &self.upper
    }

    /// What a voice was told and what it is doing, for a debugger.
    pub fn voice(&self, n: usize) -> [(&'static str, u32); 14] {
        let v = &self.voices[n % VOICES];
        [
            ("format", v.format as u32 + 1),
            ("key", v.key.into()),
            ("looping", v.looping.into()),
            ("pitch", v.pitch.into()),
            ("level", v.level.into()),
            ("pan", v.pan.into()),
            ("start", v.addresses[START] / 2),
            ("loop_start", v.addresses[LOOP_START] / 2),
            ("loop_end", v.addresses[LOOP_END] / 2),
            ("end", v.addresses[END] / 2),
            ("playing", v.playing.into()),
            ("address", v.address / 2),
            ("step", v.decoder.step as u32),
            ("sample", v.samples[1] as u32),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(rom: &[u8]) -> Ymz280b {
        Ymz280b::new(Arc::new(rom.to_vec()))
    }

    fn set(chip: &mut Ymz280b, register: u8, value: u8) {
        chip.select(register);
        chip.write(value);
    }

    /// Voice 1 on bytes `start..end` at full level in the middle, one sample every output step.
    fn play(chip: &mut Ymz280b, mode: u8, start: u8, end: u8) {
        set(chip, 0xFF, 0x90);
        set(chip, 0xFE, 0x02);
        set(chip, 0x64, start);
        set(chip, 0x67, end);
        set(chip, 0x04, 0xFF);
        set(chip, 0x06, 0xFF);
        set(chip, 0x07, 8);
        set(chip, 0x05, mode | 1);
    }

    /// The samples of one side without the level, each one step late.
    fn samples(chip: &mut Ymz280b, count: usize) -> Vec<i32> {
        chip.step();
        (0..count).map(|_| chip.step()[0] * 2 / 255).collect()
    }

    #[test]
    fn eight_bit_samples_play_to_the_end_and_interrupt() {
        let mut chip = chip(&[0, 0x10, 0x20, 0xF0]);
        play(&mut chip, 0xC0, 1, 4);
        assert!(chip.quiet_steps().is_some() && !chip.interrupt());
        assert_eq!(samples(&mut chip, 3), [0x1000, 0x2000, -0x1000]);
        assert!(chip.interrupt());
        assert_eq!(chip.read_status(), 2);
        assert!(!chip.interrupt() && chip.peek_status() == 0);
        // the last sample dies away
        let tail = samples(&mut chip, 200);
        assert!(tail.is_sorted() && tail[0] < 0 && tail[199] == 0);
    }

    #[test]
    fn sixteen_bit_samples_have_their_low_byte_first() {
        let mut chip = chip(&[0x34, 0x12, 0xFE, 0xFF]);
        play(&mut chip, 0xE0, 0, 4);
        assert_eq!(samples(&mut chip, 2), [0x1234, -2]);
    }

    #[test]
    fn adpcm_takes_the_high_half_first_and_adapts_its_step() {
        let mut chip = chip(&[0x70, 0x80]);
        play(&mut chip, 0xA0, 0, 2);
        // the pitch has eight bits here: half a sample a step
        let all = samples(&mut chip, 8);
        let first = 127 * 15 / 8;
        let step = (127 * 614) >> 8;
        let second = first + step / 8;
        let step = (step * 230) >> 8;
        let third = second - step / 8;
        assert_eq!([all[1], all[3], all[5]], [first, second, third]);
        // the level takes a 255th of a sample off now and then
        assert!(((first + second) / 2 - all[2]).abs() <= 1);
    }

    #[test]
    fn a_loop_repeats_until_the_key_is_released() {
        let mut chip = chip(&[1, 2, 3, 4]);
        set(&mut chip, 0x65, 1);
        set(&mut chip, 0x66, 3);
        play(&mut chip, 0xD0, 0, 4);
        let all: Vec<i32> = samples(&mut chip, 6).iter().map(|s| s >> 8).collect();
        assert_eq!(all, [1, 2, 3, 2, 3, 2]);
        set(&mut chip, 0x05, 0x51);
        samples(&mut chip, 2);
        assert_eq!(chip.step(), [0, 0]);
        assert_eq!(chip.read_status(), 0);
    }

    #[test]
    fn the_look_ahead_finds_the_step_of_the_interrupt() {
        // each format, at odd pitches
        for (mode, pitch) in [(0xA0, 0x00), (0xA0, 0x93), (0xC0, 0x55), (0xE0, 0xFE)] {
            let mut chip = chip(&[0x35; 256]);
            play(&mut chip, mode & 0x60, 3, 200);
            set(&mut chip, 0x04, pitch);
            set(&mut chip, 0x05, mode);
            let quiet = chip.quiet_steps().unwrap();
            for left in (0..quiet).rev() {
                chip.step();
                assert!(!chip.interrupt());
                assert_eq!(chip.quiet_steps(), Some(left), "{mode:X} {pitch:X}");
            }
            chip.step();
            assert!(chip.interrupt(), "{mode:X} {pitch:X}");
        }
    }

    #[test]
    fn the_pan_turns_one_side_down() {
        let mut chip = chip(&[0x40; 64]);
        play(&mut chip, 0xC0, 0, 64);
        let mut sides = |pan| {
            set(&mut chip, 0x07, pan);
            chip.step();
            chip.step()
        };
        let [full, same] = sides(8);
        assert!(full == same && full == 0x4000 * 255 / 2);
        assert_eq!(sides(1), [full, 0]);
        assert_eq!(sides(15), [0, full]);
        let [left, right] = sides(4);
        assert!(left == full && right == 0x4000 * (255 * 3 / 7) / 2);
    }

    #[test]
    fn the_key_switch_of_the_whole_chip_stops_every_voice() {
        let mut chip = chip(&[0x40; 64]);
        play(&mut chip, 0xC0, 0, 64);
        samples(&mut chip, 4);
        set(&mut chip, 0xFF, 0x10);
        samples(&mut chip, 2);
        assert_eq!(chip.step(), [0, 0]);
        assert!(chip.quiet_steps().is_none());
    }

    #[test]
    fn the_cpu_reads_the_sample_memory_a_byte_behind() {
        let mut chip = chip(&[10, 11, 12, 13]);
        assert_eq!(chip.read_data(), 0xFF);
        set(&mut chip, 0xFF, 0x40);
        set(&mut chip, 0x86, 1);
        assert_eq!([(); 3].map(|()| chip.read_data()), [11, 11, 12]);
        assert!(chip.valid());
    }
}
