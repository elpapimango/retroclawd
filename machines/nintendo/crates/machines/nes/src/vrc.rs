//! Konami's VRC2, VRC4, VRC6 and VRC7 (mappers 21-26 and 85): PRG and CHR banks, the interrupt counter the last three share, and
//! the VRC6's sound. Written from the nesdev wiki's register descriptions. The VRC7's FM sound is not emulated.

use crate::cart::Mirror;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Kind {
    Vrc2,
    Vrc4,
    Vrc6,
    Vrc7,
}

/// A counter of scanlines (341 dots, three a CPU cycle) or CPU cycles that interrupts when it passes `$FF`.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Irq {
    latch: u8,
    counter: u8,
    prescaler: u16,
    /// Count CPU cycles instead of lines.
    cycles: bool,
    enable: bool,
    enable_after_ack: bool,
    pending: bool,
}

impl Irq {
    fn control(&mut self, v: u8) {
        self.enable_after_ack = v & 1 != 0;
        self.enable = v & 2 != 0;
        self.cycles = v & 4 != 0;
        self.pending = false;
        if self.enable {
            self.counter = self.latch;
            self.prescaler = 0;
        }
    }

    fn acknowledge(&mut self) {
        self.pending = false;
        self.enable = self.enable_after_ack;
    }

    fn tick(&mut self) {
        if !self.enable {
            return;
        }
        if !self.cycles {
            self.prescaler = self.prescaler.wrapping_add(3);
            if self.prescaler < 341 {
                return;
            }
            self.prescaler -= 341;
        }
        if self.counter == 0xFF {
            self.counter = self.latch;
            self.pending = true;
        } else {
            self.counter += 1;
        }
    }
}

/// One of the VRC6's voices: three registers, a divider of the CPU clock and the place in its waveform.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Voice {
    regs: [u8; 3],
    divider: u16,
    step: u8,
    /// The sawtooth's sum.
    sum: u8,
}

impl Voice {
    fn on(&self) -> bool {
        self.regs[2] & 0x80 != 0
    }

    /// The divider, `shift` places faster; true when it ran out.
    fn tick(&mut self, shift: u8) -> bool {
        if self.divider > 0 {
            self.divider -= 1;
            return false;
        }
        self.divider = (u16::from(self.regs[2] & 0x0F) << 8 | u16::from(self.regs[1])) >> shift;
        true
    }

    fn write(&mut self, reg: usize, v: u8) {
        self.regs[reg] = v;
        if !self.on() {
            self.step = 0;
            self.sum = 0;
        }
    }

