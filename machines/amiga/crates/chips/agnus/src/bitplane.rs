//! Bitplane DMA: the display window, the data fetch window and the plane pointers (facts D1-D12).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bitplane {
    pt: [u32; 8],
    /// The AGA Alice: eight planes (BPLCON0 bit 4 is BPU3), BPL7PT and BPL8PT (fact A2).
    aga: bool,
    /// The ECS or AGA chips (super-hires). Not saved: the machine sets it from its model.
    #[serde(skip)]
    ecs: bool,
    /// FMODE bit 14 (AGA BSCAN2), and whether this line takes BPL2MOD for every plane under it (fact A11).
    #[serde(skip)]
    scan_double: bool,
    #[serde(skip)]
    second_modulo: bool,
    mod1: i16,
    mod2: i16,
    pub ddfstrt: u16,
    pub ddfstop: u16,
    pub diwstrt: u16,
    pub diwstop: u16,
    /// DIWHIGH once written (ECS and AGA, fact V19); a write of DIWSTRT or DIWSTOP drops it.
    diwhigh: Option<u16>,
    /// FMODE bits 1-0 (AGA, fact A9): the words each plane fetches at once, 1, 2 or 4.
    fetch_words: u8,
    /// BPLCON0: bit 15 HIRES, bits 14-12 BPU, bit 11 HAM, bit 10 DBLPF, bit 9 COLOR, bit 2 LACE.
    pub bplcon0: u16,
    /// Inside the vertical display window on the current line.
    v_active: bool,
    fetched: bool,
}

/// A word fetched for a plane at this colour clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    pub plane: u8,
    /// The words fetched: `n` of them are valid (1, or 2 or 4 with a wide FMODE).
    pub words: [u16; 4],
    pub n: u8,
    /// This was the last word of the group: Denise's shifters take the group (the BPL1DAT write, fact D6).
    pub last_of_group: bool,
}

impl Default for Bitplane {
    fn default() -> Self {
        Self::new()
    }
}

