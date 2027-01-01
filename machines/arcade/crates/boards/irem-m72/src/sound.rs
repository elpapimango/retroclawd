//! The sound side: a Z80, a YM2151 and an 8-bit converter for samples, which the Z80 or an 8751 feeds (facts I30-I49).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ym2151::Ym2151;

use crate::MAIN_HZ;
use crate::config::{Family, Samples};
use crate::mcu::Mcu;

/// The clock of the Z80 and the YM2151.
pub const Z80_HZ: u64 = 3_579_545;
/// Output samples a second.
pub const RATE: u32 = 48_000;
/// The most samples kept when nothing drains them: a second.
const MAX_SAMPLES: usize = RATE as usize;
/// The level of each of the two sources in the mix.
const GAIN: f32 = 0.33;
/// The converter's middle, which is silence.
const SILENCE: u8 = 0x80;

/// A Z80 clock, in the unit time is owed in: a V30 clock is `Z80_HZ` of it.
const Z80_CLOCK: i64 = MAIN_HZ as i64;
/// Samples are played at the V30's clock divided by 1024.
const SAMPLE_PERIOD: i64 = 1024 * Z80_HZ as i64;
/// The Z80 clocks that pass at a time while it is held in reset.
const RESET_STEP: u32 = 16;

/// A byte on its way from one processor to another, and whether it has been taken.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Latch {
    pub(crate) value: u8,
    pub(crate) pending: bool,
}

impl Latch {
    pub(crate) fn set(&mut self, value: u8) {
        *self = Latch {
            value,
            pending: true,
        };
    }
}

/// How the board's sound side is made. A state goes back only into its own game, so it is not part of one.
#[derive(Clone)]
pub(crate) struct Wiring {
    samples: Samples,
    /// The Z80's ROM; empty on the M72, where all its memory is RAM.
    rom: Arc<Vec<u8>>,
    pcm: Arc<Vec<u8>>,
    /// Where the samples of a simulated 8751 start.
    starts: Arc<Vec<u32>>,
}

impl Default for Wiring {
    fn default() -> Self {
        Wiring {
            samples: Samples::None,
            rom: Arc::default(),
            pcm: Arc::default(),
            starts: Arc::default(),
        }
    }
}

/// Everything but the Z80 itself.
#[derive(Clone, Serialize, Deserialize)]
struct Hardware {
    #[serde(skip)]
    wiring: Wiring,
    /// The Z80's RAM: all of its memory, or the last 4 KB of it.
    ram: Vec<u8>,
    ym: Ym2151,
    /// The command from the V30.
    command: Latch,
    /// The number of a sample, from the V30 to the Z80, which it interrupts.
    sample_command: Latch,
    /// The number of a sample, for the 8751.
    mcu_command: Option<u8>,
    sample_at: u32,
    converter: u8,
    /// The sum of the YM2151's two outputs, as last made.
    ym_level: i32,
    /// How much of the output sample being made has passed, in Z80 clocks times `RATE`, and the mix summed over it.
    out_phase: u64,
    mixed: f32,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    /// The clock of the V30 at the start of the instruction that runs.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    log_at: u64,
    #[serde(skip)]
    samples: Vec<f32>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Sound {
    pub cpu: z80::Cpu,
    /// The V30 holds the Z80 in reset.
    reset: bool,
    hardware: Hardware,
    mcu: Option<Mcu>,
    /// How far the Z80 and the 8751 are behind the V30; not above 0 when they have just been brought up.
    owed: i64,
    mcu_owed: i64,
    /// The time to the next sample clock.
    sample_in: i64,
    /// The clock of the V30 that a run ends at.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) log_until: u64,
}

impl Sound {
    pub(crate) fn new(
        family: Family,
        samples: Samples,
        rom: Arc<Vec<u8>>,
        pcm: Arc<Vec<u8>>,
        mcu_rom: Option<Arc<Vec<u8>>>,
    ) -> Self {
        let starts = match samples {
            Samples::Simulated { .. } => sample_starts(&pcm),
            _ => Vec::new(),
        };
        let m72 = family == Family::M72;
        Sound {
            cpu: z80::Cpu::new(),
            reset: m72,
            hardware: Hardware {
                ram: vec![0; if m72 { 0x1_0000 } else { 0x1000 }],
                ym: Ym2151::new(),
                command: Latch::default(),
                sample_command: Latch::default(),
                mcu_command: None,
                sample_at: 0,
                converter: SILENCE,
                ym_level: 0,
                out_phase: 0,
                mixed: 0.0,
                #[cfg(feature = "debug")]
                write_log: Default::default(),
                #[cfg(feature = "debug")]
                log_at: 0,
                samples: Vec::new(),
                wiring: Wiring {
                    samples,
                    rom,
                    pcm: pcm.clone(),
                    starts: Arc::new(starts),
                },
            },
            mcu: mcu_rom.map(|rom| Mcu::new(rom, pcm)),
            owed: 0,
            mcu_owed: 0,
            sample_in: SAMPLE_PERIOD,
            #[cfg(feature = "debug")]
            log_until: 0,
        }
    }

