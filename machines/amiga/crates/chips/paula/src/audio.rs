//! Paula audio: four channels, each an eight-bit sample player fed by a DMA slot per line (Hardware Reference Manual chapter 5; the numbers the
//! manual does not give are rows Y1-Y10 of `machines/amiga/docs/hardware-facts.md`, observed with probes p30/p31 in the reference core).
//!
//! A channel reads one word per line at most (its slot on the line, fact Y1). The first word read after the DMA is enabled, and the first one
//! after the length counter ran out, loads the pointer and the counter from the location and length registers and raises the channel's
//! interrupt (fact Y3). Every word holds two samples, high byte first, one per period (fact Y2). Output is the sample times the volume times two
//! (fact Y5); channels 0 and 3 are the left output, 1 and 2 the right (fact Y6). An attached channel (ADKCON) plays nothing: its words become
//! the volume or the period of the next channel (fact Y7).

use serde::{Deserialize, Serialize};

/// The shortest period a channel runs at: one word per line is two samples per 227 clocks (fact Y4, [O]: periods 60 and 100 play at the pitch of 113).
pub const MIN_PERIOD: u16 = 113;
/// The colour clock of each channel's DMA slot on a line (fact Y1, [H?]: the slot table of the manual's memory chapter).
pub const SLOT: [u16; 4] = [13, 15, 17, 19];