impl Bitplane {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pt: [0; 8],
            aga: false,
            ecs: false,
            scan_double: false,
            second_modulo: false,
            mod1: 0,
            mod2: 0,
            ddfstrt: 0,
            ddfstop: 0,
            diwstrt: 0,
            diwstop: 0,
            diwhigh: None,
            fetch_words: 1,
            bplcon0: 0,
            v_active: false,
            fetched: false,
        }
    }

    pub fn write_bplpt(&mut self, plane: usize, hi: bool, v: u16) {
        let p = &mut self.pt[plane];
        *p = if hi {
            (*p & 0xFFFF) | (u32::from(v & 0x1F) << 16)
        } else {
            (*p & 0x1F_0000) | u32::from(v & 0xFFFE)
        };
    }

    pub fn write_bplmod(&mut self, odd: bool, v: u16) {
        if odd {
            self.mod1 = v as i16;
        } else {
            self.mod2 = v as i16;
        }
    }

    /// Selects the AGA Alice (eight planes).
    pub fn set_aga(&mut self, aga: bool) {
        self.aga = aga;
    }

    /// FMODE (AGA, fact A9): bits 1-0 give the fetch width, 16 bits (0), 32 (1, 2) or 64 (3).
    pub fn write_fmode(&mut self, v: u16) {
        self.scan_double = v & 0x4000 != 0;
        self.fetch_words = match v & 3 {
            0 => 1,
            3 => 4,
            _ => 2,
        };
    }

    /// Super-hires (BPLCON0 bit 6 without HIRES) on an ECS or AGA chip (fact V14).
    #[must_use]
    pub fn shres(&self) -> bool {
        self.ecs && self.bplcon0 & 0x8040 == 0x0040
    }

    /// Selects the ECS or AGA chips, which have super-hires.
    pub fn set_ecs(&mut self, ecs: bool) {
        self.ecs = ecs;
    }

    #[must_use]
    pub fn planes(&self) -> u8 {
        let n = ((self.bplcon0 >> 12) & 7) as u8;
        if self.aga && self.bplcon0 & 0x10 != 0 {
            return 8;
        }
        // as many as there are slots in a fetch group: the AGA's wider fetches leave room for more (fact A14)
        if self.shres() {
            n.min((2 * self.fetch_words).min(8))
        } else if self.hires() {
            n.min((4 * self.fetch_words).min(8))
        } else if self.aga {
            n
        } else {
            n.min(6)
        }
    }

    #[must_use]
    pub fn hires(&self) -> bool {
        self.bplcon0 & 0x8000 != 0
    }

    pub fn write_diwstrt(&mut self, v: u16) {
        self.diwstrt = v;
        self.diwhigh = None;
    }

    pub fn write_diwstop(&mut self, v: u16) {
        self.diwstop = v;
        self.diwhigh = None;
    }

    /// DIWHIGH: bits 2-0 are V10-V8 of the start, bit 5 H8 of the start, bits 10-8 V10-V8 of the stop and bit 13 H8 of the stop (fact V19).
    pub fn write_diwhigh(&mut self, v: u16) {
        self.diwhigh = Some(v);
    }

    /// First and last vertical line of the window (fact D3): V7-V0 of DIWSTRT and DIWSTOP; V8 of the start is 0 and V8 of the stop the inverse
    /// of V7, unless DIWHIGH was written after them and gives V10-V8 (fact V19).
    #[must_use]
    pub fn v_window(&self) -> (u16, u16) {
        let start = self.diwstrt >> 8;
        let stop_lo = self.diwstop >> 8;
        if let Some(h) = self.diwhigh {
            return (start | (h & 7) << 8, stop_lo | (h >> 8 & 7) << 8);
        }
        let stop = if stop_lo & 0x80 == 0 {
            stop_lo | 0x100
        } else {
            stop_lo
        };
        (start, stop)
    }

    /// First and last horizontal position of the window in lores pixels (fact D4): H8 is 0 for the start and 1 for the stop, or DIWHIGH's.
    #[must_use]
    pub fn h_window(&self) -> (u16, u16) {
        if let Some(h) = self.diwhigh {
            return (
                self.diwstrt & 0xFF | (h >> 5 & 1) << 8,
                self.diwstop & 0xFF | (h >> 13 & 1) << 8,
            );
        }
        (self.diwstrt & 0xFF, 0x100 | (self.diwstop & 0xFF))
    }

    /// The beam is at the start of a line: decides whether the line is inside the vertical window.
    pub fn start_line(&mut self, vpos: u16) {
        let (start, stop) = self.v_window();
        // the lines alternate from the window's first
        self.second_modulo = (vpos ^ start) & 1 != 0;
        if vpos == start {
            self.v_active = true;
        }
        if vpos == stop {
            self.v_active = false;
        }
    }

    pub fn start_frame(&mut self) {
        self.v_active = false;
    }

    #[must_use]
    pub fn v_active(&self) -> bool {
        self.v_active
    }

    /// The fetch (if any) at colour clock `hpos` of the current line. The caller supplies `read` for the chip RAM word at an address and calls
    /// `end_line` at the end of every line that fetched.
    pub fn fetch(&mut self, hpos: u16, mut read: impl FnMut(u32) -> u16) -> Option<Fetch> {
        let n = self.planes();
        if n == 0 || !self.v_active || hpos < self.ddfstrt {
            return None;
        }
        // A fetch group lasts as long as the pixels of one fetch (lores 8 colour clocks a word, hires 4); a block is a group, or two in hires at the
        // 16-bit width, never under eight colour clocks (fact V1, A9). The fetch runs from DDFSTRT through the first block that starts at or after
        // DDFSTOP (facts D7, V18), so a span that is not a multiple of the block still fetches its last block.
        let w = u16::from(self.fetch_words);
        let group = if self.shres() {
            2 * w
        } else if self.hires() {
            4 * w
        } else {
            8 * w
        };
        // both are powers of two (the fetch width is 1, 2 or 4), so masks do for the remainders
        let block = group.max(8);
        let rel = hpos - self.ddfstrt;
        let g_start = hpos - (rel & (block - 1));
        let last_start =
            self.ddfstrt + ((self.ddfstop.saturating_sub(self.ddfstrt) + block - 1) & !(block - 1));
        if g_start > last_start {
            return None;
        }
        // The planes' slots come in the first eight colour clocks of a group, or in all of a shorter one: two in super-hires and four in hires
        // at the 16-bit width (fact A14).
        let off = rel & (group - 1);
        // The slot of each plane within a group (HRM figures 6-11 and 6-12): lores slots 0..7 -> -,4,6,2,-,3,5,1; hires 0..3 -> 4,2,3,1.
        let order: &[u8] = match group {
            2 => &[1, 0],
            4 => &[3, 1, 2, 0],
            _ => &[6, 3, 5, 1, 7, 2, 4, 0],
        };
        let plane = *order.get(usize::from(off))?;
        if plane >= n {
            return None;
        }
        self.fetched = true;
        let mut words = [0u16; 4];
        let mut a = self.pt[plane as usize];
        for slot in words.iter_mut().take(usize::from(self.fetch_words)) {
            *slot = read(a);
            a = (a + 2) & 0x1F_FFFE;
        }
        self.pt[plane as usize] = a;
        Some(Fetch {
            plane,
            words,
            n: self.fetch_words,
            last_of_group: plane == 0,
        })
    }

    /// The end of a line that fetched: the modulos are added to the pointers (odd planes BPL1MOD, even planes BPL2MOD) (fact D8).
    pub fn end_line(&mut self) {
        if !self.fetched {
            return;
        }
        self.fetched = false;
        for i in 0..8 {
            let first = if self.scan_double {
                !self.second_modulo
            } else {
                i % 2 == 0
            };
            let m = if first { self.mod1 } else { self.mod2 };
            self.pt[i] = self.pt[i].wrapping_add(i32::from(m) as u32) & 0x1F_FFFE;
        }
    }

    /// Refuses a restored fetch width that is not 1, 2 or 4 words (it sizes slices of the fetched words).
    ///
    /// # Errors
    /// The refusal message.
    pub fn validate(&self) -> Result<(), String> {
        if matches!(self.fetch_words, 1 | 2 | 4) {
            Ok(())
        } else {
            Err(format!(
                "the bitplane fetch width is {} words",
                self.fetch_words
            ))
        }
    }

    /// BPL1MOD and BPL2MOD, for the debug summary.
    #[must_use]
    pub fn modulos(&self) -> (i16, i16) {
        (self.mod1, self.mod2)
    }

    #[must_use]
    pub fn pointer(&self, plane: usize) -> u32 {
        self.pt[plane]
    }
}

