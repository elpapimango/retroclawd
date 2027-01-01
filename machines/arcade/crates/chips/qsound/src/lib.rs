//! Capcom's QSound chip, the DL-1425 (facts P41-P42 in `machines/arcade/docs/hardware-facts.md`): what the program in its
//! mask ROM does, one stereo sample at a time. The volume tables and filters are read from that ROM, which the game's
//! set brings along.
#![forbid(unsafe_code)]

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Stereo samples a second: 60 MHz / 2 / 1248.
pub const RATE: u32 = 24_038;
/// Bytes of the chip's ROM that are used.
pub const ROM_BYTES: usize = 0x2000;

const VOICES: usize = 16;
const ADPCM_VOICES: usize = 3;
const ALL_VOICES: usize = VOICES + ADPCM_VOICES;

/// Where the chip's ROM (in words) holds the panning tables, the first of them in the middle.
const PAN_CENTRE: u16 = 0x110 + 0x10;
/// From a panning entry to the same one for the wet mix, and for the right side.
const PAN_WET: u16 = 98;
const PAN_RIGHT: u16 = 196;
/// The ADPCM step factors, the one for 0.
const ADPCM_STEPS: u16 = 0x9DC + 8;
const FILTERS: u16 = 0xD53;
const FILTER_TAPS: usize = 95;
const SHORT_FILTER_TAPS: [usize; 2] = [45, 44];
const SHORT_FILTERS: [u16; 2] = [0xF73, 0xFA4];

/// Register `$E3` names the program's next state by its address in the ROM.
mod state {
    pub const RESTART_2: u16 = 0x61A;
    pub const LOAD_FILTERS_1: u16 = 0x039;
    pub const LOAD_FILTERS_2: u16 = 0x04F;
    pub const PLAY_1: u16 = 0x314;
    pub const PLAY_2: u16 = 0x6B2;
}

const DELAY_LINE: usize = 51;
const ECHO_LINE: usize = 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Voice {
    bank: u16,
    address: i16,
    phase: u16,
    rate: u16,
    loop_length: i16,
    end: i16,
    volume: i16,
    echo: i16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Adpcm {
    start: u16,
    end: u16,
    bank: u16,
    volume: i16,
    play: u16,
    playing_volume: i16,
    step: i16,
    address: u16,
}

/// A filter's taps and what it has heard. `history` holds the last inputs twice, so that they are always in one piece.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Filter {
    table: u16,
    taps: Vec<i16>,
    history: Vec<i16>,
    at: usize,
}

impl Filter {
    fn load(&mut self, rom: &[u16], taps: usize) {
        self.taps = (0..taps)
            .map(|i| rom_word(rom, self.table.wrapping_add(i as u16)))
            .collect();
        self.history.resize(2 * (taps - 1), 0);
        self.at = 0;
    }

    fn run(&mut self, input: i16) -> i32 {
        // a program state entered without loading the filters
        if self.taps.is_empty() {
            return 0;
        }
        let length = self.taps.len() - 1;
        let sum = self.taps[..length]
            .iter()
            .zip(&self.history[self.at..self.at + length])
            .fold(0i32, |sum, (&tap, &heard)| {
                sum.wrapping_add(i32::from(tap) * i32::from(heard))
            })
            .wrapping_add(i32::from(self.taps[length]) * i32::from(input));
        self.history[self.at] = input;
        self.history[self.at + length] = input;
        self.at = (self.at + 1) % length;
        (sum << 2).wrapping_neg()
    }

