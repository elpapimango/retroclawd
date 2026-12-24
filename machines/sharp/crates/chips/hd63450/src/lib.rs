//! Hitachi HD63450 (Motorola MC68450) DMA controller, from the data sheet: four channels, dual-address transfers of bytes, words and
//! longs, the continue, array-chain and link-array-chain modes, errors and vectored interrupts.
//!
//! The machine owns the bus: it raises a request with [`Dmac::transfer`] and gets back the clocks one operand took. What is not
//! modelled: single-address transfers (the X68000 board cannot make them) and bus arbitration inside an operand.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const CHANNELS: usize = 4;

pub const CSR_COC: u8 = 0x80;
pub const CSR_BTC: u8 = 0x40;
pub const CSR_NDT: u8 = 0x20;
pub const CSR_ERR: u8 = 0x10;
pub const CSR_ACT: u8 = 0x08;

const CCR_STR: u8 = 0x80;
const CCR_CNT: u8 = 0x40;
const CCR_HLT: u8 = 0x20;
const CCR_SAB: u8 = 0x10;
const CCR_INT: u8 = 0x08;

/// CER codes (data sheet, "Error code").
const ERR_CONFIG: u8 = 0x01;
const ERR_TIMING: u8 = 0x02;
const ERR_ADDRESS_MAR: u8 = 0x05;
const ERR_ADDRESS_DAR: u8 = 0x06;
const ERR_BUS_MAR: u8 = 0x09;
const ERR_BUS_DAR: u8 = 0x0A;
const ERR_BUS_BAR: u8 = 0x0B;
const ERR_COUNT_MTC: u8 = 0x0D;
const ERR_COUNT_BTC: u8 = 0x0F;
const ERR_ABORT: u8 = 0x11;

/// Clocks of one DMA bus cycle, and of taking and giving back the bus for an operand.
const CYCLE: u32 = 4;
const OVERHEAD: u32 = 2;

/// Nothing answered at the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusError;

/// The bus as the controller drives it, with the function code of the register set (MFC, DFC, BFC). `Err` is a bus error.
pub trait DmaBus {
    fn read8(&mut self, addr: u32, fc: u8) -> Result<u8, BusError>;
    fn write8(&mut self, addr: u32, fc: u8, v: u8) -> Result<(), BusError>;
    fn read16(&mut self, addr: u32, fc: u8) -> Result<u16, BusError>;
    fn write16(&mut self, addr: u32, fc: u8, v: u16) -> Result<(), BusError>;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Channel {
    pub csr: u8,
    pub cer: u8,
    pub dcr: u8,
    pub ocr: u8,
    pub scr: u8,
    pub ccr: u8,
    pub mtc: u16,
    pub mar: u32,
    pub dar: u32,
    pub btc: u16,
    pub bar: u32,
    pub niv: u8,
    pub eiv: u8,
    pub mfc: u8,
    pub cpr: u8,
    pub dfc: u8,
    pub bfc: u8,
    /// REQG 11 makes its first operand by itself.
    first: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dmac {
    ch: [Channel; CHANNELS],
    gcr: u8,
}

/// What one operand did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub clocks: u32,
    /// The channel finished with this operand (the DONE line).
    pub done: bool,
}

/// How a channel that makes its own requests wants the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auto {
    /// All of it until the block is done.
    Maximum,
    /// One part in this many.
    Limited(u32),
}

impl Default for Dmac {
    fn default() -> Self {
        Self::new()
    }
}

impl Dmac {
    #[must_use]
    pub fn new() -> Self {
        let mut d = Self {
            ch: Default::default(),
            gcr: 0,
        };
        d.reset();
        d
    }

    /// The vectors read $0F after a reset (uninitialised interrupt); everything else is 0.
    pub fn reset(&mut self) {
        self.gcr = 0;
        for c in &mut self.ch {
            *c = Channel {
                niv: 0x0F,
                eiv: 0x0F,
                ..Channel::default()
            };
        }
    }

    #[must_use]
    pub fn channel(&self, n: usize) -> &Channel {
        &self.ch[n]
    }