    /// Takes the ROMs of the same board, after a state was loaded.
    pub(crate) fn attach(&mut self, other: &Sound) {
        self.hardware.wiring = other.hardware.wiring.clone();
        #[cfg(feature = "debug")]
        {
            self.hardware.write_log = other.hardware.write_log.clone();
        }
        if let (Some(mcu), Some(other)) = (&mut self.mcu, &other.mcu) {
            mcu.attach(other);
        }
    }

    /// Whether the values are ones the board `other` can hold.
    pub(crate) fn fits(&self, other: &Sound) -> bool {
        // no instruction of either processor takes a hundred clocks
        let settled = |owed: i64| (-100 * 12 * SAMPLE_PERIOD..=0).contains(&owed);
        self.hardware.ram.len() == other.hardware.ram.len()
            && self.hardware.ym.valid()
            && self.hardware.out_phase < Z80_HZ
            && self.hardware.mixed.is_finite()
            && settled(self.owed)
            && settled(self.mcu_owed)
            && (0..=SAMPLE_PERIOD).contains(&self.sample_in)
            && match (&self.mcu, &other.mcu) {
                (Some(mcu), Some(_)) => mcu.fits(),
                (None, None) => true,
                _ => false,
            }
    }

    pub(crate) fn drain(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.hardware.samples)
    }

    #[cfg(feature = "debug")]
    pub(crate) fn write_log_mut(&mut self) -> &mut write_log::ClockLog {
        &mut self.hardware.write_log
    }

    pub fn ym(&self) -> &Ym2151 {
        &self.hardware.ym
    }

    pub fn mcu(&self) -> Option<&Mcu> {
        self.mcu.as_ref()
    }

    pub(crate) fn mcu_mut(&mut self) -> Option<&mut Mcu> {
        self.mcu.as_mut()
    }

    pub(crate) fn in_reset(&self) -> bool {
        self.reset
    }

    /// Holds the Z80 in reset, or lets it start at 0.
    pub(crate) fn set_reset(&mut self, reset: bool) {
        self.reset = reset;
        if reset {
            self.cpu = z80::Cpu::new();
        }
    }

    pub(crate) fn command(&mut self, value: u8) {
        self.hardware.command.set(value);
    }

    /// The V30's port `$C0`: which sample to play, for whoever plays them.
    pub(crate) fn name_sample(&mut self, value: u8) {
        match self.hardware.wiring.samples {
            Samples::Mcu { direct: true } => {
                if let Some(mcu) = &mut self.mcu {
                    mcu.command(value);
                }
            }
            Samples::Mcu { direct: false } => {
                // the interrupt is the edge of the latch filling up
                if !self.hardware.sample_command.pending && !self.reset {
                    self.cpu.request_nmi();
                }
                self.hardware.sample_command.set(value);
            }
            Samples::Simulated { .. } => {
                if let Some(&start) = self.hardware.wiring.starts.get(usize::from(value)) {
                    self.hardware.sample_at = start;
                }
            }
            Samples::None | Samples::Addressed => {}
        }
    }

    /// The Z80's RAM as the V30 sees it on the M72.
    pub(crate) fn ram(&self, addr: u16) -> u8 {
        self.hardware.peek(addr)
    }

    pub(crate) fn set_ram(&mut self, addr: u16, value: u8) {
        machine::Bus::write(&mut self.hardware, addr, value);
    }

