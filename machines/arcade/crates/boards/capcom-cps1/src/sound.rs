//! The sound side: a Z80, a YM2151, an OKI M6295, 2 KB of RAM and a banked ROM (facts C40-C43).

use std::sync::Arc;

use okim6295::Okim6295;
use serde::{Deserialize, Serialize};
use ym2151::Ym2151;

/// The clock of the Z80 and the YM2151.
pub const Z80_HZ: u64 = 3_579_545;
/// Output samples a second.
pub const RATE: u32 = 48_000;
/// The OKI's clock.
const OKI_HZ: u64 = 1_000_000;
/// The most samples kept when nothing drains them: a second.
const MAX_SAMPLES: usize = RATE as usize;
/// The levels of the two chips in the mix (C43).
const YM_GAIN: f32 = 0.35;
const OKI_GAIN: f32 = 0.30;

#[derive(Clone, Serialize, Deserialize)]
pub struct Sound {
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    #[serde(skip)]
    samples_rom: Arc<Vec<u8>>,
    pub(crate) ram: Vec<u8>,
    pub ym: Ym2151,
    pub oki: Okim6295,
    pub(crate) latches: [u8; 2],
    bank: bool,
    pin7: bool,
    /// The sum of the YM2151's two outputs, as last made.
    ym_level: i32,
    /// The OKI's last two outputs.
    oki_levels: [i32; 2],
    oki_phase: u64,
    /// How much of the output sample being made has passed, in Z80 clocks times `RATE`.
    out_phase: u64,
    /// The mix summed over that time.
    mixed: f32,
    #[serde(skip)]
    pub(crate) samples: Vec<f32>,
}

impl Sound {
    pub(crate) fn new(rom: Arc<Vec<u8>>, samples_rom: Arc<Vec<u8>>) -> Sound {
        Sound {
            rom,
            samples_rom,
            ram: vec![0; 0x800],
            ym: Ym2151::new(),
            oki: Okim6295::new(),
            latches: [0; 2],
            bank: false,
            pin7: true,
            ym_level: 0,
            oki_levels: [0; 2],
            oki_phase: 0,
            out_phase: 0,
            mixed: 0.0,
            samples: Vec::new(),
        }
    }

    pub(crate) fn attach(&mut self, other: &Sound) {
        self.rom = other.rom.clone();
        self.samples_rom = other.samples_rom.clone();
    }

    pub(crate) fn fits(&self) -> bool {
        self.ram.len() == 0x800
            && self.ym.valid()
            && self.oki.valid()
            && self.oki_phase < Z80_HZ * 165
            && self.out_phase < Z80_HZ
            && self.mixed.is_finite()
    }

    pub(crate) fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        match addr {
            0x0000..=0x7FFF => self.rom[at],
            0x8000..=0xBFFF => self.rom[at + usize::from(self.bank) * 0x4000],
            0xD000..=0xD7FF => self.ram[at - 0xD000],
            0xF000 | 0xF001 => self.ym.status(),
            0xF002 => self.oki.status(),
            0xF008 => self.latches[0],
            0xF00A => self.latches[1],
            _ => 0xFF,
        }
    }

    /// Lets the chips run for `clocks` Z80 clocks.
    pub(crate) fn advance(&mut self, clocks: u32) {
        let level = &mut self.ym_level;
        self.ym.tick(clocks, |l, r| *level = l + r);
        // the OKI makes a sample every 132 of its clocks with pin 7 high, else every 165
        let period = Z80_HZ * if self.pin7 { 132 } else { 165 };
        self.oki_phase += u64::from(clocks) * OKI_HZ;
        while self.oki_phase >= period {
            self.oki_phase -= period;
            self.oki_levels = [self.oki_levels[1], self.oki.sample(&self.samples_rom)];
        }
        // an output sample is the mix's average over its time: the chips run faster than the output, and taking one
        // point of them would add noise across the whole spectrum
        let ym = self.ym_level as f32 / 32768.0 * YM_GAIN;
        // a line between the OKI's samples: at its low rate, steps would hiss
        let [last, now] = self.oki_levels.map(|v| v as f32);
        let at = (self.oki_phase as f32 / period as f32).min(1.0);
        let level = ym + (last + (now - last) * at) / 2048.0 * OKI_GAIN;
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

impl machine::Bus for Sound {
    fn read(&mut self, addr: u16) -> u8 {
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0xD000..=0xD7FF => self.ram[usize::from(addr - 0xD000)] = val,
            0xF000 => self.ym.write_address(val),
            0xF001 => self.ym.write_data(val),
            0xF002 => self.oki.write(val, &self.samples_rom),
            0xF004 => self.bank = val & 1 != 0,
            0xF006 => self.pin7 = val & 1 != 0,
            _ => {}
        }
    }
}
