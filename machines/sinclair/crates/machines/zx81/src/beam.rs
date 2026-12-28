//! The picture as the video circuit makes it: from the bytes the CPU fetches while it "runs" the display file, at the place
//! where the television's beam is at that moment.
//!
//! Facts D1-D10 in `machines/sinclair/docs/zx81-display.md`.

use crate::Model;
use crate::bus::Zx81Bus;

/// T-states in a television line.
pub(crate) const LINE: u32 = 207;
/// The line's sync pulse; the CPU waits for its end before it takes an NMI (D6).
pub(crate) const RETRACE: u32 = 16;
/// Lines kept for one picture: a set without a vertical sync starts over after these.
const LINES: usize = 340;
/// Pixels of a line, two a T-state.
const DOTS: usize = LINE as usize * 2;
const WORDS: usize = DOTS.div_ceil(64);
/// A vertical sync shorter than this does not move the picture (D8): the ROM's takes 1235 T-states, a tape pulse 490.
const SHORTEST_SYNC: u32 = 3 * LINE;

/// One bit a dot, 1 for black.
pub(crate) type Picture = Vec<[u64; WORDS]>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Beam {
    /// T-states since the line began: the ULA's horizontal counter.
    clock: u32,
    line: usize,
    /// Which of a character's eight rows the ULA adds to the pattern's address.
    row: u8,
    /// The vertical sync is on, and for how long.
    sync: Option<u32>,
    drawing: Picture,
    shown: Picture,
}

impl Default for Beam {
    fn default() -> Self {
        Self {
            clock: 0,
            line: 0,
            row: 0,
            sync: None,
            drawing: vec![[0; WORDS]; LINES],
            shown: vec![[0; WORDS]; LINES],
        }
    }
}

impl Beam {
    pub(crate) fn clock(&self) -> u32 {
        self.clock
    }

    /// A state from a file: the sizes are the program's to check.
    pub(crate) fn is_valid(&self) -> bool {
        self.clock < LINE
            && self.line < LINES
            && self.row < 8
            && self.drawing.len() == LINES
            && self.shown.len() == LINES
    }

    /// Eight dots, the leftmost in bit 7, `at` T-states after the line's start.
    fn draw(&mut self, at: u32, dots: u8) {
        let line = &mut self.drawing[self.line];
        for i in (0..8).filter(|i| dots >> (7 - i) & 1 == 1) {
            let x = at as usize * 2 + i;
            if x < DOTS {
                line[x / 64] |= 1 << (x % 64);
            }
        }
    }

    /// The CPU fetched the character `code` with `ir` on the refresh address at the present clock.
    pub(crate) fn character(&mut self, bus: &Zx81Bus, code: u8, ir: u16) {
        // The ULA puts its own address on the ROM's lines only; RAM sees the CPU's (D3, D4).
        let address = if ir & 0x4000 == 0 {
            ir & 0xFE00 | u16::from(code & 0x3F) << 3 | u16::from(self.row)
        } else {
            ir
        };
        let pattern = bus.peek(address);
        self.draw(
            self.clock,
            if code & 0x80 == 0 { pattern } else { !pattern },
        );
    }

    /// The end of a line.
    fn next_line(&mut self) {
        if self.sync.is_none() {
            self.row = (self.row + 1) & 7;
        }
        self.line += 1;
        if self.line == LINES {
            self.finish(0);
        }
    }

    /// The set begins a new picture at `line`.
    fn finish(&mut self, line: usize) {
        std::mem::swap(&mut self.drawing, &mut self.shown);
        self.drawing.fill([0; WORDS]);
        self.line = line;
    }

    /// Time passes; true when a line ended, which is when the NMI generator gives its pulse.
    pub(crate) fn tick(&mut self, tstates: u32) -> bool {
        let from = self.clock;
        self.clock += tstates;
        if let Some(time) = &mut self.sync {
            *time += tstates;
            // The sync level is blacker than black.
            for at in (from..self.clock.min(LINE)).step_by(4) {
                self.draw(at, 0xFF);
            }
        }
        let ended = self.clock >= LINE;
        while self.clock >= LINE {
            self.clock -= LINE;
            self.next_line();
        }
        ended
    }

    /// An accepted interrupt starts a line, wherever the counter was (D5).
    pub(crate) fn interrupt(&mut self) {
        if self.clock > LINE / 2 {
            self.next_line();
        }
        self.clock = 0;
    }

    pub(crate) fn sync_on(&mut self) {
        self.row = 0;
        self.sync.get_or_insert(0);
    }

    pub(crate) fn sync_off(&mut self) {
        if let Some(time) = self.sync.take()
            && time >= SHORTEST_SYNC
        {
            self.finish((time / LINE) as usize % LINES);
        }
    }

    /// The last whole picture, `border` dots wider than the ROM's 256 x 192 on every side, as RGB. Where the ROMs
    /// put it, in dots from the start of a line and lines from the start of the vertical sync, was measured here (D9).
    pub(crate) fn render(&self, model: Model, is_50hz: bool, border: usize) -> (u32, u32, Vec<u8>) {
        let (first_dot, first_line) = match (model, is_50hz) {
            (Model::Zx81, true) => (142, 61),
            (Model::Zx81, false) => (142, 37),
            (Model::Zx80, true) => (142, 62),
            (Model::Zx80, false) => (142, 38),
        };
        let (width, height) = (256 + 2 * border, 192 + 2 * border);
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            let line = (first_line + y)
                .checked_sub(border)
                .and_then(|line| self.shown.get(line));
            for x in 0..width {
                let black = line.is_some_and(|line| {
                    (first_dot + x)
                        .checked_sub(border)
                        .is_some_and(|x| x < DOTS && line[x / 64] >> (x % 64) & 1 == 1)
                });
                rgb.extend([if black { 0 } else { 255 }; 3]);
            }
        }
        (width as u32, height as u32, rgb)
    }
}
