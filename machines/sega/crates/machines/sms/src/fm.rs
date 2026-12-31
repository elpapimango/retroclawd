//! The FM sound of the Japanese Master System and the FM Sound Unit: a YM2413 at `$F0`/`$F1` and the audio control at `$F2`, whose
//! two bits a program reads back to find the unit (with the I/O chip off, `$3E` bit 2) (facts F1-F3).

use serde::{Deserialize, Serialize};
use ym2413::{CLOCKS_PER_SAMPLE, Ym2413};

/// The PSG's four channels are 1.0 each; a channel's full swing of the FM chip is 255. The balance is Genesis Plus GX's.
const LEVEL: f32 = 1.0 / 255.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FmUnit {
    pub chip: Ym2413,
    /// 0: PSG alone, 1: FM alone, 2: neither, 3: both.
    pub control: u8,
    acc: u32,
    out: i32,
}

impl FmUnit {
    pub fn psg_heard(&self) -> bool {
        matches!(self.control, 0 | 3)
    }

    pub fn write_io(&mut self, port: u8, value: u8) {
        match port {
            0xF0 => self.chip.write_address(value),
            0xF1 => self.chip.write_data(value),
            0xF2 => self.control = value & 3,
            _ => {}
        }
    }

    /// Runs the chip for `clocks` Z80 clocks; what is heard of it.
    pub fn advance(&mut self, clocks: u32) -> f32 {
        self.acc += clocks;
        while self.acc >= CLOCKS_PER_SAMPLE {
            self.acc -= CLOCKS_PER_SAMPLE;
            self.out = self.chip.sample().iter().sum();
        }
        if self.control & 1 != 0 {
            self.out as f32 * LEVEL
        } else {
            0.0
        }
    }

    pub fn check_state(&self) -> Result<(), String> {
        if self.control > 3 || self.acc >= CLOCKS_PER_SAMPLE || self.out.abs() > 1 << 14 {
            return Err("the FM unit's state is out of range".to_string());
        }
        self.chip.check_state()
    }
}