    /// Lets the sound side run for `clocks` of the V30's.
    pub(crate) fn run(&mut self, clocks: u64) {
        self.owed += (clocks * Z80_HZ) as i64;
        while self.owed > 0 {
            #[cfg(feature = "debug")]
            {
                let behind = self.owed as u64 / Z80_HZ;
                self.hardware.log_at = self.log_until.saturating_sub(behind);
            }
            let clocks = if self.reset {
                RESET_STEP
            } else {
                // the two interrupts are levels: asked for only while the Z80 takes them, so none stays behind
                if self.cpu.iff1 && (self.hardware.command.pending || self.hardware.ym.irq()) {
                    self.cpu.request_interrupt();
                }
                u32::from(self.cpu.step(&mut self.hardware)).max(1)
            };
            let time = i64::from(clocks) * Z80_CLOCK;
            self.owed -= time;
            self.sample_in -= time;
            if self.sample_in <= 0 {
                self.sample_in += SAMPLE_PERIOD;
                self.sample_clock();
            }
            if let Some(mcu) = &mut self.mcu {
                if let Some(value) = self.hardware.mcu_command.take() {
                    mcu.command(value);
                }
                self.mcu_owed += time;
                while self.mcu_owed > 0 {
                    // a machine cycle is 12 clocks of 8 MHz, the V30's rate
                    self.mcu_owed -= i64::from(mcu.step()) * 12 * Z80_HZ as i64;
                    if let Some(value) = mcu.take_sample() {
                        self.hardware.converter = value;
                    }
                }
            }
            self.hardware.advance(clocks);
        }
    }

    fn sample_clock(&mut self) {
        match self.hardware.wiring.samples {
            Samples::Addressed | Samples::Simulated { nmi: true, .. } => {
                if !self.reset {
                    self.cpu.request_nmi();
                }
            }
            Samples::Simulated { nmi: false, .. } => {
                let sample = self.hardware.sample();
                if sample != 0 {
                    self.hardware.play(sample);
                }
            }
            Samples::None | Samples::Mcu { .. } => {}
        }
    }
}

/// The starts of the samples in a ROM: each ends with a 0, and the next one begins in the 32 bytes where the zeros
/// after it stop (fact I45).
fn sample_starts(pcm: &[u8]) -> Vec<u32> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < pcm.len() {
        starts.push(at as u32 & !0x1F);
        at += pcm[at..].iter().take_while(|&&b| b != 0).count();
        at += pcm[at..].iter().take_while(|&&b| b == 0).count();
    }
    starts
}

impl Hardware {
    fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        if self.ram.len() > 0x1000 {
            self.ram[at]
        } else if addr >= 0xF000 {
            self.ram[at - 0xF000]
        } else {
            self.wiring.rom.get(at).copied().unwrap_or(0xFF)
        }
    }

    /// The sample at the address counter.
    fn sample(&self) -> u8 {
        let pcm = &self.wiring.pcm;
        match pcm.len() {
            0 => 0,
            len => pcm[self.sample_at as usize % len],
        }
    }

    fn play(&mut self, sample: u8) {
        self.converter = sample;
        self.sample_at = self.sample_at.wrapping_add(1);
    }

    /// Sets a byte of the address counter, which counts from a multiple of 32.
    fn set_sample_address(&mut self, high: bool, value: u8) {
        let mut bytes = ((self.sample_at >> 5) as u16).to_le_bytes();
        bytes[usize::from(high)] = value;
        self.sample_at = u32::from(u16::from_le_bytes(bytes)) << 5;
    }

    /// Lets the YM2151 run for `clocks` Z80 clocks, and mixes.
    fn advance(&mut self, clocks: u32) {
        let level = &mut self.ym_level;
        self.ym.tick(clocks, |l, r| *level = l + r);
        let ym = self.ym_level as f32 / 32768.0;
        let samples = (f32::from(self.converter) - f32::from(SILENCE)) / 128.0;
        let level = (ym + samples) * GAIN;
        // an output sample is the mix's average over its time
        let mut left = u64::from(clocks) * u64::from(RATE);
        while left > 0 {
            let part = left.min(Z80_HZ - self.out_phase);
            self.mixed += level * part as f32;
            self.out_phase += part;
            left -= part;
            if self.out_phase == Z80_HZ {
                if self.samples.len() < MAX_SAMPLES {
                    self.samples
                        .push((self.mixed / Z80_HZ as f32).clamp(-1.0, 1.0));
                }
                self.out_phase = 0;
                self.mixed = 0.0;
            }
        }
    }
}

impl machine::Bus for Hardware {
    fn read(&mut self, addr: u16) -> u8 {
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        let at = usize::from(addr);
        if self.ram.len() > 0x1000 {
            self.ram[at] = value;
        } else if addr >= 0xF000 {
            self.ram[at - 0xF000] = value;
        }
    }

