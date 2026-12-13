//! The blitter in area mode (facts T1-T9 of the blitter group): copy, logic function, shifts, masks, descending and fill. Line mode is not implemented.
//!
//! The blit is carried out at once when `BLTSIZE` is written and the busy flag stays up for the time the real blitter takes (HRM chapter 6, "Blitter
//! Speed"): a chip memory access pattern that matters only while the CPU or the display reads the destination during the blit (a documented gap).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Blitter {
    pub con0: u16,
    pub con1: u16,
    pub afwm: u16,
    pub alwm: u16,
    /// Pointers A, B, C, D (19 bits).
    pub pt: [u32; 4],
    /// Modulos A, B, C, D (bytes, signed).
    pub modulo: [i16; 4],
    pub adat: u16,
    pub bdat: u16,
    pub cdat: u16,
    pub zero: bool,
}

/// Source/destination channel indices.
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;

impl Blitter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            afwm: 0xFFFF,
            alwm: 0xFFFF,
            ..Self::default()
        }
    }

    pub fn write_ptr(&mut self, ch: usize, hi: bool, v: u16) {
        let p = &mut self.pt[ch];
        *p = if hi {
            (*p & 0xFFFF) | (u32::from(v & 0x1F) << 16)
        } else {
            (*p & 0x1F_0000) | u32::from(v & 0xFFFE)
        };
    }

    #[must_use]
    pub fn line_mode(&self) -> bool {
        self.con1 & 1 != 0
    }

    /// The clocks per word the blit takes at 7.09 MHz (fact T3): A free, B adds 2, C and D free alone but 2 more together; minimum 4.
    #[must_use]
    pub fn ticks_per_word(&self) -> u32 {
        let use_b = self.con0 & 0x0400 != 0;
        let use_c = self.con0 & 0x0200 != 0;
        let use_d = self.con0 & 0x0100 != 0;
        4 + if use_b { 2 } else { 0 } + if use_c && use_d { 2 } else { 0 }
    }

    /// Runs a line blit of `len` pixels (the height field of BLTSIZE; the width is 2). Returns the clocks it takes (8 per pixel, fact T3).
    ///
    /// The semantics of BLTCON1 bits 4-2 (bit 4, here `sud`: the vertical axis is the major one when it is CLEAR; SUL: the minor step goes up or left; AUL: the major step goes up or
    /// left) are the common reading of the manual's octant table and are marked [H?] in the facts until a probe confirms them.
    pub fn run_line(&mut self, mem: &mut [u8], len: usize) -> u32 {
        let mask = mem.len() as u32 - 1;
        // Observed in PUAE (probe p15): with BLTCON1 bit 4 clear the line is Y-major, with it set X-major.
        let sud = self.con1 & 0x10 == 0;
        let sul = self.con1 & 0x08 != 0;
        let aul = self.con1 & 0x04 != 0;
        let sing = self.con1 & 0x02 != 0;
        let lf = (self.con0 & 0xFF) as u8;
        let use_c = self.con0 & 0x0200 != 0;
        let mut x_bit = u32::from(self.con0 >> 12);
        let mut tex = u32::from(self.con1 >> 12);
        let mut apt = self.pt[A] as u16 as i16;
        let amod = self.modulo[A];
        let bmod = self.modulo[B];
        let rowmod = i32::from(self.modulo[C]);
        let mut cpt = self.pt[C];
        let mut dpt = self.pt[D];
        let mut onedot_done = false;
        self.zero = true;
        for _ in 0..len {
            let a: u16 = 0x8000 >> x_bit;
            let b: u16 = if self.bdat >> tex & 1 != 0 { 0xFFFF } else { 0 };
            let ci = (cpt & mask & !1) as usize;
            let c = if use_c {
                u16::from(mem[ci]) << 8 | u16::from(mem[ci + 1])
            } else {
                self.cdat
            };
            let mut d = 0u16;
            for bit in 0..16 {
                let idx = ((a >> bit & 1) << 2 | (b >> bit & 1) << 1 | (c >> bit & 1)) as u8;
                d |= u16::from(lf >> idx & 1) << bit;
            }
            if d != 0 {
                self.zero = false;
            }
            // The destination is written whatever USED says (probe p15, cases with BLTCON0 = $x A4A: the reference draws; fact T10).
            if !(sing && onedot_done) {
                let di = (dpt & mask & !1) as usize;
                mem[di] = (d >> 8) as u8;
                mem[di + 1] = d as u8;
                onedot_done = true;
            }
            tex = (tex + 15) & 15;
            let sign = apt < 0;
            let step_x = |dec: bool, x_bit: &mut u32, cpt: &mut u32, dpt: &mut u32| {
                if dec {
                    if *x_bit == 0 {
                        *x_bit = 15;
                        *cpt = cpt.wrapping_sub(2) & 0x1F_FFFE;
                        *dpt = dpt.wrapping_sub(2) & 0x1F_FFFE;
                    } else {
                        *x_bit -= 1;
                    }
                } else {
                    *x_bit += 1;
                    if *x_bit == 16 {
                        *x_bit = 0;
                        *cpt = (*cpt + 2) & 0x1F_FFFE;
                        *dpt = (*dpt + 2) & 0x1F_FFFE;
                    }
                }
            };
            let mut y_changed = false;
            let mut step_y = |dec: bool, cpt: &mut u32, dpt: &mut u32| {
                let m = if dec { -rowmod } else { rowmod };
                *cpt = (*cpt as i32 + m) as u32 & 0x1F_FFFE;
                *dpt = (*dpt as i32 + m) as u32 & 0x1F_FFFE;
                y_changed = true;
            };
            if sign {
                apt = apt.wrapping_add(bmod);
            } else {
                apt = apt.wrapping_add(amod);
                if sud {
                    step_x(sul, &mut x_bit, &mut cpt, &mut dpt);
                } else {
                    step_y(sul, &mut cpt, &mut dpt);
                }
            }
            if sud {
                step_y(aul, &mut cpt, &mut dpt);
            } else {
                step_x(aul, &mut x_bit, &mut cpt, &mut dpt);
            }
            if y_changed {
                onedot_done = false;
            }
        }
        self.pt[A] = self.pt[A] & 0x1F_0000 | u32::from(apt as u16);
        self.pt[C] = cpt;
        self.pt[D] = dpt;
        self.con0 = self.con0 & 0x0FFF | (x_bit as u16) << 12;
        8 * len as u32
    }

    /// Runs an area blit of `h` rows of `w` words over chip RAM `mem` (size a power of two). Returns the clocks it takes.
    pub fn run_area(&mut self, mem: &mut [u8], w: usize, h: usize) -> u32 {
        let mask = mem.len() as u32 - 1;
        let rd = |mem: &[u8], a: u32| -> u16 {
            let i = (a & mask & !1) as usize;
            u16::from(mem[i]) << 8 | u16::from(mem[i + 1])
        };
        let use_ch = [
            self.con0 & 0x0800 != 0,
            self.con0 & 0x0400 != 0,
            self.con0 & 0x0200 != 0,
            self.con0 & 0x0100 != 0,
        ];
        let desc = self.con1 & 2 != 0;
        let ash = u32::from(self.con0 >> 12);
        let bsh = u32::from(self.con1 >> 12);
        let lf = (self.con0 & 0xFF) as u8;
        let fill_or = self.con1 & 0x08 != 0;
        let fill_xor = self.con1 & 0x10 != 0;
        let fci = self.con1 & 0x04 != 0;
        let step: i32 = if desc { -2 } else { 2 };
        let mut a_hold = 0u16;
        let mut b_hold = 0u16;
        // D is written one word late (the real pipeline reads the next word's sources first, fact T4).
        let mut pending: Option<(u32, u16)> = None;
        self.zero = true;
        for _row in 0..h {
            let mut carry = fci;
            for col in 0..w {
                if use_ch[A] {
                    self.adat = rd(mem, self.pt[A]);
                    self.pt[A] = (self.pt[A] as i32 + step) as u32 & 0x1F_FFFE;
                }
                if use_ch[B] {
                    self.bdat = rd(mem, self.pt[B]);
                    self.pt[B] = (self.pt[B] as i32 + step) as u32 & 0x1F_FFFE;
                }
                if use_ch[C] {
                    self.cdat = rd(mem, self.pt[C]);
                    self.pt[C] = (self.pt[C] as i32 + step) as u32 & 0x1F_FFFE;
                }
                // The first word mask applies to the first word fetched, the last word mask to the last (reversed roles in descending mode,
                // but the first word fetched is still "first": HRM "Descending Mode").
                let mut am = self.adat;
                if col == 0 {
                    am &= self.afwm;
                }
                if col == w - 1 {
                    am &= self.alwm;
                }
                let shift = |new: u16, hold: u16, sh: u32| -> u16 {
                    if desc {
                        (((u32::from(new) << 16) | u32::from(hold)) >> (16 - sh)) as u16
                    } else {
                        (((u32::from(hold) << 16) | u32::from(new)) >> sh) as u16
                    }
                };
                let a = shift(am, a_hold, ash);
                let b = shift(self.bdat, b_hold, bsh);
                a_hold = am;
                b_hold = self.bdat;
                let c = self.cdat;
                let mut d = 0u16;
                for bit in 0..16 {
                    let idx = ((a >> bit & 1) << 2 | (b >> bit & 1) << 1 | (c >> bit & 1)) as u8;
                    d |= u16::from(lf >> idx & 1) << bit;
                }
                if (fill_or || fill_xor) && desc {
                    let mut out = 0u16;
                    for bit in 0..16 {
                        let x = d >> bit & 1 != 0;
                        let o = if fill_xor { x ^ carry } else { x | carry };
                        out |= u16::from(o) << bit;
                        carry ^= x;
                    }
                    d = out;
                }
                if d != 0 {
                    self.zero = false;
                }
                if use_ch[D] {
                    if let Some((a, v)) = pending.take() {
                        let i = (a & mask & !1) as usize;
                        mem[i] = (v >> 8) as u8;
                        mem[i + 1] = v as u8;
                    }
                    pending = Some((self.pt[D], d));
                    self.pt[D] = (self.pt[D] as i32 + step) as u32 & 0x1F_FFFE;
                }
            }
            // The modulos: added in ascending mode, subtracted in descending mode, for the channels that are used.
            for ch in 0..4 {
                if use_ch[ch] {
                    let m = i32::from(self.modulo[ch]);
                    self.pt[ch] =
                        (self.pt[ch] as i32 + if desc { -m } else { m }) as u32 & 0x1F_FFFE;
                }
            }
        }
        if let Some((a, v)) = pending {
            let i = (a & mask & !1) as usize;
            mem[i] = (v >> 8) as u8;
            mem[i + 1] = v as u8;
        }
        self.ticks_per_word() * (w * h) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Vec<u8> {
        vec![0; 1024]
    }

    fn put(m: &mut [u8], a: usize, v: u16) {
        m[a] = (v >> 8) as u8;
        m[a + 1] = v as u8;
    }

    fn get(m: &[u8], a: usize) -> u16 {
        u16::from(m[a]) << 8 | u16::from(m[a + 1])
    }

    #[test]
    fn copy_a_to_d_moves_words_and_applies_modulos() {
        let mut m = mem();
        for i in 0..6 {
            put(&mut m, i * 2, 0x1000 + i as u16);
        }
        let mut b = Blitter::new();
        b.con0 = 0x09F0; // A and D, minterm F0
        b.pt[A] = 0;
        b.pt[D] = 0x100;
        b.modulo[A] = 2;
        b.modulo[D] = 4;
        let clocks = b.run_area(&mut m, 2, 2);
        assert_eq!(get(&m, 0x100), 0x1000);
        assert_eq!(get(&m, 0x102), 0x1001);
        // row 2 reads from A + 2 words + 2 modulo = word 3 and writes at D + 2 words + 4
        assert_eq!(get(&m, 0x100 + 4 + 4), 0x1003);
        assert_eq!(clocks, 4 * 4);
        assert!(!b.zero);
    }

    #[test]
    fn minterm_ca_cookie_cut() {
        let mut m = mem();
        put(&mut m, 0, 0xFF00); // A mask
        put(&mut m, 0x10, 0x1234); // B source
        put(&mut m, 0x20, 0xAAAA); // C background
        let mut b = Blitter::new();
        b.con0 = 0x0FCA;
        b.pt = [0, 0x10, 0x20, 0x30];
        b.run_area(&mut m, 1, 1);
        assert_eq!(get(&m, 0x30), 0x12AA);
    }

    #[test]
    fn shift_right_carries_bits_between_words() {
        let mut m = mem();
        put(&mut m, 0, 0x00FF);
        put(&mut m, 2, 0xFF00);
        let mut b = Blitter::new();
        b.con0 = 0x49F0; // A shift 4, A and D
        b.pt = [0, 0, 0, 0x40];
        b.run_area(&mut m, 2, 1);
        assert_eq!(get(&m, 0x40), 0x000F);
        assert_eq!(get(&m, 0x42), 0xFFF0);
    }

    #[test]
    fn descending_inclusive_fill() {
        let mut m = mem();
        put(&mut m, 0, 0b0010_0100_0000_0000);
        let mut b = Blitter::new();
        b.con0 = 0x09F0;
        b.con1 = 0x0002 | 0x0008;
        b.pt = [0, 0, 0, 0x40];
        b.run_area(&mut m, 1, 1);
        assert_eq!(get(&m, 0x40), 0b0011_1100_0000_0000);
    }

    #[test]
    fn zero_flag_stays_set_when_nothing_is_written() {
        let mut m = mem();
        let mut b = Blitter::new();
        b.con0 = 0x0900;
        b.pt = [0, 0, 0, 0x40];
        b.run_area(&mut m, 1, 1);
        assert!(b.zero);
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn horizontal_line_sets_consecutive_pixels() {
        let mut m = vec![0u8; 1024];
        let mut b = Blitter::new();
        // octant with X major, always +x, sometimes +y: SUD=0, SUL=0, AUL=0. dx=5, dy=0: apt = 4*0 - 2*5 = -10 (sign set), amod = -20, bmod = 0.
        b.con0 = 0x0BCA; // A, C, D enabled, B not: A&B | A&!B... use the common $CA-like function; here D = A | C
        b.con0 = 0x0B00 | 0xFA; // D = A + C
        b.con1 = 0x0001 | 0x0040 | 0x0010; // line, sign, bit 4 set = X-major (observed, fact T7)
        b.pt = [(-10i16 as u16).into(), 0, 0x40, 0x40];
        b.modulo = [-20, 0, 40, 40];
        b.adat = 0x8000;
        b.bdat = 0xFFFF;
        b.run_line(&mut m, 6);
        assert_eq!(u16::from(m[0x40]) << 8 | u16::from(m[0x41]), 0xFC00);
    }
}
