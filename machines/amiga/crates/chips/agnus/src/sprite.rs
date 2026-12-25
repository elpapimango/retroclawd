//! Sprite DMA: the eight channels read their control words and their two data words a line, as the Sprite Hardware chapter of the Hardware
//! Reference Manual describes (nodes 00AE-00D1, fact S1-S4).
//!
//! A channel starts every frame by reading its two control words (VSTART/HSTART and VSTOP/control) from its pointer, waits for the beam to
//! reach VSTART, then reads two data words a line until the beam reaches VSTOP, where the next two words are a new control pair. The exact
//! colour clock of each channel's slot is not observable without DMA contention (not modelled), so the slots are placed in the horizontal
//! blanking, one per channel (fact S4, a proposal: the manual only says the fetch happens "during the horizontal blanking interval").

use serde::{Deserialize, Serialize};

/// The first line on which sprite DMA runs (fact S3).
pub const FIRST_LINE: u16 = 25;
/// The colour clock of channel `n`'s slot (fact S4).
#[must_use]
pub const fn slot_hpos(n: usize) -> u16 {
    0x14 + 2 * n as u16
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    /// The next slot reads a control pair.
    Header,
    /// A control pair was read: wait for the beam to reach VSTART.
    Wait,
    /// Between VSTART and VSTOP: each slot reads a data pair.
    Data,
}

/// What a slot did, for Denise to take over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteWrite {
    /// The words went to SPRxPOS and SPRxCTL (which disarms the sprite).
    Control { sprite: u8, pos: u16, ctl: u16 },
    /// The words went to SPRxDATA and SPRxDATB (which arms it).
    Data { sprite: u8, a: u16, b: u16 },
    /// With an AGA sprite width (fact A10): `n` words (2 or 4) of SPRxDATA and of SPRxDATB, the first word the leftmost 16 pixels.
    WideData {
        sprite: u8,
        a: [u16; 4],
        b: [u16; 4],
        n: u8,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpriteDma {
    pt: [u32; 8],
    state: [State; 8],
    vstart: [u16; 8],
    vstop: [u16; 8],
    /// Words a sprite fetches at once: 1, 2 or 4 (FMODE bits 3-2, fact A10).
    words: u8,
    /// FMODE bit 15 (AGA SSCAN2), and the sprites whose SPRxPOS asks for doubling (bit 7, fact A12). Not saved: see `restore_scan`.
    #[serde(skip)]
    scan_enable: bool,
    #[serde(skip)]
    doubled: [bool; 8],
}

impl Default for SpriteDma {
    fn default() -> Self {
        Self::new()
    }
}

impl SpriteDma {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pt: [0; 8],
            state: [State::Header; 8],
            vstart: [0; 8],
            vstop: [0; 8],
            words: 1,
            scan_enable: false,
            doubled: [false; 8],
        }
    }

    pub fn write_pt(&mut self, n: usize, hi: bool, v: u16) {
        let p = &mut self.pt[n & 7];
        *p = if hi {
            (*p & 0xFFFF) | (u32::from(v & 0x1F) << 16)
        } else {
            (*p & 0x1F_0000) | u32::from(v & 0xFFFE)
        };
    }

    /// FMODE (AGA, fact A10): bits 3-2 (SPAGEM, SPR32) give the width: 00 is 16 bits, 01 and 10 are 32, 11 is 64.
    pub fn write_fmode(&mut self, v: u16) {
        self.scan_enable = v & 0x8000 != 0;
        self.words = match (v >> 2) & 3 {
            0 => 1,
            3 => 4,
            _ => 2,
        };
    }

    /// After a restore: the doubling enables again, from FMODE and each sprite's SPRxPOS.
    pub fn restore_scan(&mut self, fmode: u16, pos: [u16; 8]) {
        self.scan_enable = fmode & 0x8000 != 0;
        self.doubled = pos.map(|p| p & 0x80 != 0);
    }

    /// Refuses a restored width that is not 1, 2 or 4 words.
    ///
    /// # Errors
    /// The refusal message.
    pub fn validate(&self) -> Result<(), String> {
        if matches!(self.words, 1 | 2 | 4) {
            Ok(())
        } else {
            Err(format!("the sprite fetch width is {} words", self.words))
        }
    }

    #[must_use]
    pub fn pointer(&self, n: usize) -> u32 {
        self.pt[n & 7]
    }

    /// The start of a frame: every channel looks for a control pair again.
    pub fn start_frame(&mut self) {
        self.state = [State::Header; 8];
    }

    /// The beam is at `(vpos, hpos)`; `enabled` is the sprite DMA enable. Returns what channel `n` did if `hpos` is its slot.
    pub fn slot(
        &mut self,
        vpos: u16,
        hpos: u16,
        enabled: bool,
        mut read: impl FnMut(u32) -> u16,
    ) -> Option<SpriteWrite> {
        if !enabled || vpos < FIRST_LINE {
            return None;
        }
        // the slots are every second colour clock from sprite 0's (`slot_hpos`)
        let off = hpos.wrapping_sub(slot_hpos(0));
        if off >= 16 || off & 1 != 0 {
            return None;
        }
        let n = usize::from(off / 2);
        let mut word = |pt: &mut u32| {
            let w = read(*pt);
            *pt = (*pt + 2) & 0x1F_FFFE;
            w
        };
        if self.state[n] == State::Wait && vpos == self.vstart[n] {
            self.state[n] = State::Data;
        }
        // The stop line ends a usage whether or not the start line was reached: with VSTOP before VSTART the channel reads its next control
        // pair at VSTOP and never draws the first one (fact S6, observed in p29).
        if self.state[n] != State::Header && vpos == self.vstop[n] {
            self.state[n] = State::Header;
        }
        match self.state[n] {
            State::Header => {
                let pos = word(&mut self.pt[n]);
                let ctl = word(&mut self.pt[n]);
                // The control block is as wide as a line of data (A and B words): the rest of it is padding (fact A10).
                for _ in 2..2 * self.words {
                    word(&mut self.pt[n]);
                }
                self.vstart[n] = pos >> 8 | (ctl & 4) << 6;
                self.vstop[n] = ctl >> 8 | (ctl & 2) << 7;
                self.doubled[n] = pos & 0x80 != 0;
                self.state[n] = State::Wait;
                Some(SpriteWrite::Control {
                    sprite: n as u8,
                    pos,
                    ctl,
                })
            }
            State::Wait => None,
            // a doubled sprite's line repeats: nothing is fetched on every second one
            State::Data
                if self.scan_enable
                    && self.doubled[n]
                    && (vpos.wrapping_sub(self.vstart[n])) & 1 != 0 =>
            {
                None
            }
            State::Data if self.words > 1 => {
                let k = usize::from(self.words);
                let mut a = [0u16; 4];
                let mut b = [0u16; 4];
                for w in a.iter_mut().take(k) {
                    *w = word(&mut self.pt[n]);
                }
                for w in b.iter_mut().take(k) {
                    *w = word(&mut self.pt[n]);
                }
                Some(SpriteWrite::WideData {
                    sprite: n as u8,
                    a,
                    b,
                    n: self.words,
                })
            }
            State::Data => {
                let a = word(&mut self.pt[n]);
                let b = word(&mut self.pt[n]);
                Some(SpriteWrite::Data {
                    sprite: n as u8,
                    a,
                    b,
                })
            }
        }
    }
}
