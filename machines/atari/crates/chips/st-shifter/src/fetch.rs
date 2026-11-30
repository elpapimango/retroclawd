//! Which lines of a frame the Shifter fetches picture data for, and how much it fetches on each: the top and bottom border,
//! and the left and right border of a line. Every rule here is an observation of Hatari 2.6.1 made with the border sweeps
//! P09, P10 and P12 (`docs/hardware-facts.md`, "Timing (Phase 3)"), in the time base of this emulator: the clocks are those
//! at which the Shifter saw the register write.
//!
//! - **Top and bottom.** At the start of every line the sync mode decides: the picture starts at line 34 when it says 60 Hz
//!   and at line 63 when it says 50 Hz, and ends (after 200 lines in a normal frame) at line 234 or 263. A line that starts
//!   with the other frequency misses the start (no picture at all in that frame) or the end (the picture goes on).
//! - **Right.** A line fetches 44 bytes more, to the right of the picture, when the resolution is high at clock 370 and
//!   low again by clock 390, or when the sync mode is 50 Hz at clock 370, 60 Hz at 372 and 50 Hz again at 380.
//! - **60 Hz start and end.** The fetch starts at clock 60, or 4 clocks earlier when the line began at 60 Hz and the sync
//!   mode still says 60 Hz at 56 (one word more), and ends at 380, or at 370 when it says 60 Hz there and the right border
//!   stayed shut (one word less).
//! - **Left.** A line fetches 26 bytes more, before the picture, when it begins in high resolution (the register was
//!   switched before the end of the line before) and goes back to low within 16 clocks.
//!
//! A line is drawn in one resolution: the register's value about 464 clocks into it (`Shifter::line_resolution`, probes P35
//! and P45); Hatari draws no part of a line in another resolution.
//!
//! What is not modelled: a switch to high resolution inside the picture, which Hatari answers by cutting the line short
//! (probe P09, frames 16 to 18), and a line lost altogether (P09 frames 91 to 104, P10 frames 119 and 120 in some of Hatari's
//! runs; the others fetch the line normally, as here).

use serde::{Deserialize, Serialize};

use crate::{SyncRegister, SyncWrite};

/// Bytes a normal picture line holds (320 low resolution pixels in four planes).
pub const LINE_BYTES: u32 = 160;
/// Extra bytes fetched on the left of a line whose left border opened, and on the right of one whose right border opened.
pub const LEFT_BYTES: u32 = 26;
pub const RIGHT_BYTES: u32 = 44;

/// The first picture line of a 50 Hz and of a 60 Hz frame, and the line after the last.
pub const START_50: u16 = 63;
pub const START_60: u16 = 34;
pub const END_50: u16 = 263;
pub const END_60: u16 = 234;
/// [O] A line that starts at 60 Hz on line 258 ends the picture, where a 60 Hz frame's vertical blank begins (Hatari 2.6.1,
/// probe P12: 60 Hz written on line 257 and 50 Hz on the next ends the picture 5 lines early in all 30 runs; other lines
/// past 234 do not).
pub const VBLANK_60: u16 = 258;

/// The monochrome monitor: the first picture line of its 501-line frame, the picture's lines and the bytes of a line
/// (640 pixels in one plane). It has no borders to open and no 50/60 Hz choice.
pub const MONO_START: u16 = 34;
pub const MONO_LINES: u16 = 400;
pub const MONO_LINE_BYTES: u32 = 80;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;
/// The fetch began 4 clocks early, at the 60 Hz start: one word more.
const EARLY_START: u8 = 4;
/// The fetch ended 4 clocks early, at the 60 Hz end: one word less.
const EARLY_END: u8 = 8;