    /// One byte of the register file; `reg` is the offset from the chip's base.
    #[must_use]
    pub fn read(&self, reg: u8) -> u8 {
        let c = &self.ch[usize::from(reg >> 6)];
        let long = |v: u32, at: u8| (v >> (8 * (3 - at))) as u8;
        match reg & 0x3F {
            0x00 => c.csr,
            0x01 => c.cer,
            0x04 => c.dcr,
            0x05 => c.ocr,
            0x06 => c.scr,
            0x07 => c.ccr,
            0x0A => (c.mtc >> 8) as u8,
            0x0B => c.mtc as u8,
            r @ 0x0C..=0x0F => long(c.mar, r - 0x0C),
            r @ 0x14..=0x17 => long(c.dar, r - 0x14),
            0x1A => (c.btc >> 8) as u8,
            0x1B => c.btc as u8,
            r @ 0x1C..=0x1F => long(c.bar, r - 0x1C),
            0x25 => c.niv,
            0x27 => c.eiv,
            0x29 => c.mfc,
            0x2D => c.cpr,
            0x31 => c.dfc,
            0x39 => c.bfc,
            0x3F if reg == 0xFF => self.gcr,
            _ => 0xFF,
        }
    }

    /// Writes one byte of the register file. Starting a channel may read its first block from memory, so the bus is needed.
    pub fn write<B: DmaBus>(&mut self, reg: u8, v: u8, bus: &mut B) {
        let n = usize::from(reg >> 6);
        let c = &mut self.ch[n];
        let long = |old: u32, at: u8| {
            let shift = 8 * (3 - u32::from(at));
            old & !(0xFF << shift) | u32::from(v) << shift
        };
        match reg & 0x3F {
            0x00 => {
                c.csr &= !(v & (CSR_COC | CSR_BTC | CSR_NDT | CSR_ERR | 0x06));
                if v & CSR_ERR != 0 {
                    c.cer = 0;
                }
            }
            0x04 => c.dcr = v,
            0x05 => c.ocr = v,
            0x06 => c.scr = v & 15,
            0x07 => self.control(n, v, bus),
            0x0A => c.mtc = c.mtc & 0xFF | u16::from(v) << 8,
            0x0B => c.mtc = c.mtc & 0xFF00 | u16::from(v),
            r @ 0x0C..=0x0F => c.mar = long(c.mar, r - 0x0C),
            r @ 0x14..=0x17 => c.dar = long(c.dar, r - 0x14),
            0x1A => c.btc = c.btc & 0xFF | u16::from(v) << 8,
            0x1B => c.btc = c.btc & 0xFF00 | u16::from(v),
            r @ 0x1C..=0x1F => c.bar = long(c.bar, r - 0x1C),
            0x25 => c.niv = v,
            0x27 => c.eiv = v,
            0x29 => c.mfc = v & 7,
            0x2D => c.cpr = v & 3,
            0x31 => c.dfc = v & 7,
            0x39 => c.bfc = v & 7,
            0x3F if reg == 0xFF => self.gcr = v & 15,
            _ => {}
        }
    }

    fn control<B: DmaBus>(&mut self, n: usize, v: u8, bus: &mut B) {
        let c = &mut self.ch[n];
        c.ccr = v & (CCR_INT | CCR_HLT) | c.ccr & CCR_CNT;
        if v & CCR_SAB != 0 {
            if c.csr & CSR_ACT != 0 {
                c.fail(ERR_ABORT);
            }
            return;
        }
        if v & CCR_STR != 0 {
            if c.csr & (CSR_COC | CSR_BTC | CSR_NDT | CSR_ERR | CSR_ACT) != 0 {
                c.fail(ERR_TIMING);
                return;
            }
            c.start(bus);
        }
        let c = &mut self.ch[n];
        if v & CCR_CNT != 0 {
            if c.csr & CSR_ACT == 0 {
                c.fail(ERR_TIMING);
            } else if c.chain() != 0 {
                c.fail(ERR_CONFIG);
            } else {
                c.ccr |= CCR_CNT;
            }
        }
    }

    /// The channel takes a request of its device now.
    #[must_use]
    pub fn wants(&self, n: usize) -> bool {
        let c = &self.ch[n];
        c.running() && c.ocr & 2 != 0
    }

    /// The highest-priority channel that makes its own requests, and how fast.
    #[must_use]
    pub fn auto(&self) -> Option<(usize, Auto)> {
        (0..CHANNELS)
            .filter(|&n| self.ch[n].running() && (self.ch[n].ocr & 2 == 0 || self.ch[n].first))
            .min_by_key(|&n| (self.ch[n].cpr, n))
            .map(|n| {
                let limited = self.ch[n].ocr & 3 == 0;
                let rate = if limited {
                    Auto::Limited(2 << (self.gcr & 3))
                } else {
                    Auto::Maximum
                };
                (n, rate)
            })
    }

