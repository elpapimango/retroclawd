//! `DMACON` / `DMACONR`: which DMA channels are enabled (facts in the DMACON rows).

use serde::{Deserialize, Serialize};

pub mod bit {
    pub const AUD0: u16 = 1 << 0;
    pub const AUD1: u16 = 1 << 1;
    pub const AUD2: u16 = 1 << 2;
    pub const AUD3: u16 = 1 << 3;
    pub const DISK: u16 = 1 << 4;
    pub const SPRITE: u16 = 1 << 5;
    pub const BLITTER: u16 = 1 << 6;
    pub const COPPER: u16 = 1 << 7;
    pub const BITPLANE: u16 = 1 << 8;
    /// The master DMA enable.
    pub const DMAEN: u16 = 1 << 9;
    /// Blitter priority ("blitter nasty").
    pub const BLTPRI: u16 = 1 << 10;
    pub const BZERO: u16 = 1 << 13;
    pub const BBUSY: u16 = 1 << 14;
}

const WRITABLE: u16 = 0x07FF;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Dmacon {
    bits: u16,
}

impl Dmacon {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A write to `DMACON`: bit 15 selects set or clear for the bits named in 10-0.
    pub fn write(&mut self, v: u16) {
        let b = v & WRITABLE;
        if v & 0x8000 != 0 {
            self.bits |= b;
        } else {
            self.bits &= !b;
        }
    }

    /// `DMACONR`: the enables with the blitter status bits (busy, zero) passed in by the caller.
    #[must_use]
    pub fn read(&self, blitter_busy: bool, blitter_zero: bool) -> u16 {
        self.bits
            | if blitter_busy { bit::BBUSY } else { 0 }
            | if blitter_zero { bit::BZERO } else { 0 }
    }

    /// A channel is enabled when its own bit and the master enable are both set.
    #[must_use]
    pub fn enabled(&self, channel: u16) -> bool {
        self.bits & bit::DMAEN != 0 && self.bits & channel != 0
    }

    #[must_use]
    pub fn raw(&self) -> u16 {
        self.bits
    }
}
