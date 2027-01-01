//! The two sound sides: a YMZ280B that the 68000 runs itself, or a Z80 with a Yamaha music chip and one or two M6295
//! (facts V40-V58). Time is counted in clocks of the 68000.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use okim6295::Okim6295;
use serde::{Deserialize, Serialize};
use ym2151::Ym2151;
use ym2203::Ym2203;
use ymz280b::Ymz280b;

use crate::CPU_HZ;
use crate::config::{MusicChip, Oki, SoundSide, Z80Side};

/// Output samples a second of the boards with a Z80.
const RATE: u32 = 48_000;
/// The most samples kept when nothing drains them: a second.
const MAX_SAMPLES: usize = RATE as usize;
/// Clocks in a clock of the music chips, which run at 4 MHz.
const MUSIC_CLOCK: u32 = 4;
const SAMPLE_BANK: usize = 0x2_0000;
pub(crate) const Z80_RAM: usize = 0x2000;
const Z80_BANK: usize = 0x4000;
/// The longest the chips stay behind the Z80, in clocks.
const LONGEST_WAIT: u32 = 100_000;
/// The answers that wait for the 68000.
const ANSWERS: usize = 32;

/// The levels of the sources in the mix (V58).
const OPN_FM: f32 = 0.80 / 4.0;
/// An SSG channel at its loudest is half of full scale before it.
const OPN_SSG: f32 = 0.20 / 2.0;
const OPM: f32 = 0.30;
/// An M6295 level line is drawn in this many steps, as its steps would hiss.
const OKI_STEPS: u32 = 4;

/// The chips of each side whose writes are logged, after the ones of the 68000's side.
#[cfg(feature = "debug")]
pub(crate) mod log {
    pub const YMZ: u8 = 5;
    pub const SOUND_IO: u8 = 5;
    pub const MUSIC: u8 = 6;
    pub const OKI: u8 = 7;
}