    /// Moves one operand on channel `n`. A channel that is not running does nothing.
    pub fn transfer<B: DmaBus>(&mut self, n: usize, bus: &mut B) -> Moved {
        let c = &mut self.ch[n];
        if !c.running() {
            return Moved::default();
        }
        c.first = false;
        match c.operand(bus) {
            Ok(cycles) => {
                let done = c.count(bus);
                Moved {
                    clocks: cycles * CYCLE + OVERHEAD,
                    done,
                }
            }
            Err(code) => {
                c.fail(code);
                Moved {
                    clocks: CYCLE + OVERHEAD,
                    done: false,
                }
            }
        }
    }

    fn interrupting(&self) -> Option<usize> {
        (0..CHANNELS)
            .filter(|&n| {
                let c = &self.ch[n];
                c.ccr & CCR_INT != 0 && c.csr & (CSR_COC | CSR_BTC | CSR_NDT | CSR_ERR) != 0
            })
            .min_by_key(|&n| (self.ch[n].cpr, n))
    }

    #[must_use]
    pub fn irq(&self) -> bool {
        self.interrupting().is_some()
    }

    /// The interrupt acknowledge cycle: the normal or the error vector of the channel that interrupts.
    #[must_use]
    pub fn iack(&self) -> Option<u8> {
        self.interrupting().map(|n| {
            let c = &self.ch[n];
            if c.csr & CSR_ERR != 0 { c.eiv } else { c.niv }
        })
    }
}

impl Channel {
    fn running(&self) -> bool {
        self.csr & CSR_ACT != 0 && self.ccr & CCR_HLT == 0
    }

    fn chain(&self) -> u8 {
        self.ocr >> 2 & 3
    }

    fn fail(&mut self, code: u8) {
        self.csr = self.csr & !CSR_ACT | CSR_ERR | CSR_COC;
        self.cer = code;
        self.ccr &= !(CCR_STR | CCR_CNT);
    }

    fn start<B: DmaBus>(&mut self, bus: &mut B) {
        let loaded = match self.chain() {
            0 if self.mtc == 0 => Err(ERR_COUNT_MTC),
            0 => Ok(()),
            1 => Err(ERR_CONFIG),
            2 if self.btc == 0 => Err(ERR_COUNT_BTC),
            _ => self.next_block(bus),
        };
        match loaded {
            Ok(()) => {
                self.csr |= CSR_ACT;
                self.cer = 0;
                self.first = self.ocr & 3 == 3;
            }
            Err(code) => self.fail(code),
        }
    }

    /// Loads the block the base address points at: address and count, and in a link array the next entry's address.
    fn next_block<B: DmaBus>(&mut self, bus: &mut B) -> Result<(), u8> {
        if self.bar & 1 != 0 {
            return Err(0x07);
        }
        let mut word = |at: u32| {
            bus.read16(at & 0xFF_FFFF, self.bfc)
                .map_err(|_| ERR_BUS_BAR)
        };
        let a = self.bar;
        self.mar = u32::from(word(a)?) << 16 | u32::from(word(a + 2)?);
        self.mtc = word(a + 4)?;
        if self.chain() == 3 {
            self.bar = u32::from(word(a + 6)?) << 16 | u32::from(word(a + 8)?);
        } else {
            self.bar = a.wrapping_add(6);
            self.btc = self.btc.wrapping_sub(1);
        }
        if self.mtc == 0 {
            Err(ERR_COUNT_MTC)
        } else {
            Ok(())
        }
    }