/// Clocks the right-border rules look at (see the module comment).
const RIGHT_RES_CHECK: u32 = 370;
const RIGHT_RES_LOW_BY: u32 = 390;
const RIGHT_SYNC_BEFORE: u32 = 370;
const RIGHT_SYNC_DURING: u32 = 372;
const RIGHT_SYNC_AFTER: u32 = 380;
/// The left border needs the resolution back to low within this many clocks of the line's start.
const LEFT_LOW_BY: u32 = 16;
/// [O] A colour line's fetch starts at clock 60 in 50 Hz and 4 clocks earlier, at 56, when the sync mode says 60 Hz
/// then; it ends at 380 in 50 Hz and at 376 when the sync mode says 60 Hz then (Hatari 2.6.1, probe P12: 60 Hz written
/// early on line 33 and 50 Hz early on line 34 gives one word more by line 300, 60 Hz early on line 233 or 257 one word
/// less, in all 30 runs). A line that is 60 Hz throughout fetches its 80 words 4 clocks earlier.
pub const START_CHECK_60: u32 = 56;
pub const END_CHECK_60: u32 = 370;

/// The picture window of a frame and the borders of each line of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetch {
    started: bool,
    ended: bool,
    first: u16,
    last: u16,
    /// Flags of the picture lines, in order from the first one: `LEFT`, `RIGHT`.
    lines: Vec<u8>,
    /// A monochrome monitor (set once at power-on from the configuration, not part of a state).
    #[serde(skip)]
    mono: bool,
}

/// The value of a register at `clock` of a line that began with `start`, after the writes of the line (`SyncRegister`
/// `reg`) made at or before that clock.
fn value_at<'a>(
    writes: impl Iterator<Item = &'a SyncWrite>,
    reg: SyncRegister,
    start: u8,
    line: u16,
    clock: u32,
) -> u8 {
    let mut v = start;
    for w in writes {
        if w.line == line && w.register == reg && w.cycle <= clock {
            v = w.value;
        }
    }
    v
}

impl Fetch {
    /// A new frame: nothing has started.
    pub fn reset(&mut self) {
        *self = Self {
            mono: self.mono,
            ..Self::default()
        };
    }

    /// The monitor is monochrome: the picture is a fixed window of 400 lines of 80 bytes.
    pub fn set_mono(&mut self, mono: bool) {
        self.mono = mono;
    }

    /// Bytes of a picture line without borders.
    pub fn line_bytes(&self) -> u32 {
        if self.mono {
            MONO_LINE_BYTES
        } else {
            LINE_BYTES
        }
    }

    /// Whether picture data is being fetched on `line`.
    pub fn fetching(&self, line: u16) -> bool {
        self.started && line >= self.first && (!self.ended || line < self.last)
    }

    /// Whether `line` is one where the picture of a frame that missed its start would be (`frame_50hz`: a 50 Hz frame). [O]
    /// Hatari 2.6.1 moves the video address counter within each such line as if it fetched it, from the base each time
    /// (probe P12 frame 53: base + 58 to 62 at the read on line 120, a normal frame's offset in the line; the base at line 300).
    pub fn missed_picture_line(&self, line: u16, frame_50hz: bool) -> bool {
        let (start, end) = if frame_50hz {
            (START_50, END_50)
        } else {
            (START_60, END_60)
        };
        !self.mono && !self.started && (start..end).contains(&line)
    }

    /// The frame's first picture line, once it has begun.
    pub fn first_line(&self) -> Option<u16> {
        self.started.then_some(self.first)
    }

    /// The vertical rules at the start of `line`, with the sync mode in force then (`hz60`).
    pub fn start_line(&mut self, line: u16, hz60: bool) {
        if self.mono {
            if line == MONO_START && !self.started {
                self.started = true;
                self.first = line;
            } else if self.started && !self.ended && line == MONO_START + MONO_LINES {
                self.ended = true;
                self.last = line;
            }
            return;
        }
        if !self.started && !self.ended {
            if line == if hz60 { START_60 } else { START_50 } {
                self.started = true;
                self.first = line;
            }
        } else if self.started
            && !self.ended
            && (line == if hz60 { END_60 } else { END_50 } || (hz60 && line == VBLANK_60))
        {
            self.ended = true;
            self.last = line;
        }
    }