    fn pulse(&self) -> u8 {
        let r = self.regs[0];
        let high = r & 0x80 != 0 || (self.step & 0x0F) <= (r >> 4 & 7);
        if self.on() && high { r & 0x0F } else { 0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Vrc {
    pub(crate) kind: Kind,
    /// The CPU address lines wired to the chip's two register select pins.
    pins: [u16; 2],
    /// The VRC2a leaves the lowest CHR bank bit unconnected.
    chr_shift: u8,
    prg: [u8; 3],
    chr: [u16; 8],
    /// VRC4: `$8000` and `$C000` change places.
    swap: bool,
    /// VRC6 `$B003`: CHR layout, mirroring.
    ppu_mode: u8,
    irq: Irq,
    voices: [Voice; 3],
    /// VRC6 `$9003`: halt, 16 and 256 times the pitch.
    pitch: u8,
}

impl Vrc {
    /// The chip of one of the mappers 21-26 and 85. Submapper 0 does not say which board of a mapper it is: both boards'
    /// address lines then select, as no game uses the other board's.
    pub(crate) fn new(mapper: u16, submapper: u8) -> Vrc {
        let (kind, pins) = match (mapper, submapper) {
            (21, 1) => (Kind::Vrc4, [0x02, 0x04]),
            (21, 2) => (Kind::Vrc4, [0x40, 0x80]),
            (21, _) => (Kind::Vrc4, [0x42, 0x84]),
            (22, _) => (Kind::Vrc2, [0x02, 0x01]),
            (23, 1) => (Kind::Vrc4, [0x01, 0x02]),
            (23, 2) => (Kind::Vrc4, [0x04, 0x08]),
            (23, 3) => (Kind::Vrc2, [0x01, 0x02]),
            (23, _) => (Kind::Vrc4, [0x05, 0x0A]),
            (25, 1) => (Kind::Vrc4, [0x02, 0x01]),
            (25, 2) => (Kind::Vrc4, [0x08, 0x04]),
            (25, 3) => (Kind::Vrc2, [0x02, 0x01]),
            (25, _) => (Kind::Vrc4, [0x0A, 0x05]),
            (24, _) => (Kind::Vrc6, [0x01, 0x02]),
            (26, _) => (Kind::Vrc6, [0x02, 0x01]),
            _ => (Kind::Vrc7, [0x18, 0]),
        };
        Vrc {
            kind,
            pins,
            chr_shift: u8::from(mapper == 22),
            prg: [0; 3],
            chr: [0; 8],
            swap: false,
            ppu_mode: 0x20,
            irq: Irq::default(),
            voices: [Voice::default(); 3],
            pitch: 0,
        }
    }

    /// A write to `$8000-$FFFF`; the mirroring it asks for, if any.
    pub(crate) fn write(&mut self, addr: u16, v: u8) -> Option<Mirror> {
        let reg =
            usize::from(addr & self.pins[0] != 0) | usize::from(addr & self.pins[1] != 0) << 1;
        match self.kind {
            Kind::Vrc2 | Kind::Vrc4 => self.write_vrc4(addr, reg, v),
            Kind::Vrc6 => self.write_vrc6(addr, reg, v),
            Kind::Vrc7 => self.write_vrc7(addr, reg, v),
        }
    }

    fn write_vrc4(&mut self, addr: u16, reg: usize, v: u8) -> Option<Mirror> {
        let four = self.kind == Kind::Vrc4;
        match addr >> 12 {
            0x8 => self.prg[0] = v & 0x1F,
            0x9 if four && reg & 2 != 0 => self.swap = v & 2 != 0,
            0x9 => return Some(mirror(if four { v & 3 } else { v & 1 })),
            0xA => self.prg[1] = v & 0x1F,
            page @ 0xB..=0xE => {
                let bank = &mut self.chr[(usize::from(page) - 0xB) * 2 + (reg >> 1)];
                *bank = if reg & 1 == 0 {
                    *bank & 0x1F0 | u16::from(v & 0x0F)
                } else {
                    *bank & 0x00F | u16::from(v & if four { 0x1F } else { 0x0F }) << 4
                };
            }
            _ if four => match reg {
                0 => self.irq.latch = self.irq.latch & 0xF0 | v & 0x0F,
                1 => self.irq.latch = self.irq.latch & 0x0F | v << 4,
                2 => self.irq.control(v),
                _ => self.irq.acknowledge(),
            },
            _ => {}
        }
        None
    }

    fn write_vrc6(&mut self, addr: u16, reg: usize, v: u8) -> Option<Mirror> {
        match (addr >> 12, reg) {
            (0x8, _) => self.prg[0] = v & 0x0F,
            (0xC, _) => self.prg[1] = v & 0x1F,
            (0x9, 3) => self.pitch = v & 7,
            (0xB, 3) => {
                self.ppu_mode = v;
                return Some(mirror(v >> 2 & 3));
            }
            (page @ 0x9..=0xB, 0..=2) => self.voices[usize::from(page) - 9].write(reg, v),
            (page @ 0xD..=0xE, _) => self.chr[(usize::from(page) - 0xD) * 4 + reg] = v.into(),
            (0xF, 0) => self.irq.latch = v,
            (0xF, 1) => self.irq.control(v),
            (0xF, 2) => self.irq.acknowledge(),
            _ => {}
        }
        None
    }

    fn write_vrc7(&mut self, addr: u16, reg: usize, v: u8) -> Option<Mirror> {
        match (addr >> 12, reg) {
            (0x8, _) => self.prg[reg] = v & 0x3F,
            (0x9, 0) => self.prg[2] = v & 0x3F,
            (page @ 0xA..=0xD, _) => self.chr[(usize::from(page) - 0xA) * 2 + reg] = v.into(),
            (0xE, 0) => return Some(mirror(v & 3)),
            (0xE, _) => self.irq.latch = v,
            (0xF, 0) => self.irq.control(v),
            (0xF, _) => self.irq.acknowledge(),
            _ => {} // $9010 and $9030: the FM sound
        }
        None
    }

    /// The 8 KiB PRG bank at `$8000 + slot * $2000`, of `banks`.
    pub(crate) fn prg_bank(&self, slot: usize, banks: usize) -> usize {
        let last = |n: usize| (banks + 2 - n) % banks;
        let prg = |n: usize| usize::from(self.prg[n]);
        let bank = match (self.kind, slot) {
            (_, 3) => banks - 1,
            (Kind::Vrc2 | Kind::Vrc4, 1) => prg(1),
            (Kind::Vrc2 | Kind::Vrc4, slot) => {
                if (slot == 2) == self.swap {
                    prg(0)
                } else {
                    last(4)
                }
            }
            (Kind::Vrc6, 2) => prg(1),
            (Kind::Vrc6, slot) => prg(0) * 2 + slot,
            (Kind::Vrc7, slot) => prg(slot),
        };
        bank % banks
    }

    /// The offset into CHR memory of the PPU address `a` (`$0000-$1FFF`).
    pub(crate) fn chr_offset(&self, a: usize) -> usize {
        let slot = a >> 10 & 7;
        let mode = self.ppu_mode & 3;
        let bank = if self.kind != Kind::Vrc6 || mode == 0 || (mode >= 2 && slot < 4) {
            usize::from(self.chr[slot]) >> self.chr_shift
        } else {
            // 2 KiB banks: the lowest bit is the PPU's A10, or the register's own when bit 5 is clear
            let reg = if mode == 1 { slot / 2 } else { slot / 2 + 2 };
            let bank = usize::from(self.chr[reg]);
            if self.ppu_mode & 0x20 != 0 {
                bank & !1 | slot & 1
            } else {
                bank
            }
        };
        bank * 0x400 + (a & 0x3FF)
    }

    pub(crate) fn irq(&self) -> bool {
        self.irq.pending
    }

    /// One CPU cycle.
    pub(crate) fn tick(&mut self) {
        self.irq.tick();
        if self.kind != Kind::Vrc6 || self.pitch & 1 != 0 {
            return;
        }
        let shift = match self.pitch >> 1 {
            0 => 0,
            1 => 4,
            _ => 8,
        };
        for (i, voice) in self.voices.iter_mut().enumerate() {
            if !voice.on() || !voice.tick(shift) {
                continue;
            }
            if i < 2 {
                voice.step = voice.step.wrapping_sub(1) & 0x0F;
                continue;
            }
            // the sawtooth adds its rate on every second clock and starts again after the seventh time
            voice.step += 1;
            if voice.step >= 14 {
                voice.step = 0;
                voice.sum = 0;
            } else if voice.step & 1 == 0 {
                voice.sum = voice.sum.wrapping_add(voice.regs[0] & 0x3F);
            }
        }
    }

    /// The VRC6's level, 0-61: two four-bit pulses and a five-bit sawtooth.
    pub(crate) fn sound(&self) -> u8 {
        if self.kind != Kind::Vrc6 {
            return 0;
        }
        self.voices[0].pulse() + self.voices[1].pulse() + (self.voices[2].sum >> 3)
    }
}

fn mirror(v: u8) -> Mirror {
    match v {
        0 => Mirror::Vertical,
        1 => Mirror::Horizontal,
        2 => Mirror::Single0,
        _ => Mirror::Single1,
    }
}