    /// One operand between memory and device; the bus cycles it took.
    fn operand<B: DmaBus>(&mut self, bus: &mut B) -> Result<u32, u8> {
        let to_memory = self.ocr & 0x80 != 0;
        let size = match self.ocr >> 4 & 3 {
            0 | 3 => 1u32,
            1 => 2,
            _ => 4,
        };
        let wide = self.dcr & 8 != 0;
        let (mar, dar) = (self.mar & 0xFF_FFFF, self.dar & 0xFF_FFFF);
        if size > 1 && mar & 1 != 0 {
            return Err(ERR_ADDRESS_MAR);
        }
        if size > 1 && wide && dar & 1 != 0 {
            return Err(ERR_ADDRESS_DAR);
        }
        let mut bytes = [0u8; 4];
        let mut cycles = 0;
        let len = size as usize;
        let mut access =
            |bus: &mut B, bytes: &mut [u8; 4], read: bool, memory: bool| -> Result<(), u8> {
                let (at, fc, code) = if memory {
                    (mar, self.mfc, ERR_BUS_MAR)
                } else {
                    (dar, self.dfc, ERR_BUS_DAR)
                };
                if size > 1 && (memory || wide) {
                    for i in (0..len).step_by(2) {
                        let a = at + i as u32;
                        if read {
                            let w = bus.read16(a, fc).map_err(|_| code)?;
                            bytes[i..i + 2].copy_from_slice(&w.to_be_bytes());
                        } else {
                            bus.write16(a, fc, u16::from_be_bytes([bytes[i], bytes[i + 1]]))
                                .map_err(|_| code)?;
                        }
                        cycles += 1;
                    }
                } else {
                    // an 8-bit device sits on every other address
                    for (i, b) in bytes.iter_mut().enumerate().take(len) {
                        let a = at + 2 * i as u32;
                        if read {
                            *b = bus.read8(a, fc).map_err(|_| code)?;
                        } else {
                            bus.write8(a, fc, *b).map_err(|_| code)?;
                        }
                        cycles += 1;
                    }
                }
                Ok(())
            };
        access(bus, &mut bytes, true, !to_memory)?;
        access(bus, &mut bytes, false, to_memory)?;
        let dev = if wide { size } else { size * 2 };
        let moved = |addr: u32, mode: u8, by: u32| match mode {
            1 => addr.wrapping_add(by),
            2 => addr.wrapping_sub(by),
            _ => addr,
        };
        self.mar = moved(self.mar, self.scr >> 2 & 3, size);
        self.dar = moved(self.dar, self.scr & 3, dev);
        Ok(cycles)
    }

    /// Counts the operand down; at the end of a block goes on to the next or finishes. True when the channel is done.
    fn count<B: DmaBus>(&mut self, bus: &mut B) -> bool {
        self.mtc = self.mtc.wrapping_sub(1);
        if self.mtc != 0 {
            return false;
        }
        let more = match self.chain() {
            2 => self.btc != 0,
            3 => self.bar != 0,
            _ => false,
        };
        if more {
            if let Err(code) = self.next_block(bus) {
                self.fail(code);
            }
            return false;
        }
        if self.ccr & CCR_CNT != 0 {
            self.ccr &= !CCR_CNT;
            self.csr |= CSR_BTC;
            self.mar = self.bar;
            self.mfc = self.bfc;
            self.mtc = self.btc;
            if self.mtc == 0 {
                self.fail(ERR_COUNT_BTC);
            }
            return false;
        }
        self.csr = self.csr & !CSR_ACT | CSR_COC;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ram(Vec<u8>);
    impl DmaBus for Ram {
        fn read8(&mut self, a: u32, _: u8) -> Result<u8, BusError> {
            self.0.get(a as usize).copied().ok_or(BusError)
        }
        fn write8(&mut self, a: u32, _: u8, v: u8) -> Result<(), BusError> {
            *self.0.get_mut(a as usize).ok_or(BusError)? = v;
            Ok(())
        }
        fn read16(&mut self, a: u32, f: u8) -> Result<u16, BusError> {
            Ok(u16::from(self.read8(a, f)?) << 8 | u16::from(self.read8(a + 1, f)?))
        }
        fn write16(&mut self, a: u32, f: u8, v: u16) -> Result<(), BusError> {
            self.write8(a, f, (v >> 8) as u8)?;
            self.write8(a + 1, f, v as u8)
        }
    }

    fn put(d: &mut Dmac, m: &mut Ram, reg: u8, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            d.write(reg + i as u8, *b, m);
        }
    }

    fn ram() -> Ram {
        Ram((0..4096).map(|i| i as u8).collect())
    }

