//! The NEC uPD77C25 signal processor of the DSP-1 cartridges, written from Fullsnes ("SNES Cart DSP-n"). It runs the chip's
//! own program, which is the user's firmware file (2048 24 bit instructions followed by 1024 words of data, 8192 bytes); the
//! SNES talks to it through the data and status registers. The serial port is not connected on these boards.

use serde::{Deserialize, Serialize};

/// The size of a firmware image: program and data ROM.
pub const FIRMWARE_BYTES: usize = 2048 * 3 + 1024 * 2;
/// The chip's instruction rate.
const HZ: u64 = 7_600_000;
const MASTER_HZ: u64 = 21_477_272;

const RQM: u16 = 0x8000;
const DRS: u16 = 0x1000;
const DRC: u16 = 0x0400;

const S0: u8 = 1;
const S1: u8 = 2;
const C: u8 = 4;
const Z: u8 = 8;
const OV0: u8 = 16;
const OV1: u8 = 32;

#[derive(Clone, Serialize, Deserialize)]
pub struct Dsp {
    /// The firmware is not part of a state.
    #[serde(skip)]
    program: Vec<u32>,
    #[serde(skip)]
    data: Vec<u16>,
    #[serde(with = "crate::state::array")]
    ram: [u16; 256],
    pc: u16,
    stack: [u16; 4],
    sp: u8,
    dp: u8,
    rp: u16,
    k: u16,
    l: u16,
    acc: [u16; 2],
    flags: [u8; 2],
    tr: u16,
    trb: u16,
    sr: u16,
    dr: u16,
    clock: u64,
}