/// Interrupt requests raised in one colour clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioEvents {
    pub irq: [bool; 4],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Channel {
    lc: u32,
    len: u16,
    per: u16,
    vol: u8,
    dma: bool,
    // playback state
    ptr: u32,
    remaining: u32,
    need_reload: bool,
    want: bool,
    buf: Option<u16>,
    cur: u16,
    playing: bool,
    /// 0: the next sample is the high byte of a new word, 1: the low byte of `cur`.
    phase: u8,
    cnt: u32,
    out: i8,
    /// For an attached channel that modulates both: the next word is a period.
    toggle: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Audio {
    ch: [Channel; 4],
    adkcon: u16,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ch: Default::default(),
            adkcon: 0,
        }
    }

    pub fn write_ptr(&mut self, ch: usize, hi: bool, v: u16) {
        let c = &mut self.ch[ch & 3];
        c.lc = if hi {
            (c.lc & 0xFFFF) | (u32::from(v & 0x1F) << 16)
        } else {
            (c.lc & 0x1F_0000) | u32::from(v & 0xFFFE)
        };
    }

    pub fn write_len(&mut self, ch: usize, v: u16) {
        self.ch[ch & 3].len = v;
    }

    pub fn write_per(&mut self, ch: usize, v: u16) {
        self.ch[ch & 3].per = v;
    }

    /// Volume: bits 5-0, and a value of 64 or more is full scale (fact Y5).
    pub fn write_vol(&mut self, ch: usize, v: u16) {
        self.ch[ch & 3].vol = if v & 0x7F >= 64 { 64 } else { (v & 0x3F) as u8 };
    }

    /// `AUDxDAT`: a word for the channel to play, used when no DMA feeds it (fact Y8).
    pub fn write_dat(&mut self, ch: usize, v: u16) {
        let c = &mut self.ch[ch & 3];
        if !c.dma {
            c.buf = Some(v);
        }
    }

    /// The channels whose DMA is on (bit n = channel n, already combined with DMAEN by the caller).
    pub fn set_dma(&mut self, mask: u16) {
        for (n, c) in self.ch.iter_mut().enumerate() {
            let on = mask & (1 << n) != 0;
            if on && !c.dma {
                c.need_reload = true;
                c.want = true;
                c.buf = None;
                c.playing = false;
                c.phase = 0;
            }
            if !on && c.dma {
                c.playing = false;
                c.want = false;
                c.buf = None;
                c.out = 0;
            }
            c.dma = on;
        }
    }

    pub fn set_adkcon(&mut self, v: u16) {
        self.adkcon = v & 0xFF;
    }

    fn attached(&self, n: usize) -> (bool, bool) {
        (self.adkcon & (1 << n) != 0, self.adkcon & (0x10 << n) != 0)
    }

    /// One colour clock at line position `hpos`; `read` returns the chip RAM word at an address.
    pub fn colour_clock(&mut self, hpos: u16, mut read: impl FnMut(u32) -> u16) -> AudioEvents {
        let mut ev = AudioEvents::default();
        for n in 0..4 {
            // DMA slot
            if self.ch[n].dma && self.ch[n].want && hpos == SLOT[n] {
                let c = &mut self.ch[n];
                if c.need_reload {
                    c.ptr = c.lc;
                    c.remaining = if c.len == 0 { 65536 } else { u32::from(c.len) };
                    c.need_reload = false;
                    ev.irq[n] = true;
                }
                c.buf = Some(read(c.ptr));
                c.ptr = (c.ptr + 2) & 0x1F_FFFE;
                c.remaining -= 1;
                if c.remaining == 0 {
                    c.need_reload = true;
                }
                c.want = false;
            }
            // an idle channel (nothing playing, no word waiting) has nothing to advance
            if self.ch[n].playing || self.ch[n].buf.is_some() {
                self.advance(n, &mut ev);
            }
        }
        ev
    }

    fn advance(&mut self, n: usize, ev: &mut AudioEvents) {
        let (att_vol, att_per) = self.attached(n);
        let attached = att_vol || att_per;
        let dma = self.ch[n].dma;
        let c = &mut self.ch[n];
        if !c.playing {
            if let Some(w) = c.buf.take() {
                c.cur = w;
                c.playing = true;
                c.want = dma;
                if !dma {
                    ev.irq[n] = true;
                }
                if attached {
                    self.modulate(n, w);
                } else {
                    let c = &mut self.ch[n];
                    c.out = (w >> 8) as i8;
                    c.phase = 1;
                    c.cnt = period(c.per);
                }
                let c = &mut self.ch[n];
                if attached {
                    c.cnt = period(c.per);
                }
            }
            return;
        }
        c.cnt -= 1;
        if c.cnt > 0 {
            return;
        }
        if attached {
            // one word per period goes to the next channel
            if let Some(w) = c.buf.take() {
                c.want = dma;
                if !dma {
                    ev.irq[n] = true;
                }
                self.modulate(n, w);
            }
            let c = &mut self.ch[n];
            c.cnt = period(c.per);
        } else if c.phase == 1 {
            c.out = c.cur as i8;
            c.phase = 0;
            c.cnt = period(c.per);
        } else if let Some(w) = c.buf.take() {
            c.cur = w;
            c.out = (w >> 8) as i8;
            c.phase = 1;
            c.want = dma;
            if !dma {
                ev.irq[n] = true;
            }
            c.cnt = period(c.per);
        } else {
            // no word ready: keep the last sample and look again next clock
            c.cnt = 1;
            if !dma {
                c.playing = false;
            }
        }
    }

    /// The words of an attached channel become the volume or the period of the channel above it (fact Y7).
    fn modulate(&mut self, n: usize, w: u16) {
        if n >= 3 {
            return;
        }
        let (att_vol, att_per) = self.attached(n);
        let as_period = match (att_vol, att_per) {
            (true, true) => {
                let p = self.ch[n].toggle;
                self.ch[n].toggle = !p;
                p
            }
            (false, true) => true,
            _ => false,
        };
        let target = &mut self.ch[n + 1];
        if as_period {
            target.per = w;
        } else {
            target.vol = if w & 0x7F >= 64 { 64 } else { (w & 0x3F) as u8 };
        }
    }

    /// The output now: (left, right), the sum of two channels each at most 127 * 64 * 2 in magnitude.
    #[must_use]
    #[inline]
    pub fn sample(&self) -> (i32, i32) {
        let plain = |n: usize| i32::from(self.ch[n].out) * i32::from(self.ch[n].vol) * 2;
        // no channel modulates another (ADKCON bits 7-0): the usual case
        if self.adkcon & 0xFF == 0 {
            return (plain(0) + plain(3), plain(1) + plain(2));
        }
        let v = |n: usize| {
            let (a, b) = self.attached(n);
            if a || b || n == 3 && self.adkcon & 0x88 != 0 {
                0
            } else {
                plain(n)
            }
        };
        (v(0) + v(3), v(1) + v(2))
    }
}

fn period(per: u16) -> u32 {
    if per == 0 {
        65536
    } else {
        u32::from(per.max(MIN_PERIOD))
    }
}
