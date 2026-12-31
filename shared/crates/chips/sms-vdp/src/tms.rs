//! The TMS9918A's picture: Graphics I, Graphics II, Text and Multicolor, with 32 sprites of which four show on a line.
//! Facts T1-T9 in `machines/sega/docs/sms-facts.md`; the source is SMS Power's documents (`[H]`), checked against a
//! reference emulator where a game uses the feature.

use crate::{MAX_WIDTH, Model, Vdp};

/// The 16 colours as RGB (fact T9); index 0 is transparent and shows the backdrop.
const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0x00, 0x00, 0x00],
    [0x21, 0xC8, 0x42],
    [0x5E, 0xDC, 0x78],
    [0x54, 0x55, 0xED],
    [0x7D, 0x76, 0xFC],
    [0xD4, 0x52, 0x4D],
    [0x42, 0xEB, 0xF5],
    [0xFC, 0x55, 0x54],
    [0xFF, 0x79, 0x78],
    [0xD4, 0xC1, 0x54],
    [0xE6, 0xCE, 0x80],
    [0x21, 0xB0, 0x3B],
    [0xC9, 0x5B, 0xBA],
    [0xCC, 0xCC, 0xCC],
    [0xFF, 0xFF, 0xFF],
];

impl Vdp {
    pub(crate) fn render_tms_line(&mut self, y: usize) {
        debug_assert_eq!(self.model, Model::Tms9918);
        let r = self.regs;
        let backdrop = r[7] & 15;
        let mut px = [backdrop; MAX_WIDTH];
        if r[1] & 0x40 != 0 {
            let text = r[1] & 0x10 != 0;
            if self.hides(0) {
                // the backdrop is there already
            } else if text {
                self.tms_text(y, &mut px);
            } else if r[0] & 2 != 0 {
                self.tms_graphics2(y, &mut px);
            } else if r[1] & 8 != 0 {
                self.tms_multicolor(y, &mut px);
            } else {
                self.tms_graphics1(y, &mut px);
            }
            if !text {
                let without = px;
                self.tms_sprites(y, &mut px);
                if self.hides(1) {
                    px = without;
                }
            }
        }
        let base = y * MAX_WIDTH * 3;
        for (x, p) in px.iter().enumerate() {
            // colour 0 is transparent: the backdrop shows (fact T1)
            let c = if *p == 0 { backdrop } else { *p };
            self.frame[base + x * 3..base + x * 3 + 3]
                .copy_from_slice(&PALETTE[usize::from(c & 15)]);
        }
    }

    fn vr(&self, addr: usize) -> u8 {
        self.vram[addr & 0x3FFF]
    }

    fn tms_names(&self) -> usize {
        usize::from(self.regs[2] & 0x0F) << 10
    }

    fn tms_graphics1(&self, y: usize, px: &mut [u8; MAX_WIDTH]) {
        let (nt, ct, pg) = (
            self.tms_names(),
            usize::from(self.regs[3]) << 6,
            usize::from(self.regs[4] & 7) << 11,
        );
        for (x, p) in px.iter_mut().enumerate() {
            let name = usize::from(self.vr(nt + (y >> 3) * 32 + (x >> 3)));
            let bits = self.vr(pg + name * 8 + (y & 7));
            let col = self.vr(ct + (name >> 3));
            *p = if bits & (0x80 >> (x & 7)) != 0 {
                col >> 4
            } else {
                col & 15
            };
        }
    }

    fn tms_graphics2(&self, y: usize, px: &mut [u8; MAX_WIDTH]) {
        let r = &self.regs;
        let nt = self.tms_names();
        let ct = usize::from(r[3] & 0x80) << 6;
        let pg = usize::from(r[4] & 4) << 11;
        // R3 bits 6-0 and R4 bits 1-0 mask the character's index bits (fact T3)
        let ct_mask = usize::from(r[3] & 0x7F) << 3 | 7;
        let pg_mask = usize::from(r[4] & 3) << 8 | 0xFF;
        for (x, p) in px.iter_mut().enumerate() {
            let row = y >> 3;
            let idx = usize::from(self.vr(nt + row * 32 + (x >> 3))) | (row >> 3) << 8;
            let bits = self.vr(pg + (idx & pg_mask) * 8 + (y & 7));
            let col = self.vr(ct + (idx & ct_mask) * 8 + (y & 7));
            *p = if bits & (0x80 >> (x & 7)) != 0 {
                col >> 4
            } else {
                col & 15
            };
        }
    }