impl Dsp {
    pub fn new(firmware: &[u8]) -> Result<Dsp, String> {
        if firmware.len() != FIRMWARE_BYTES {
            return Err(format!(
                "a DSP firmware image has {FIRMWARE_BYTES} bytes, this one {}",
                firmware.len()
            ));
        }
        let (code, data) = firmware.split_at(2048 * 3);
        // every image has a "jump while RQM" among its first four instructions, which tells the byte order
        let big = code
            .as_chunks::<3>()
            .0
            .iter()
            .take(4)
            .any(|c| c[0] == 0x97 && c[1] == 0xC0);
        let program = code
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                if big {
                    u32::from_be_bytes([0, c[0], c[1], c[2]])
                } else {
                    u32::from_le_bytes([c[0], c[1], c[2], 0])
                }
            })
            .collect();
        let data = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                let c = *c;
                if big {
                    u16::from_be_bytes(c)
                } else {
                    u16::from_le_bytes(c)
                }
            })
            .collect();
        Ok(Dsp {
            program,
            data,
            ram: [0; 256],
            pc: 0,
            stack: [0; 4],
            sp: 0,
            dp: 0,
            rp: 0x3FF,
            k: 0,
            l: 0,
            acc: [0; 2],
            flags: [0; 2],
            tr: 0,
            trb: 0,
            sr: 0,
            dr: 0,
            clock: 0,
        })
    }

    /// Takes over the firmware of `like` (a loaded state does not carry it).
    pub fn take_firmware(&mut self, like: &Dsp) {
        self.program.clone_from(&like.program);
        self.data.clone_from(&like.data);
    }

    /// Whether the fields a saved state sets are in range.
    pub fn check_state(&self) -> Result<(), String> {
        if self.pc > 0x7FF || self.sp > 3 || self.rp > 0x3FF || self.clock >= MASTER_HZ {
            return Err("the DSP is out of range".to_string());
        }
        Ok(())
    }

    pub fn run(&mut self, master_clocks: u64) {
        self.clock += master_clocks * HZ;
        while self.clock >= MASTER_HZ {
            self.clock -= MASTER_HZ;
            self.step();
        }
    }

    /// The SNES reads the status register.
    pub fn read_status(&self) -> u8 {
        (self.sr >> 8) as u8
    }

    /// One byte of the data register has been moved by the SNES.
    fn transferred(&mut self) {
        if self.sr & DRC != 0 {
            self.sr &= !RQM;
        } else if self.sr & DRS == 0 {
            self.sr |= DRS;
        } else {
            self.sr &= !(DRS | RQM);
        }
    }

    pub fn read_data(&mut self) -> u8 {
        let high = self.sr & (DRC | DRS) == DRS;
        let v = if high { self.dr >> 8 } else { self.dr } as u8;
        self.transferred();
        v
    }

    pub fn write_data(&mut self, v: u8) {
        if self.sr & (DRC | DRS) == DRS {
            self.dr = (self.dr & 0x00FF) | (v as u16) << 8;
        } else {
            self.dr = (self.dr & 0xFF00) | v as u16;
        }
        self.transferred();
    }

    fn source(&mut self, src: u32) -> u16 {
        match src {
            0 => self.trb,
            1 => self.acc[0],
            2 => self.acc[1],
            3 => self.tr,
            4 => self.dp as u16,
            5 => self.rp,
            6 => self.data[self.rp as usize & 0x3FF],
            7 => 0x8000 - (self.flags[0] & S1 != 0) as u16,
            8 => {
                self.sr |= RQM;
                self.dr
            }
            9 => self.dr,
            10 => self.sr,
            13 => self.k,
            14 => self.l,
            15 => self.ram[self.dp as usize],
            _ => 0,
        }
    }

    fn destination(&mut self, dst: u32, v: u16) {
        match dst {
            1 => self.acc[0] = v,
            2 => self.acc[1] = v,
            3 => self.tr = v,
            4 => self.dp = v as u8,
            5 => self.rp = v & 0x3FF,
            6 => {
                self.dr = v;
                self.sr |= RQM;
            }
            7 => self.sr = (self.sr & 0x907C) | (v & !0x907C),
            10 => self.k = v,
            11 => {
                self.k = v;
                self.l = self.data[self.rp as usize & 0x3FF];
            }
            12 => {
                self.l = v;
                self.k = self.ram[self.dp as usize | 0x40];
            }
            13 => self.l = v,
            14 => self.trb = v,
            15 => self.ram[self.dp as usize] = v,
            _ => {}
        }
    }

    fn alu(&mut self, op: u32, q: usize, p: u16) {
        let a = self.acc[q];
        let carry = (self.flags[q ^ 1] & C != 0) as u16;
        let old = self.flags[q];
        let mut c = false;
        let mut overflow = None;
        let r = match op {
            1 => a | p,
            2 => a & p,
            3 => a ^ p,
            4 | 6 | 8 => {
                let p = if op == 8 { 1 } else { p };
                let borrow = if op == 6 { carry } else { 0 };
                let full = (a as u32)
                    .wrapping_sub(p as u32)
                    .wrapping_sub(borrow as u32);
                let r = full as u16;
                c = full > 0xFFFF;
                overflow = Some((a ^ p) & (a ^ r) & 0x8000 != 0);
                r
            }
            5 | 7 | 9 => {
                let p = if op == 9 { 1 } else { p };
                let extra = if op == 7 { carry } else { 0 };
                let full = a as u32 + p as u32 + extra as u32;
                let r = full as u16;
                c = full > 0xFFFF;
                overflow = Some((a ^ r) & (p ^ r) & 0x8000 != 0);
                r
            }
            10 => !a,
            11 => {
                c = a & 1 != 0;
                (a >> 1) | (a & 0x8000)
            }
            12 => {
                c = a & 0x8000 != 0;
                a << 1 | carry
            }
            13 => a << 2 | 3,
            14 => a << 4 | 15,
            _ => a.rotate_left(8),
        };
        let s0 = r & 0x8000 != 0;
        let mut f = 0;
        if s0 {
            f |= S0;
        }
        if r == 0 {
            f |= Z;
        }
        if c {
            f |= C;
        }
        match overflow {
            Some(true) => {
                f |= OV0 | (if s0 { S1 } else { 0 }) | ((old & OV1) ^ OV1);
            }
            Some(false) => f |= old & (S1 | OV1),
            None => f |= if s0 { S1 } else { 0 },
        }
        self.flags[q] = f;
        self.acc[q] = r;
    }

    fn step(&mut self) {
        let op = self.program[self.pc as usize & 0x7FF];
        self.pc = (self.pc + 1) & 0x7FF;
        match op >> 22 {
            0 | 1 => {
                // the multiplier's product of the registers as they were before this instruction
                let product = (self.k as i16 as i32 * self.l as i16 as i32) << 1;
                let psel = (op >> 20) & 3;
                let code = (op >> 16) & 15;
                let q = (op >> 15 & 1) as usize;
                let dpl = (op >> 13) & 3;
                let dph = ((op >> 9) & 15) as u8;
                let rpdec = op & 0x100 != 0;
                let src = (op >> 4) & 15;
                let dst = op & 15;
                let v = self.source(src);
                if code != 0 {
                    let p = match psel {
                        0 => self.ram[self.dp as usize],
                        1 => v,
                        2 => (product >> 16) as u16,
                        _ => product as u16,
                    };
                    self.alu(code, q, p);
                }
                self.destination(dst, v);
                if dst != 4 {
                    let low = match dpl {
                        1 => self.dp.wrapping_add(1),
                        2 => self.dp.wrapping_sub(1),
                        3 => 0,
                        _ => self.dp,
                    } & 15;
                    self.dp = ((self.dp & 0xF0) | low) ^ (dph << 4);
                }
                if rpdec && dst != 5 {
                    self.rp = self.rp.wrapping_sub(1) & 0x3FF;
                }
                if op & 0x40_0000 != 0 {
                    self.sp = self.sp.wrapping_sub(1) & 3;
                    self.pc = self.stack[self.sp as usize] & 0x7FF;
                }
            }
            2 => self.jump(op),
            _ => {
                let v = (op >> 6) as u16;
                self.destination(op & 15, v);
            }
        }
    }

    fn jump(&mut self, op: u32) {
        let code = (op >> 13) & 0x1FF;
        let target = ((op >> 2) & 0x7FF) as u16;
        let [fa, fb] = self.flags;
        let dpl = self.dp & 15;
        let flag = |f: u8, m: u8| f & m != 0;
        let take = match code {
            0x100 | 0x101 => true,
            0x140 | 0x141 => {
                self.stack[self.sp as usize] = self.pc;
                self.sp = (self.sp + 1) & 3;
                true
            }
            0x080 => !flag(fa, C),
            0x082 => flag(fa, C),
            0x084 => !flag(fb, C),
            0x086 => flag(fb, C),
            0x088 => !flag(fa, Z),
            0x08A => flag(fa, Z),
            0x08C => !flag(fb, Z),
            0x08E => flag(fb, Z),
            0x090 => !flag(fa, OV0),
            0x092 => flag(fa, OV0),
            0x094 => !flag(fb, OV0),
            0x096 => flag(fb, OV0),
            0x098 => !flag(fa, OV1),
            0x09A => flag(fa, OV1),
            0x09C => !flag(fb, OV1),
            0x09E => flag(fb, OV1),
            0x0A0 => !flag(fa, S0),
            0x0A2 => flag(fa, S0),
            0x0A4 => !flag(fb, S0),
            0x0A6 => flag(fb, S0),
            0x0A8 => !flag(fa, S1),
            0x0AA => flag(fa, S1),
            0x0AC => !flag(fb, S1),
            0x0AE => flag(fb, S1),
            0x0B0 => dpl == 0,
            0x0B1 => dpl != 0,
            0x0B2 => dpl == 15,
            0x0B3 => dpl != 15,
            // the serial port never answers
            0x0B4 | 0x0B8 => true,
            0x0BC => self.sr & RQM == 0,
            0x0BE => self.sr & RQM != 0,
            _ => false,
        };
        if take {
            self.pc = target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ld(v: u16, dst: u32) -> u32 {
        3 << 22 | (v as u32) << 6 | dst
    }

    fn firmware(code: &[u32]) -> Vec<u8> {
        let mut f = vec![0u8; FIRMWARE_BYTES];
        for (i, op) in code.iter().enumerate() {
            f[i * 3..i * 3 + 3].copy_from_slice(&op.to_le_bytes()[..3]);
        }
        f
    }

    #[test]
    fn multiplies_and_hands_the_result_out() {
        // K = 0x4000, L = 2; A += high half of K*L*2; DR = A
        let add_m = 2 << 20 | 5 << 16;
        let dr_from_a = 1 << 4 | 6;
        let mut d = Dsp::new(&firmware(&[ld(0x4000, 10), ld(2, 13), add_m, dr_from_a])).unwrap();
        for _ in 0..4 {
            d.step();
        }
        assert_eq!(d.read_status() & 0x80, 0x80);
        assert_eq!((d.read_data(), d.read_data()), (1, 0));
        assert_eq!(d.read_status() & 0x80, 0);
    }
}