    #[test]
    fn a_memory_copy_runs_by_itself_and_completes() {
        let (mut d, mut m) = (Dmac::new(), ram());
        put(&mut d, &mut m, 0x04, &[0x08, 0x11, 0x05]); // 16-bit port, words, auto maximum, both count up
        put(&mut d, &mut m, 0x0A, &[0, 4, 0, 0, 1, 0]);
        put(&mut d, &mut m, 0x14, &[0, 0, 8, 0]);
        d.write(0x25, 0x64, &mut m);
        d.write(0x07, 0x88, &mut m);
        assert_eq!(d.auto(), Some((0, Auto::Maximum)));
        let mut n = 0;
        while d.auto().is_some() {
            d.transfer(0, &mut m);
            n += 1;
        }
        assert_eq!(n, 4);
        assert_eq!(m.0[0x800..0x808], [0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(d.irq());
        assert_eq!(d.iack(), Some(0x64));
        d.write(0x00, 0xFF, &mut m);
        assert!(!d.irq());
    }

    #[test]
    fn a_device_request_moves_one_byte_and_the_last_one_says_done() {
        let (mut d, mut m) = (Dmac::new(), ram());
        put(&mut d, &mut m, 0x04, &[0x80, 0x82, 0x04]); // device to memory, bytes, external request
        put(&mut d, &mut m, 0x0A, &[0, 2, 0, 0, 2, 0]);
        put(&mut d, &mut m, 0x14, &[0, 0, 0, 0x55]);
        d.write(0x07, 0x80, &mut m);
        assert!(d.wants(0) && d.auto().is_none());
        assert!(!d.transfer(0, &mut m).done);
        assert!(d.transfer(0, &mut m).done);
        assert_eq!(m.0[0x200..0x203], [0x55, 0x55, 2]);
        assert!(!d.wants(0));
    }

    #[test]
    fn an_array_chain_loads_each_block() {
        let (mut d, mut m) = (Dmac::new(), ram());
        m.0[0x400..0x40C].copy_from_slice(&[0, 0, 1, 0, 0, 1, 0, 0, 1, 0x10, 0, 2]);
        put(&mut d, &mut m, 0x04, &[0x08, 0x09, 0x05]); // bytes, array chain, auto maximum
        put(&mut d, &mut m, 0x14, &[0, 0, 8, 0]);
        put(&mut d, &mut m, 0x1A, &[0, 2, 0, 0, 4, 0]);
        d.write(0x07, 0x80, &mut m);
        while d.auto().is_some() {
            d.transfer(0, &mut m);
        }
        assert_eq!(m.0[0x800..0x804], [0x00, 0x10, 0x11, 3]);
        assert_eq!(d.channel(0).csr, CSR_COC);
    }

    #[test]
    fn continue_reloads_from_the_base_registers() {
        let (mut d, mut m) = (Dmac::new(), ram());
        put(&mut d, &mut m, 0x04, &[0x08, 0x01, 0x05]);
        put(&mut d, &mut m, 0x0A, &[0, 1, 0, 0, 1, 0]);
        put(&mut d, &mut m, 0x14, &[0, 0, 8, 0]);
        put(&mut d, &mut m, 0x1A, &[0, 1, 0, 0, 3, 5]);
        d.write(0x07, 0xC0, &mut m);
        d.transfer(0, &mut m);
        assert_eq!(d.channel(0).csr, CSR_ACT | CSR_BTC);
        d.transfer(0, &mut m);
        assert_eq!(m.0[0x800..0x802], [0, 5]);
        assert_eq!(d.channel(0).csr & CSR_COC, CSR_COC);
    }

    #[test]
    fn a_bus_error_ends_the_channel_with_its_code_and_the_error_vector() {
        let (mut d, mut m) = (Dmac::new(), ram());
        put(&mut d, &mut m, 0x44, &[0x08, 0x01, 0x05]);
        put(&mut d, &mut m, 0x4A, &[0, 1, 0, 0x10, 0, 0]);
        d.write(0x67, 0x77, &mut m);
        d.write(0x47, 0x88, &mut m);
        d.transfer(1, &mut m);
        assert_eq!((d.channel(1).cer, d.iack()), (ERR_BUS_MAR, Some(0x77)));
    }

    #[test]
    fn starting_with_a_zero_count_or_a_set_status_is_an_error() {
        let (mut d, mut m) = (Dmac::new(), ram());
        d.write(0x07, 0x80, &mut m);
        assert_eq!(d.channel(0).cer, ERR_COUNT_MTC);
        d.write(0x07, 0x80, &mut m);
        assert_eq!(d.channel(0).cer, ERR_TIMING);
    }
}