    fn tms_text(&self, y: usize, px: &mut [u8; MAX_WIDTH]) {
        let (nt, pg) = (self.tms_names(), usize::from(self.regs[4] & 7) << 11);
        let (fg, bg) = (self.regs[7] >> 4, self.regs[7] & 15);
        // 40 cells of 6 pixels between 8 pixels of backdrop (fact T4)
        for (cx, p) in px[8..248].iter_mut().enumerate() {
            let name = usize::from(self.vr(nt + (y >> 3) * 40 + cx / 6));
            let bits = self.vr(pg + name * 8 + (y & 7));
            *p = if bits & (0x80 >> (cx % 6)) != 0 {
                fg
            } else {
                bg
            };
        }
    }

    fn tms_multicolor(&self, y: usize, px: &mut [u8; MAX_WIDTH]) {
        let (nt, pg) = (self.tms_names(), usize::from(self.regs[4] & 7) << 11);
        for (x, p) in px.iter_mut().enumerate() {
            let row = y >> 3;
            let name = usize::from(self.vr(nt + row * 32 + (x >> 3)));
            let byte = self.vr(pg + name * 8 + (row & 3) * 2 + ((y & 7) >> 2));
            // the high nibble is the left block (fact T5, unverified)
            *p = if x & 4 == 0 { byte >> 4 } else { byte & 15 };
        }
    }

    fn tms_sprites(&mut self, y: usize, px: &mut [u8; MAX_WIDTH]) {
        let r = self.regs;
        let sat = usize::from(r[5] & 0x7F) << 7;
        let pg = usize::from(r[6] & 7) << 11;
        let big = r[1] & 2 != 0;
        let mag = if r[1] & 1 != 0 { 2 } else { 1 };
        let size = if big { 16 } else { 8 } * mag;
        let line = y as i32;
        let mut shown = 0;
        let mut owner = [false; MAX_WIDTH];
        let mut colour = [0u8; MAX_WIDTH];
        for i in 0..32usize {
            let sy = self.vr(sat + i * 4);
            if sy == 0xD0 {
                break;
            }
            let mut top = i32::from(sy) + 1;
            if top > 240 {
                top -= 256;
            }
            if line < top || line >= top + size {
                continue;
            }
            shown += 1;
            if shown > 4 {
                // the fifth sprite: the flag stays up with the first one's number (fact T6)
                if self.status & 0x40 == 0 {
                    self.status = self.status & 0xE0 | 0x40 | i as u8;
                }
                break;
            }
            let mut sx = i32::from(self.vr(sat + i * 4 + 1));
            let attr = self.vr(sat + i * 4 + 3);
            if attr & 0x80 != 0 {
                sx -= 32;
            }
            let mut name = usize::from(self.vr(sat + i * 4 + 2));
            if big {
                name &= 0xFC;
            }
            let row = ((line - top) / mag) as usize;
            for dx in 0..size {
                let xp = sx + dx;
                if !(0..256).contains(&xp) {
                    continue;
                }
                let col = (dx / mag) as usize;
                let half = if big && col >= 8 { 16 } else { 0 };
                let byte = self.vr(pg + name * 8 + half + row);
                if byte & (0x80 >> (col & 7)) == 0 {
                    continue;
                }
                let xp = xp as usize;
                if owner[xp] {
                    self.status |= 0x20;
                } else {
                    owner[xp] = true;
                    colour[xp] = attr & 15;
                }
            }
        }
        for x in 0..MAX_WIDTH {
            if owner[x] && colour[x] != 0 {
                px[x] = colour[x];
            }
        }
    }
}