    /// The horizontal rules for `line`, which has just ended: `res_start` and `sync_start` are the registers as the line
    /// began, `log` the writes of the frame. The line must be a picture line.
    pub fn end_line<'a>(
        &mut self,
        line: u16,
        res_start: u8,
        sync_start: u8,
        log: impl Iterator<Item = &'a SyncWrite> + Clone,
    ) {
        if !self.fetching(line) {
            return;
        }
        let index = (line - self.first) as usize;
        if self.lines.len() > index {
            return;
        }
        self.lines.resize(index + 1, 0);
        self.lines[index] = if self.mono {
            0
        } else {
            Self::flags(line, res_start, sync_start, log)
        };
    }

    /// The borders (`LEFT`, `RIGHT`) a line opens with the register writes made on it so far.
    pub fn flags<'a>(
        line: u16,
        res_start: u8,
        sync_start: u8,
        log: impl Iterator<Item = &'a SyncWrite> + Clone,
    ) -> u8 {
        let res = |clock| {
            value_at(
                log.clone(),
                SyncRegister::Resolution,
                res_start,
                line,
                clock,
            )
        };
        let sync = |clock| value_at(log.clone(), SyncRegister::Sync, sync_start, line, clock);
        let mut flags = 0;
        // Left: the line began in high resolution and low is back within a few clocks.
        if res_start == 2 && res(LEFT_LOW_BY) != 2 {
            flags |= LEFT;
        }
        // Right: high resolution at 370 and low by 390, or the 50, 60, 50 Hz sequence.
        let right_res = res(RIGHT_RES_CHECK) == 2 && res(RIGHT_RES_LOW_BY) != 2;
        let right_sync = sync(RIGHT_SYNC_BEFORE) == 2
            && sync(RIGHT_SYNC_DURING) == 0
            && sync(RIGHT_SYNC_AFTER) == 2;
        if right_res || right_sync {
            flags |= RIGHT;
        }
        // [O] Only a line that began at 60 Hz starts early: one that began at 50 Hz and has 60 Hz only for a moment around
        // the start check starts at 60 (Hatari 2.6.1, P10 frames 119 and 120: 60 Hz from clock 52 to 60 of a 50 Hz line,
        // never a word more in 30 runs, the line lost in some).
        if flags & LEFT == 0 && sync_start & 2 == 0 && sync(START_CHECK_60) & 2 == 0 {
            flags |= EARLY_START;
        }
        if flags & RIGHT == 0 && sync(END_CHECK_60) & 2 == 0 {
            flags |= EARLY_END;
        }
        flags
    }

    /// Whether a line with `flags` started and ended its fetch at the 60 Hz points.
    pub fn edges(flags: u8) -> (bool, bool) {
        (flags & EARLY_START != 0, flags & EARLY_END != 0)
    }

    /// `flags` as (left, right).
    pub fn split(flags: u8) -> (bool, bool) {
        (flags & LEFT != 0, flags & RIGHT != 0)
    }

    /// Whether `line`'s left and right border opened.
    pub fn borders(&self, line: u16) -> (bool, bool) {
        if !self.started || line < self.first {
            return (false, false);
        }
        let f = self
            .lines
            .get((line - self.first) as usize)
            .copied()
            .unwrap_or(0);
        (f & LEFT != 0, f & RIGHT != 0)
    }

    /// The picture lines before `line` (empty before the picture starts).
    pub fn lines_before(&self, line: u16) -> std::ops::Range<u16> {
        if !self.started || line <= self.first {
            return 0..0;
        }
        let end = if self.ended {
            self.last.min(line)
        } else {
            line
        };
        self.first..end
    }

    /// The bytes fetched on the picture lines before `line` (zero before the picture starts).
    pub fn bytes_before(&self, line: u16) -> u32 {
        if !self.started || line <= self.first {
            return 0;
        }
        let end = if self.ended {
            self.last.min(line)
        } else {
            line
        };
        (self.first..end)
            .map(|l| {
                let (left, right) = self.borders(l);
                let f = self
                    .lines
                    .get((l - self.first) as usize)
                    .copied()
                    .unwrap_or(0);
                let (early_start, early_end) = Self::edges(f);
                self.line_bytes()
                    + if left { LEFT_BYTES } else { 0 }
                    + if right { RIGHT_BYTES } else { 0 }
                    + if early_start { 2 } else { 0 }
                    - if early_end { 2 } else { 0 }
            })
            .sum()
    }
}