    fn valid(&self) -> bool {
        let taps = self.taps.len();
        match taps {
            0 => self.history.is_empty(),
            _ => {
                (taps == FILTER_TAPS || SHORT_FILTER_TAPS.contains(&taps))
                    && self.history.len() == 2 * (taps - 1)
                    && self.at < taps - 1
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Delay {
    delay: i16,
    volume: i16,
    line: Vec<i16>,
    write: usize,
    read: usize,
}

impl Default for Delay {
    fn default() -> Self {
        Delay {
            delay: 0,
            volume: 0x3FFF,
            line: vec![0; DELAY_LINE],
            write: 0,
            read: 0,
        }
    }
}

impl Delay {
    fn run(&mut self, input: i32) -> i32 {
        self.line[self.write] = (input >> 16) as i16;
        self.write = (self.write + 1) % DELAY_LINE;
        let output = i32::from(self.line[self.read]) * i32::from(self.volume);
        self.read = (self.read + 1) % DELAY_LINE;
        output
    }

    fn set_length(&mut self) {
        // the program's own 16-bit subtraction
        let at = (self.write as i16).wrapping_sub(self.delay);
        self.read = at.rem_euclid(DELAY_LINE as i16) as usize;
    }

    fn valid(&self) -> bool {
        self.line.len() == DELAY_LINE && self.write < DELAY_LINE && self.read < DELAY_LINE
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Echo {
    end: u16,
    feedback: i16,
    last: i16,
    line: Vec<i16>,
    at: usize,
}

impl Echo {
    fn new(end: u16) -> Echo {
        Echo {
            end,
            feedback: 0,
            last: 0,
            line: vec![0; ECHO_LINE],
            at: 0,
        }
    }

    fn run(&mut self, input: i32, length: usize) -> i16 {
        let heard = self.line[self.at];
        let smooth = (i32::from(heard) + i32::from(self.last)) >> 1;
        self.last = heard;
        let sum = input.wrapping_add((smooth * i32::from(self.feedback)) << 2);
        self.line[self.at] = (sum >> 16) as i16;
        self.at += 1;
        if self.at >= length {
            self.at = 0;
        }
        smooth as i16
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QSound {
    #[serde(skip)]
    rom: Arc<Vec<u16>>,
    #[serde(skip)]
    samples: Arc<Vec<u8>>,
    voices: [Voice; VOICES],
    adpcm: [Adpcm; ADPCM_VOICES],
    pan: [u16; ALL_VOICES],
    output: [i16; ALL_VOICES],
    echo: Echo,
    /// Left and right of each.
    filters: [Filter; 2],
    dry_filters: [Filter; 2],
    wet: [Delay; 2],
    dry: [Delay; 2],
    delays_changed: u16,
    state: u16,
    next_state: u16,
    count: u32,
    ready: bool,
    latch: u16,
    out: [i16; 2],
}

fn rom_word(rom: &[u16], at: u16) -> i16 {
    rom[usize::from(at & 0xFFF)] as i16
}

impl QSound {
    /// The chip with the ROM inside it (little-endian words) and the sample ROMs. A ROM that is too short is an error.
    pub fn new(rom: &[u8], samples: Arc<Vec<u8>>) -> Result<Self, String> {
        let rom = rom
            .get(..ROM_BYTES)
            .ok_or("the QSound chip's ROM is too short")?;
        let rom = rom
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&w| u16::from_le_bytes(w))
            .collect();
        Ok(QSound {
            rom: Arc::new(rom),
            samples,
            voices: Default::default(),
            adpcm: Default::default(),
            pan: [PAN_CENTRE; ALL_VOICES],
            output: [0; ALL_VOICES],
            echo: Echo::new(0),
            filters: Default::default(),
            dry_filters: Default::default(),
            wet: Default::default(),
            dry: Default::default(),
            delays_changed: 0,
            state: 0,
            next_state: 0,
            count: 0,
            ready: false,
            latch: 0,
            out: [0; 2],
        })
    }

    /// Takes the ROMs, which a loaded state does not carry, from the running chip.
    pub fn attach(&mut self, other: &QSound) {
        self.rom = other.rom.clone();
        self.samples = other.samples.clone();
    }

    /// Whether a loaded state is one this chip can be in.
    pub fn valid(&self) -> bool {
        self.filters
            .iter()
            .chain(&self.dry_filters)
            .all(Filter::valid)
            && self.count < 6
            && self.wet.iter().chain(&self.dry).all(Delay::valid)
            && self.echo.line.len() == ECHO_LINE
            && self.echo.at < ECHO_LINE
    }

    /// Bit 7 is set when the chip can take a register.
    pub fn status(&self) -> u8 {
        if self.ready { 0x80 } else { 0 }
    }

    /// The host's three ports: the high and low byte of a value, and the register it goes to.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0 => self.latch = self.latch & 0x00FF | u16::from(value) << 8,
            1 => self.latch = self.latch & 0xFF00 | u16::from(value),
            2 => self.set_register(value, self.latch),
            _ => {}
        }
    }

    fn set_register(&mut self, register: u8, value: u16) {
        self.ready = false;
        let r = usize::from(register);
        let signed = value as i16;
        match register {
            0x00..=0x7F => {
                let voice = &mut self.voices[r >> 3];
                match r & 7 {
                    // the bank is the next voice's
                    0 => self.voices[((r >> 3) + 1) % VOICES].bank = value,
                    1 => voice.address = signed,
                    2 => voice.rate = value,
                    3 => voice.phase = value,
                    4 => voice.loop_length = signed,
                    5 => voice.end = signed,
                    6 => voice.volume = signed,
                    _ => {}
                }
            }
            0x80..=0x92 => self.pan[r - 0x80] = value,
            0x93 => self.echo.feedback = signed,
            0xBA..=0xC9 => self.voices[r - 0xBA].echo = signed,
            0xCA..=0xD5 => {
                let voice = &mut self.adpcm[(r - 0xCA) / 4];
                match (r - 0xCA) % 4 {
                    0 => voice.start = value,
                    1 => voice.end = value,
                    2 => voice.bank = value,
                    _ => voice.volume = signed,
                }
            }
            0xD6..=0xD8 => self.adpcm[r - 0xD6].play = value,
            0xD9 => self.echo.end = value,
            0xDA | 0xDC => self.filters[(r - 0xDA) / 2].table = value,
            0xDB | 0xDD => self.dry_filters[(r - 0xDB) / 2].table = value,
            0xDE | 0xE0 => self.wet[(r - 0xDE) / 2].delay = signed,
            0xDF | 0xE1 => self.dry[(r - 0xDF) / 2].delay = signed,
            0xE2 => self.delays_changed = value,
            0xE3 => self.next_state = value,
            0xE4 | 0xE6 => self.wet[(r - 0xE4) / 2].volume = signed,
            0xE5 | 0xE7 => self.dry[(r - 0xE5) / 2].volume = signed,
            _ => {}
        }
    }

    /// The registers as they stand, by number. Those of a voice that plays move on.
    pub fn registers(&self) -> Vec<u16> {
        (0..=0xE7).map(|r| self.register(r)).collect()
    }

    fn register(&self, r: usize) -> u16 {
        match r {
            0x00..=0x7F => {
                let voice = &self.voices[r >> 3];
                match r & 7 {
                    0 => self.voices[((r >> 3) + 1) % VOICES].bank,
                    1 => voice.address as u16,
                    2 => voice.rate,
                    3 => voice.phase,
                    4 => voice.loop_length as u16,
                    5 => voice.end as u16,
                    6 => voice.volume as u16,
                    _ => 0,
                }
            }
            0x80..=0x92 => self.pan[r - 0x80],
            0x93 => self.echo.feedback as u16,
            0xBA..=0xC9 => self.voices[r - 0xBA].echo as u16,
            0xCA..=0xD5 => {
                let voice = &self.adpcm[(r - 0xCA) / 4];
                match (r - 0xCA) % 4 {
                    0 => voice.start,
                    1 => voice.end,
                    2 => voice.bank,
                    _ => voice.volume as u16,
                }
            }
            0xD6..=0xD8 => self.adpcm[r - 0xD6].play,
            0xD9 => self.echo.end,
            0xDA | 0xDC => self.filters[(r - 0xDA) / 2].table,
            0xDB | 0xDD => self.dry_filters[(r - 0xDB) / 2].table,
            0xDE | 0xE0 => self.wet[(r - 0xDE) / 2].delay as u16,
            0xDF | 0xE1 => self.dry[(r - 0xDF) / 2].delay as u16,
            0xE2 => self.delays_changed,
            0xE3 => self.next_state,
            0xE4 | 0xE6 => self.wet[(r - 0xE4) / 2].volume as u16,
            0xE5 | 0xE7 => self.dry[(r - 0xE5) / 2].volume as u16,
            _ => 0,
        }
    }

    /// The next sample, left and right.
    pub fn sample(&mut self) -> [i16; 2] {
        match self.state {
            state::PLAY_1 | state::PLAY_2 => self.play(),
            state::LOAD_FILTERS_1 => {
                for filter in &mut self.filters {
                    filter.load(&self.rom, FILTER_TAPS);
                }
                self.next_state = state::PLAY_1;
                self.state = state::PLAY_1;
            }
            state::LOAD_FILTERS_2 => {
                for filter in &mut self.filters {
                    filter.load(&self.rom, SHORT_FILTER_TAPS[0]);
                }
                for filter in &mut self.dry_filters {
                    filter.load(&self.rom, SHORT_FILTER_TAPS[1]);
                }
                self.next_state = state::PLAY_2;
                self.state = state::PLAY_2;
            }
            _ => self.start(),
        }
        self.out
    }

    /// Clears everything, over three samples.
    fn start(&mut self) {
        match self.count {
            0 => {}
            1 => {
                self.count = 2;
                return;
            }
            _ => {
                self.count = 0;
                self.state = self.next_state;
                return;
            }
        }
        self.voices = Default::default();
        self.adpcm = Default::default();
        self.voices.iter_mut().for_each(|v| v.bank = 0x8000);
        self.adpcm.iter_mut().for_each(|v| v.bank = 0x8000);
        self.pan = [PAN_CENTRE; ALL_VOICES];
        self.output = [0; ALL_VOICES];
        self.filters = Default::default();
        self.dry_filters = Default::default();
        self.wet = Default::default();
        self.dry = Default::default();
        if self.state == state::RESTART_2 {
            self.wet[0].delay = 1;
            for n in 0..2 {
                self.filters[n].table = SHORT_FILTERS[n];
                self.dry_filters[n].table = SHORT_FILTERS[n];
            }
            self.echo = Echo::new(echo_base(true) + 6);
            self.next_state = state::LOAD_FILTERS_2;
        } else {
            self.dry[0].delay = 46;
            self.dry[1].delay = 48;
            self.filters[0].table = FILTERS + FILTER_TAPS as u16;
            self.filters[1].table = FILTERS + 2 * FILTER_TAPS as u16;
            self.echo = Echo::new(echo_base(false) + 6);
            self.next_state = state::LOAD_FILTERS_1;
        }
        self.delays_changed = 1;
        self.ready = false;
        self.count = 1;
    }

    fn play(&mut self) {
        let second = self.state == state::PLAY_2;
        self.ready = true;
        let length = (self.echo.end.wrapping_sub(echo_base(second)) as i16)
            .clamp(0, ECHO_LINE as i16) as usize;

        let mut to_echo = 0i32;
        for (voice, output) in self.voices.iter_mut().zip(&mut self.output) {
            *output = voice.run(&self.samples, &mut to_echo);
        }
        // one ADPCM voice a sample, a nibble each
        let turn = self.count as usize % ADPCM_VOICES;
        let last = &mut self.output[VOICES + turn];
        *last = self.adpcm[turn].run(&self.rom, &self.samples, *last, self.count >= 3);

        let echo = i32::from(self.echo.run(to_echo, length)) << 14;
        for side in 0..2 {
            // the echo goes to the dry mix on the left and to the wet one on the right
            let (mut dry, mut wet) = if side == 0 { (echo, 0) } else { (0, echo) };
            for (&level, &pan) in self.output.iter().zip(&self.pan) {
                let at = pan.wrapping_add(side as u16 * PAN_RIGHT);
                let part = |at: u16| i32::from(level) * i32::from(rom_word(&self.rom, at));
                dry = dry.wrapping_sub(part(at));
                wet = wet.wrapping_sub(part(at.wrapping_add(PAN_WET)));
            }
            let limit = |sum: i32| ((sum.clamp(-0x1FFF_FFFF, 0x1FFF_FFFF) << 2) >> 16) as i16;
            let wet = self.filters[side].run(limit(wet));
            let dry = if second {
                self.dry_filters[side].run(limit(dry))
            } else {
                i32::from(limit(dry)) << 16
            };
            let sum = self.wet[side]
                .run(wet)
                .wrapping_add(self.dry[side].run(dry));
            self.out[side] = (sum.wrapping_add(0x2000) >> 14).clamp(-0x7FFF, 0x7FFF) as i16;
            if self.delays_changed != 0 {
                self.wet[side].set_length();
                self.dry[side].set_length();
            }
        }
        self.delays_changed = 0;

        // another state is entered only every sixth sample
        self.count += 1;
        if self.count == 6 {
            self.count = 0;
            self.state = self.next_state;
        }
    }
}

/// Where the echo's line starts in the chip's RAM, for the end address that sets its length.
fn echo_base(second: bool) -> u16 {
    if second { 0x53C } else { 0x554 }
}

fn sample_byte(samples: &[u8], bank: u16, address: u16) -> i8 {
    let at = usize::from(bank & 0x7FFF) << 16 | usize::from(address);
    samples.get(at).copied().unwrap_or(0) as i8
}

impl Voice {
    fn run(&mut self, samples: &[u8], to_echo: &mut i32) -> i16 {
        // a silent voice still moves on, but needs no sample
        let output = if self.volume == 0 {
            0
        } else {
            let sample = i32::from(sample_byte(samples, self.bank, self.address as u16)) << 8;
            ((i32::from(self.volume) * sample) >> 14) as i16
        };
        *to_echo = to_echo.wrapping_add((i32::from(output) * i32::from(self.echo)) << 2);

        // 12 bits of fraction
        let mut place =
            (i32::from(self.address) << 12 | i32::from(self.phase >> 4)) + i32::from(self.rate);
        if place >> 12 >= i32::from(self.end) {
            place -= i32::from(self.loop_length) << 12;
        }
        let place = place.clamp(-0x800_0000, 0x7FF_FFFF);
        self.address = (place >> 12) as i16;
        self.phase = (place << 4) as u16;
        output
    }
}

impl Adpcm {
    fn run(&mut self, rom: &[u16], samples: &[u8], last: i16, second_nibble: bool) -> i16 {
        let mut last = i32::from(last);
        let nibble = if second_nibble {
            let byte = sample_byte(samples, self.bank, self.address);
            self.address = self.address.wrapping_add(1);
            byte << 4 >> 4
        } else {
            if self.address == self.end {
                self.playing_volume = 0;
            }
            if self.play != 0 {
                self.play = 0;
                last = 0;
                self.step = 10;
                self.playing_volume = self.volume;
                self.address = self.start;
            }
            sample_byte(samples, self.bank, self.address) >> 4
        };
        let step = i32::from(self.step);
        let size = ((1 + (i32::from(nibble) << 1).abs()) * step) >> 1;
        let level = last + if nibble <= 0 { -size } else { size };
        let level = level.clamp(-0x8000, 0x7FFF);
        let factor = rom_word(rom, ADPCM_STEPS.wrapping_add_signed(i16::from(nibble)));
        self.step = ((i32::from(factor as u16) * step) >> 6) as i16;
        self.step = self.step.clamp(1, 2000);
        ((level * i32::from(self.playing_volume)) >> 16) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_register_reads_back_what_was_written() {
        let mut chip = QSound::new(&vec![0; ROM_BYTES], Arc::new(vec![0; 2])).unwrap();
        let used = |r: usize| (r < 0x80 && r & 7 != 7) || (0x80..0x94).contains(&r) || r >= 0xBA;
        for r in 0..=0xE7 {
            chip.write(0, r as u8);
            chip.write(1, !(r as u8));
            chip.write(2, r as u8);
        }
        for (r, value) in chip.registers().into_iter().enumerate() {
            let written = u16::from_be_bytes([r as u8, !(r as u8)]);
            assert_eq!(value, if used(r) { written } else { 0 }, "{r:02X}");
        }
    }

    /// A ROM whose wet mix is silent and whose dry mix passes a voice through on the left only.
    fn rom() -> Vec<u8> {
        let mut words = vec![0u16; 0x1000];
        words[usize::from(PAN_CENTRE)] = -0x4000i16 as u16;
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn set(chip: &mut QSound, register: u8, value: u16) {
        chip.write(0, (value >> 8) as u8);
        chip.write(1, value as u8);
        chip.write(2, register);
    }

    fn playing() -> QSound {
        let samples = (0..0x2_0000u32).map(|i| if i < 0x1_0000 { 0 } else { (i % 64) as u8 });
        let mut chip = QSound::new(&rom(), Arc::new(samples.collect())).unwrap();
        // three samples of clearing, one of loading filters, one that plays
        let ready = (0..5).map(|_| {
            chip.sample();
            chip.status()
        });
        assert_eq!(ready.collect::<Vec<_>>(), [0, 0, 0, 0, 0x80]);
        chip
    }

    #[test]
    fn a_voice_plays_its_bytes_and_loops() {
        let mut chip = playing();
        set(&mut chip, 0x00, 0x8001); // voice 0's register 0 is voice 1's bank
        set(&mut chip, 0x09, 16);
        set(&mut chip, 0x0A, 0x1000);
        set(&mut chip, 0x0C, 4);
        set(&mut chip, 0x0D, 20);
        set(&mut chip, 0x0E, 0x4000);
        assert_eq!(chip.status(), 0);
        let heard: Vec<[i16; 2]> = (0..70).map(|_| chip.sample()).collect();
        assert_eq!(chip.status(), 0x80);
        // the dry mix is delayed by 46 samples; the delay's volume is a hair under 1
        assert!(heard[..46].iter().all(|s| *s == [0, 0]));
        let bytes: Vec<i16> = heard[46..54].iter().map(|s| (s[0] + 128) >> 8).collect();
        assert_eq!(bytes, [16, 17, 18, 19, 16, 17, 18, 19]);
        assert!(heard.iter().all(|s| s[1] == 0));
        assert!(chip.valid());
    }

    #[test]
    fn the_filter_is_the_sum_of_taps_times_what_it_heard() {
        let rom: Vec<u16> = (0..0x1000)
            .map(|n: u16| n.wrapping_mul(40503) >> 3)
            .collect();
        let mut filter = Filter {
            table: 0x20,
            ..Default::default()
        };
        filter.load(&rom, 45);
        let inputs: Vec<i16> = (0..200i32)
            .map(|n| (n * 7919 % 4001 - 2000) as i16)
            .collect();
        for n in 0..inputs.len() {
            let expected = (0..45).fold(0i32, |sum, tap| {
                let heard = (n + tap).checked_sub(44).map_or(0, |at| inputs[at]);
                sum.wrapping_sub(
                    (i32::from(rom_word(&rom, 0x20 + tap as u16)) * i32::from(heard)) << 2,
                )
            });
            assert_eq!(filter.run(inputs[n]), expected, "input {n}");
        }
    }

    #[test]
    fn a_chip_with_a_short_rom_is_refused() {
        assert!(QSound::new(&[0; 100], Arc::new(Vec::new())).is_err());
    }
}