fn rom(regions: &BTreeMap<String, Vec<u8>>, name: &str) -> Result<Arc<Vec<u8>>, String> {
    match regions.get(name) {
        Some(r) if !r.is_empty() => Ok(Arc::new(r.clone())),
        _ => Err(format!("the game has no region \"{name}\"")),
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Sound {
    Ymz(Box<YmzSound>),
    Z80(Box<Z80Sound>),
}

impl Sound {
    pub(crate) fn new(
        side: &'static SoundSide,
        regions: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Sound, String> {
        Ok(match side {
            SoundSide::Ymz(hz) => Sound::Ymz(Box::new(YmzSound {
                chip: Ymz280b::new(rom(regions, "ymz")?),
                hz: *hz,
                clock: 0,
                phase: 0,
                interrupt: None,
                quiet_until: u64::MAX,
                half: None,
                out: Vec::new(),
            })),
            SoundSide::Z80(side) => Sound::Z80(Box::new(Z80Sound::new(side, regions)?)),
        })
    }

    /// Takes what a state does not hold from the running board; `false` when the state is not one of such a board.
    pub(crate) fn attach(&mut self, other: &Sound, now: u64) -> bool {
        match (self, other) {
            (Sound::Ymz(new), Sound::Ymz(old)) => {
                new.chip.attach(&old.chip);
                new.hz == old.hz
                    && new.chip.valid()
                    && new.clock <= now
                    && now - new.clock <= crate::FRAME
                    && new.phase < YmzSound::STEP
                    && new.half.is_none_or(f32::is_finite)
                    && fits(&new.out)
            }
            (Sound::Z80(new), Sound::Z80(old)) => new.attach(old, now),
            _ => false,
        }
    }

    pub(crate) fn run(&mut self, until: u64) {
        match self {
            Sound::Ymz(side) => side.run(until),
            Sound::Z80(side) => side.run(until),
        }
    }

    /// When the side asked the 68000 for the interrupt that stands.
    pub(crate) fn interrupt(&self) -> Option<u64> {
        match self {
            Sound::Ymz(side) => side.interrupt,
            Sound::Z80(_) => None,
        }
    }

    /// Up to when this side cannot interrupt the 68000 by itself. From then on it has to keep up with it.
    pub(crate) fn quiet_until(&self) -> u64 {
        match self {
            Sound::Ymz(side) => side.quiet_until,
            Sound::Z80(_) => u64::MAX,
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        match self {
            Sound::Ymz(side) => {
                (side.hz as f64 / ymz280b::CLOCKS_PER_STEP as f64 / 2.0).round() as u32
            }
            Sound::Z80(_) => RATE,
        }
    }

    pub(crate) fn drain(&mut self) -> Vec<f32> {
        match self {
            Sound::Ymz(side) => std::mem::take(&mut side.out),
            Sound::Z80(side) => side.drain(),
        }
    }
}

fn fits(samples: &[f32]) -> bool {
    samples.len() <= MAX_SAMPLES && samples.iter().all(|s| s.is_finite())
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct YmzSound {
    pub(crate) chip: Ymz280b,
    hz: u64,
    /// Up to where the chip ran, and how much of a step has passed since its last one, in 68000 clocks times `hz`.
    clock: u64,
    phase: u64,
    interrupt: Option<u64>,
    quiet_until: u64,
    /// The first of the two steps that make an output sample.
    half: Option<f32>,
    out: Vec<f32>,
}

impl YmzSound {
    const STEP: u64 = ymz280b::CLOCKS_PER_STEP * CPU_HZ;

    fn run(&mut self, until: u64) {
        if until <= self.clock {
            return;
        }
        let from = self.clock;
        let before = self.phase;
        self.phase += (until - from) * self.hz;
        self.clock = until;
        let mut steps = 0;
        while self.phase >= Self::STEP {
            self.phase -= Self::STEP;
            steps += 1;
            self.step();
            if self.interrupt.is_none() && self.chip.interrupt() {
                let at = from + (steps * Self::STEP - before).div_ceil(self.hz);
                self.interrupt = Some(at);
            }
        }
        self.look_ahead();
    }

    /// Works out the earliest time of the next interrupt.
    fn look_ahead(&mut self) {
        self.quiet_until = match self.chip.quiet_steps() {
            Some(steps) if self.interrupt.is_none() => {
                self.clock + ((u64::from(steps) + 1) * Self::STEP - self.phase).div_ceil(self.hz)
            }
            _ => u64::MAX,
        };
    }

    fn step(&mut self) {
        let [left, right] = self.chip.step();
        // one voice at its loudest is half of full scale on each side
        let level = (left + right) as f32 / (2 * ymz280b::FULL_SCALE) as f32;
        match self.half.take() {
            None => self.half = Some(level),
            Some(first) if self.out.len() < MAX_SAMPLES => {
                self.out.push(((first + level) / 2.0).clamp(-1.0, 1.0));
            }
            Some(_) => {}
        }
    }

    /// A port of the chip, as the 68000 sees it; the interrupt follows.
    pub(crate) fn read(&mut self, status: bool, now: u64) -> u8 {
        self.run(now);
        let value = if status {
            self.chip.read_status()
        } else {
            self.chip.read_data()
        };
        self.update(now);
        value
    }

    pub(crate) fn peek(&self, status: bool) -> u8 {
        if status {
            self.chip.peek_status()
        } else {
            self.chip.peek_data()
        }
    }

    pub(crate) fn write(&mut self, data: bool, value: u8, now: u64) {
        if data {
            self.run(now);
            self.chip.write(value);
            self.update(now);
        } else {
            self.chip.select(value);
        }
    }

    fn update(&mut self, now: u64) {
        self.interrupt = self.chip.interrupt().then(|| self.interrupt.unwrap_or(now));
        self.look_ahead();
    }
}

/// Averages a source's levels over the time of each output sample: the chips run faster than the output, and taking
/// one point of them would add noise across the whole spectrum.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Track {
    /// How much of the output sample being made has passed, in clocks times `RATE`, and the levels summed over it.
    phase: u32,
    sum: f32,
    out: Vec<f32>,
}

impl Track {
    const SAMPLE: u32 = CPU_HZ as u32;

    /// The source has this level for the next `clocks`, at most a few thousand.
    fn push(&mut self, level: f32, clocks: u32) {
        let mut left = clocks * RATE;
        while left > 0 {
            let part = left.min(Self::SAMPLE - self.phase);
            self.sum += level * part as f32;
            self.phase += part;
            left -= part;
            if self.phase == Self::SAMPLE {
                if self.out.len() < MAX_SAMPLES {
                    self.out.push(self.sum / Self::SAMPLE as f32);
                }
                self.phase = 0;
                self.sum = 0.0;
            }
        }
    }

    fn fits(&self) -> bool {
        self.phase < Self::SAMPLE && self.sum.is_finite() && fits(&self.out)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Music {
    Opn(Box<Ym2203>),
    Opm(Box<Ym2151>),
}

impl Music {
    pub(crate) fn status(&self) -> u8 {
        match self {
            Music::Opn(chip) => chip.status(),
            Music::Opm(chip) => chip.status(),
        }
    }

    pub(crate) fn registers(&self) -> &[u8] {
        match self {
            Music::Opn(chip) => chip.registers(),
            Music::Opm(chip) => chip.registers(),
        }
    }

    fn irq(&self) -> bool {
        match self {
            Music::Opn(chip) => chip.irq(),
            Music::Opm(chip) => chip.irq(),
        }
    }

    fn next_timeout(&self) -> Option<u32> {
        match self {
            Music::Opn(chip) => chip.next_timeout(),
            Music::Opm(chip) => chip.next_timeout(),
        }
    }

    fn write(&mut self, data: bool, value: u8) {
        match (self, data) {
            (Music::Opn(chip), false) => chip.write_address(value),
            (Music::Opn(chip), true) => chip.write_data(value),
            (Music::Opm(chip), false) => chip.write_address(value),
            (Music::Opm(chip), true) => chip.write_data(value),
        }
    }

    fn tick(&mut self, clocks: u32, track: &mut Track) {
        match self {
            Music::Opn(chip) => chip.tick(clocks, |s| {
                let level = s.fm * OPN_FM + s.ssg.iter().sum::<f32>() * OPN_SSG;
                track.push(level, ym2203::CLOCKS_PER_SAMPLE * MUSIC_CLOCK);
            }),
            Music::Opm(chip) => chip.tick(clocks, |l, r| {
                let level = (l + r) as f32 / 32768.0 * OPM;
                track.push(level, ym2151::CLOCKS_PER_SAMPLE * MUSIC_CLOCK);
            }),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Music::Opn(chip) => chip.valid(),
            Music::Opm(chip) => chip.valid(),
        }
    }
}

/// An M6295 with its two sample banks.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SampleChip {
    pub(crate) chip: Okim6295,
    pub(crate) banks: [u8; 2],
    /// Clocks since its last sample, and that sample.
    phase: u32,
    last: i32,
    track: Track,
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    /// The two banks as the chip sees them.
    #[serde(skip)]
    window: Vec<u8>,
}

impl SampleChip {
    fn new(rom: Arc<Vec<u8>>) -> Self {
        let mut new = SampleChip {
            chip: Okim6295::new(),
            banks: [0; 2],
            phase: 0,
            last: 0,
            track: Track::default(),
            rom,
            window: Vec::new(),
        };
        new.map(None);
        new
    }

    /// Puts the banks into the window, where they differ from the `old` ones.
    fn map(&mut self, old: Option<[u8; 2]>) {
        self.window.resize(2 * SAMPLE_BANK, 0);
        for (half, window) in self
            .window
            .as_chunks_mut::<SAMPLE_BANK>()
            .0
            .iter_mut()
            .enumerate()
        {
            let bank = self.banks[half];
            if old.is_none_or(|old| old[half] != bank) {
                let at = usize::from(bank) * SAMPLE_BANK % self.rom.len().max(1);
                let bytes = self.rom.get(at..).unwrap_or_default();
                let len = bytes.len().min(SAMPLE_BANK);
                window[..len].copy_from_slice(&bytes[..len]);
                window[len..].fill(0);
            }
        }
    }

    fn select(&mut self, value: u8, mask: u8) {
        let old = self.banks;
        self.banks = [value & mask, value >> 4 & mask];
        self.map(Some(old));
    }

    fn advance(&mut self, clocks: u32, period: u32) {
        self.phase += clocks;
        while self.phase >= period {
            self.phase -= period;
            let from = self.last as f32 / 2048.0;
            self.last = self.chip.sample(&self.window);
            let step = (self.last as f32 / 2048.0 - from) / OKI_STEPS as f32;
            for n in 0..OKI_STEPS {
                self.track.push(from + step * n as f32, period / OKI_STEPS);
            }
        }
    }
}

/// What the Z80 sees.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Hardware {
    #[serde(skip)]
    side: Option<&'static Z80Side>,
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    ram: Vec<u8>,
    pub(crate) bank: u8,
    /// The 68000's last command, and whether the Z80 has yet to read it.
    pub(crate) command: u16,
    pending: bool,
    pub(crate) answers: VecDeque<u8>,
    pub(crate) music: Music,
    track: Track,
    pub(crate) okis: Vec<SampleChip>,
    /// Up to where the Z80 and the chips ran.
    clock: u64,
    chips_at: u64,
    /// The music chip's interrupt line, and when the chips have to run again: it can change there.
    irq: bool,
    run_chips_at: u64,
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Z80Sound {
    pub(crate) cpu: z80::Cpu,
    pub(crate) hardware: Hardware,
}

impl Z80Sound {
    fn new(side: &'static Z80Side, regions: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let okis = side
            .okis
            .iter()
            .map(|oki| Ok(SampleChip::new(rom(regions, oki.region)?)))
            .collect::<Result<_, String>>()?;
        Ok(Z80Sound {
            cpu: z80::Cpu::new(),
            hardware: Hardware {
                side: Some(side),
                rom: rom(regions, "audiocpu")?,
                ram: vec![0; Z80_RAM],
                bank: 0,
                command: 0,
                pending: false,
                answers: VecDeque::new(),
                music: match side.music {
                    MusicChip::Ym2203 => Music::Opn(Box::new(Ym2203::new())),
                    MusicChip::Ym2151 => Music::Opm(Box::new(Ym2151::new())),
                },
                track: Track::default(),
                okis,
                clock: 0,
                chips_at: 0,
                irq: false,
                run_chips_at: 0,
                #[cfg(feature = "debug")]
                write_log: Default::default(),
            },
        })
    }

    fn attach(&mut self, other: &Self, now: u64) -> bool {
        let (new, old) = (&mut self.hardware, &other.hardware);
        new.side = old.side;
        new.rom = old.rom.clone();
        #[cfg(feature = "debug")]
        {
            new.write_log = old.write_log.clone();
        }
        let near = |at: u64| at <= now + 100 && now <= at + crate::FRAME;
        let fits = new.ram.len() == Z80_RAM
            && new.answers.len() <= ANSWERS
            && std::mem::discriminant(&new.music) == std::mem::discriminant(&old.music)
            && new.music.valid()
            && new.track.fits()
            && new.okis.len() == old.okis.len()
            && near(new.clock)
            && near(new.chips_at)
            && new.chips_at <= new.clock
            && new.okis.iter().zip(new.specs()).all(|(oki, spec)| {
                oki.chip.valid()
                    && oki.banks.iter().all(|&b| b <= spec.bank_mask)
                    && oki.phase < spec.period
                    && (-8192..8192).contains(&oki.last)
                    && oki.track.fits()
            });
        if fits {
            for (new, old) in new.okis.iter_mut().zip(&old.okis) {
                new.rom = old.rom.clone();
                new.map(None);
            }
        }
        fits
    }

    fn run(&mut self, until: u64) {
        let hardware = &mut self.hardware;
        let cost = u64::from(hardware.side().clock);
        while hardware.clock < until {
            if hardware.clock >= hardware.run_chips_at {
                hardware.run_chips();
            }
            // a level: asked for only while the Z80 takes it, so none stays behind
            if hardware.irq && self.cpu.iff1 {
                self.cpu.request_interrupt();
            }
            hardware.clock += u64::from(self.cpu.step(hardware)) * cost;
        }
    }

    /// The 68000 sends a command, which interrupts the Z80 unless an earlier one still waits.
    pub(crate) fn send(&mut self, command: u16, now: u64) {
        self.run(now);
        self.hardware.command = command;
        if !std::mem::replace(&mut self.hardware.pending, true) {
            self.cpu.request_nmi();
        }
    }

    /// The oldest answer.
    pub(crate) fn take_answer(&mut self, now: u64) -> u8 {
        self.run(now);
        self.hardware.answers.pop_front().unwrap_or(0xFF)
    }

    fn drain(&mut self) -> Vec<f32> {
        let hardware = &mut self.hardware;
        hardware.run_chips();
        let mut tracks: Vec<&mut Vec<f32>> = std::iter::once(&mut hardware.track)
            .chain(hardware.okis.iter_mut().map(|oki| &mut oki.track))
            .map(|track| &mut track.out)
            .collect();
        // a source may be a sample ahead of the others
        let ready = tracks.iter().map(|t| t.len()).min().unwrap_or(0);
        let mut mix = vec![0.0; ready];
        for track in &mut tracks {
            for (sum, level) in mix.iter_mut().zip(track.drain(..ready)) {
                *sum += level;
            }
        }
        mix.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        mix
    }
}

impl Hardware {
    fn side(&self) -> &'static Z80Side {
        self.side.expect("only a state being read has none")
    }

    fn specs(&self) -> &'static [Oki] {
        self.side().okis
    }

    /// Lets the chips catch up with the Z80.
    fn run_chips(&mut self) {
        let specs = self.specs();
        let clocks = (self.clock - self.chips_at) as u32 / MUSIC_CLOCK;
        let passed = clocks * MUSIC_CLOCK;
        self.chips_at += u64::from(passed);
        self.music.tick(clocks, &mut self.track);
        for (oki, spec) in self.okis.iter_mut().zip(specs) {
            oki.advance(passed, spec.period);
        }
        self.update();
    }

    /// Reads the music chip's interrupt line again.
    fn update(&mut self) {
        self.irq = self.music.irq();
        let left = self.music.next_timeout().map(|clocks| clocks * MUSIC_CLOCK);
        self.run_chips_at =
            self.chips_at + u64::from(left.map_or(LONGEST_WAIT, |n| n.min(LONGEST_WAIT)));
    }

    pub(crate) fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        if at < Z80_BANK {
            self.rom.get(at).copied().unwrap_or(0xFF)
        } else if at < 2 * Z80_BANK {
            let at = usize::from(self.bank) * Z80_BANK + at - Z80_BANK;
            self.rom.get(at).copied().unwrap_or(0xFF)
        } else if addr >= self.side().ram {
            self.ram[at % Z80_RAM]
        } else {
            0xFF
        }
    }
}

impl machine::Bus for Hardware {
    fn read(&mut self, addr: u16) -> u8 {
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        if addr >= self.side().ram {
            self.ram[usize::from(addr) % Z80_RAM] = value;
        }
    }

    fn read_io(&mut self, port: u16) -> u8 {
        let port = port as u8;
        match port {
            // both kinds of answer can always be given
            0x20 => 0,
            0x30 | 0x40 => {
                self.pending = false;
                self.command.to_be_bytes()[usize::from(port == 0x30)]
            }
            0x50 | 0x51 => {
                self.run_chips();
                match &self.music {
                    Music::Opn(chip) if port == 0x51 => chip.data(),
                    music => music.status(),
                }
            }
            _ => match self.specs().iter().position(|oki| oki.port == port) {
                Some(n) => {
                    self.run_chips();
                    self.okis[n].chip.status()
                }
                None => 0xFF,
            },
        }
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let port = port as u8;
        let specs = self.specs();
        let oki = specs.iter().position(|oki| oki.port == port);
        #[cfg(feature = "debug")]
        {
            let chip = match (port, oki) {
                (0x50 | 0x51, _) => log::MUSIC,
                (_, Some(n)) => log::OKI + n as u8,
                _ => log::SOUND_IO,
            };
            self.write_log
                .push(chip, self.clock, port.into(), value.into());
        }
        if let Some(n) = oki {
            self.run_chips();
            let SampleChip { chip, window, .. } = &mut self.okis[n];
            chip.write(value, window);
            return;
        }
        if let Some(n) = specs.iter().position(|oki| oki.bank_port == port) {
            self.run_chips();
            self.okis[n].select(value, specs[n].bank_mask);
            return;
        }
        match port {
            0x00 => self.bank = value & self.side().bank_mask,
            0x10 if self.answers.len() < ANSWERS => self.answers.push_back(value),
            0x50 | 0x51 => {
                self.run_chips();
                self.music.write(port == 0x51, value);
                self.update();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_averages_over_each_output_sample() {
        let mut track = Track::default();
        // 1000 clocks are three output samples
        track.push(0.5, 500);
        track.push(-0.5, 500);
        let [first, middle, last] = track.out[..] else {
            panic!("{} samples", track.out.len());
        };
        assert!((first - 0.5).abs() < 1e-5 && (last + 0.5).abs() < 1e-5);
        assert!(middle.abs() < 1e-5);
    }

    #[test]
    fn a_sample_bank_past_the_rom_repeats_it() {
        let rom: Vec<u8> = (0..2 * SAMPLE_BANK)
            .map(|n| (n / SAMPLE_BANK) as u8 + 1)
            .collect();
        let mut chip = SampleChip::new(Arc::new(rom));
        chip.select(0x31, 0x0F);
        assert_eq!((chip.window[0], chip.window[SAMPLE_BANK]), (2, 2));
        chip.select(0x10, 0x0F);
        assert_eq!((chip.window[0], chip.window[SAMPLE_BANK]), (1, 2));
    }
}