    fn read_io(&mut self, port: u16) -> u8 {
        let addressed = self.wiring.samples == Samples::Addressed;
        match port & 0xFF {
            0x00 | 0x01 => self.ym.status(),
            0x02 if !addressed => self.command.value,
            0x80 if addressed => self.command.value,
            0x84 => match self.wiring.samples {
                Samples::Addressed | Samples::Simulated { .. } => self.sample(),
                Samples::Mcu { direct: false } => {
                    self.sample_command.pending = false;
                    self.sample_command.value
                }
                _ => 0,
            },
            _ => 0,
        }
    }

    fn write_io(&mut self, port: u16, value: u8) {
        let addressed = self.wiring.samples == Samples::Addressed;
        #[cfg(feature = "debug")]
        {
            let chip = match port & 0xFF {
                0x00 | 0x01 => crate::LOG_YM2151,
                _ => crate::LOG_SOUND_IO,
            };
            let port = u32::from(port & 0xFF);
            self.write_log.push(chip, self.log_at, port, value.into());
        }
        match port & 0xFF {
            0x00 => self.ym.write_address(value),
            0x01 => self.ym.write_data(value),
            0x06 if !addressed => self.command.pending = false,
            0x83 if addressed => self.command.pending = false,
            port @ (0x80 | 0x81) if addressed => self.set_sample_address(port == 0x81, value),
            0x82 => match self.wiring.samples {
                Samples::Addressed | Samples::Simulated { .. } => self.play(value),
                Samples::Mcu { direct: false } => self.mcu_command = Some(value),
                _ => {}
            },
            _ => {}
        }
    }

    /// The board makes the instruction of each interrupt by pulling bits of the bus low: `RST $18` for a command,
    /// `RST $28` for the YM2151, and both together `RST $08`.
    fn interrupt_vector_byte(&mut self) -> u8 {
        let mut byte = 0xFF;
        if self.command.pending {
            byte &= 0xDF;
        }
        if self.ym.irq() {
            byte &= 0xEF;
        }
        byte
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(program: &[u8]) -> Sound {
        let mut rom = vec![0; 0x1_0000];
        rom[..program.len()].copy_from_slice(program);
        let pcm = vec![0x90; 0x2_0000];
        Sound::new(
            Family::M81,
            Samples::Addressed,
            Arc::new(rom),
            Arc::new(pcm),
            None,
        )
    }

    #[test]
    fn samples_start_after_the_zeros_that_end_the_last_one() {
        let mut pcm = vec![0; 0x100];
        pcm[0..5].fill(1);
        pcm[0x20..0x45].fill(2);
        pcm[0x61..0x100].fill(3);
        assert_eq!(sample_starts(&pcm), [0, 0x20, 0x60]);
    }

    #[test]
    fn a_command_interrupts_the_z80_at_18_until_it_is_acknowledged() {
        // LD SP,$FF00; EI; JR $; at $18: IN A,($80); LD ($F000),A; OUT ($83),A; EI; RET;
        // at $66, for the sample clock: RETN
        let mut program = vec![0; 0x100];
        program[..6].copy_from_slice(&[0x31, 0x00, 0xFF, 0xFB, 0x18, 0xFE]);
        program[0x66..0x68].copy_from_slice(&[0xED, 0x45]);
        program[0x18..0x21]
            .copy_from_slice(&[0xDB, 0x80, 0x32, 0x00, 0xF0, 0xD3, 0x83, 0xFB, 0xC9]);
        let mut sound = side(&program);
        sound.run(1000);
        sound.command(0x42);
        sound.run(1000);
        assert_eq!(sound.ram(0xF000), 0x42);
        assert!(!sound.hardware.command.pending);
        assert_eq!(sound.cpu.pc, 4);
    }

    #[test]
    fn the_sample_clock_interrupts_7812_times_a_second() {
        // LD SP,$FF00; LD HL,0; JR $; at $66: INC HL; RETN
        let mut program = vec![0; 0x100];
        program[..8].copy_from_slice(&[0x31, 0x00, 0xFF, 0x21, 0, 0, 0x18, 0xFE]);
        program[0x66..0x69].copy_from_slice(&[0x23, 0xED, 0x45]);
        let mut sound = side(&program);
        for _ in 0..1000 {
            sound.run(8000);
        }
        assert!((7811..=7813).contains(&sound.cpu.hl), "{}", sound.cpu.hl);
        assert!(sound.drain().len().abs_diff(48_000) < 2);
    }
}
