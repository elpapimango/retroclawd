//! Paula's disk DMA, DSKBYTR and the sync word (facts F4-F7, F13).

use crate::drive::{Drives, Tick};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Active {
    write: bool,
    /// Words still to transfer.
    remaining: u32,
    /// Waiting for the sync word before the first transfer (fact F5).
    sync_wait: bool,
    /// A zero-length transfer: it ends after one word time with nothing moved (fact F4).
    empty: bool,
}

/// The interrupts a colour clock of disk activity raises.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskEvents {
    pub blk: bool,
    pub syn: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiskDma {
    ptr: u32,
    cur: u32,
    dsksync: u16,
    /// The first of two DSKLEN writes with bit 15 set has been seen (fact F4).
    armed: bool,
    len: u32,
    write: bool,
    active: Option<Active>,
    byte: u8,
    ready: bool,
    wordeq: bool,
}

impl Default for DiskDma {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskDma {
    /// Refuses a restored state whose transfer counters cannot have come from this machine (DSKLEN holds 14 bits of length).
    ///
    /// # Errors
    /// A message naming the field.
    pub fn validate(&self) -> Result<(), String> {
        if self.len > 0x3FFF {
            return Err("the disk DMA length is out of range".into());
        }
        if let Some(a) = &self.active
            && (a.remaining > self.len
                || (a.empty != (self.len == 0))
                || (!a.empty && a.remaining == 0))
        {
            return Err("the disk DMA transfer counters are inconsistent".into());
        }
        Ok(())
    }

    #[must_use]
    pub fn new() -> Self {
        Self {
            ptr: 0,
            cur: 0,
            dsksync: 0,
            armed: false,
            len: 0,
            write: false,
            active: None,
            byte: 0,
            ready: false,
            wordeq: false,
        }
    }

    pub fn write_ptr(&mut self, hi: bool, v: u16) {
        if hi {
            self.ptr = self.ptr & 0xFFFF | u32::from(v & 0x1F) << 16;
        } else {
            self.ptr = self.ptr & 0xFFFF_0000 | u32::from(v & 0xFFFE);
        }
    }

    pub fn write_dsksync(&mut self, v: u16) {
        self.dsksync = v;
    }

    /// DSKLEN: two writes in a row with bit 15 set start the DMA; a write with bit 15 clear stops it (fact F4).
    pub fn write_len(&mut self, v: u16) {
        if v & 0x8000 == 0 {
            self.armed = false;
            self.active = None;
            return;
        }
        if !self.armed {
            self.armed = true;
            return;
        }
        self.armed = false;
        self.len = u32::from(v & 0x3FFF);
        self.write = v & 0x4000 != 0;
        self.cur = self.ptr;
        self.active = Some(Active {
            write: self.write,
            remaining: self.len,
            sync_wait: false,
            empty: self.len == 0,
        });
    }

    /// Whether the DMA has been started and not finished.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// DSKBYTR: bit 15 a byte is ready (cleared by this read), 14 DMA on, 13 a write, 12 the word equals the sync word, 7-0 the byte (fact F7).
    pub fn read_dskbytr(&mut self, dma_enabled: bool) -> u16 {
        let on = self.active.is_some() && dma_enabled;
        let v = u16::from(self.ready) << 15
            | u16::from(on) << 14
            | u16::from(on && self.write) << 13
            | u16::from(self.wordeq) << 12
            | u16::from(self.byte);
        self.ready = false;
        v
    }

    /// Fast mode (fact Z1): the whole transfer happens at the word passing the head now. A read with WORDSYNC set looks for the sync word
    /// in the track from here; when the track has none it carries on at the disk's own rate.
    fn run_to_end(
        &mut self,
        pos: u16,
        wordsync: bool,
        chip: &mut [u8],
        drives: &mut Drives,
        mut ev: DiskEvents,
    ) -> DiskEvents {
        let mask = chip.len() as u32 - 1;
        let Some(a) = self.active else { return ev };
        let mut at = pos;
        if !a.write && wordsync {
            let found = (0..crate::adf::TRACK_WORDS as u16).find(|k| {
                drives.track_word((pos + k) % crate::adf::TRACK_WORDS as u16) == self.dsksync
            });
            let Some(k) = found else { return ev };
            at = (pos + k + 1) % crate::adf::TRACK_WORDS as u16;
        }
        for _ in 0..a.remaining.min(0x3FFF) {
            let i = (self.cur & mask & !1) as usize;
            if a.write {
                let w = u16::from(chip[i]) << 8 | u16::from(chip[i + 1]);
                drives.write_word(at, w);
            } else {
                let w = drives.track_word(at);
                chip[i] = (w >> 8) as u8;
                chip[i + 1] = w as u8;
            }
            self.cur = self.cur.wrapping_add(2);
            at = (at + 1) % crate::adf::TRACK_WORDS as u16;
        }
        self.active = None;
        ev.blk = true;
        if a.write {
            drives.commit_write();
        }
        ev
    }

    /// One colour clock. `dma_enabled` = DMAEN and DSKEN, `wordsync` = ADKCON bit 10.
    /// Where the next DMA word goes: it moves when the disk used the chip bus.
    pub(crate) fn pointer(&self) -> u32 {
        self.ptr
    }

    pub fn tick(
        &mut self,
        t: &Tick,
        dma_enabled: bool,
        wordsync: bool,
        chip: &mut [u8],
        drives: &mut Drives,
        fast: bool,
    ) -> DiskEvents {
        let mut ev = DiskEvents::default();
        if let Some(b) = t.byte {
            self.byte = b;
            self.ready = true;
        }
        let Some((pos, word)) = t.word else {
            return ev;
        };
        self.wordeq = word == self.dsksync;
        if wordsync && self.wordeq {
            ev.syn = true;
        }
        let mask = chip.len() as u32 - 1;
        let Some(a) = self.active.as_mut() else {
            return ev;
        };
        if !dma_enabled {
            return ev;
        }
        if a.empty {
            self.active = None;
            ev.blk = true;
            return ev;
        }
        if fast && !a.empty {
            return self.run_to_end(pos, wordsync, chip, drives, ev);
        }
        if a.write {
            let i = (self.cur & mask & !1) as usize;
            let w = u16::from(chip[i]) << 8 | u16::from(chip[i + 1]);
            drives.write_word(pos, w);
        } else {
            // The first transfer waits for the sync word with WORDSYNC set; the sync word itself is not transferred (fact F5).
            if wordsync && !a.sync_wait && a.remaining == self.len {
                if self.wordeq {
                    a.sync_wait = true;
                }
                return ev;
            }
            let i = (self.cur & mask & !1) as usize;
            chip[i] = (word >> 8) as u8;
            chip[i + 1] = word as u8;
        }
        self.cur = self.cur.wrapping_add(2);
        a.remaining -= 1;
        if a.remaining == 0 {
            let write = a.write;
            self.active = None;
            ev.blk = true;
            if write {
                drives.commit_write();
            }
        }
        ev
    }
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    #[test]
    fn inconsistent_transfer_counters_are_refused() {
        let mut d = DiskDma::new();
        assert!(d.validate().is_ok());
        d.len = 0x4000;
        assert!(d.validate().is_err());
        d.len = 10;
        d.active = Some(Active {
            write: false,
            remaining: 11,
            sync_wait: false,
            empty: false,
        });
        assert!(d.validate().is_err());
        d.active = Some(Active {
            write: false,
            remaining: 10,
            sync_wait: false,
            empty: false,
        });
        assert!(d.validate().is_ok());
    }
}