#[cfg(test)]
mod validate_tests {
    use super::Bitplane;

    #[test]
    fn a_restored_fetch_width_must_be_one_two_or_four_words() {
        let mut b = Bitplane::new();
        for fmode in 0..4 {
            b.write_fmode(fmode);
            assert!(b.validate().is_ok());
        }
        for bad in [0u8, 3, 5, 255] {
            b.fetch_words = bad;
            assert!(b.validate().is_err(), "{bad}");
        }
    }

    /// Fact A14: a fetch group has room for so many planes, and no more are fetched.
    #[test]
    fn the_planes_are_as_many_as_a_fetch_group_has_slots_for() {
        let planes = |aga: bool, fmode: u16, bplcon0: u16| {
            let mut b = Bitplane::new();
            b.set_ecs(true);
            b.set_aga(aga);
            b.write_fmode(fmode);
            b.bplcon0 = bplcon0;
            b.v_active = true;
            (b.ddfstrt, b.ddfstop) = (0x38, 0xD0);
            (0x38..0xD8)
                .filter_map(|h| b.fetch(h, |_| 0))
                .fold(0u16, |seen, f| seen | 1 << f.plane)
                .count_ones()
        };
        let (seven, eight) = (0x7000, 0x0010);
        for (mode, by_width) in [(0, [8, 8, 8]), (0x8000, [4, 8, 8]), (0x0040, [2, 4, 8])] {
            for (fmode, want) in [(0, by_width[0]), (1, by_width[1]), (3, by_width[2])] {
                assert_eq!(
                    planes(true, fmode, mode | eight),
                    want,
                    "{mode:04x} {fmode}"
                );
            }
        }
        assert_eq!(planes(true, 0, seven), 7);
        // the older chips stop at six in lores
        assert_eq!(planes(false, 0, seven), 6);
    }
}
