//! The ZX Printer: a stylus on a belt burns dots into metallised paper, 256 to a line.
//!
//! Facts Z1-Z4 in `machines/sinclair/docs/expansions.md`. The paper is a picture, one byte a dot.

use super::Expansion;
use crate::save_state::Parts;

pub const WIDTH: usize = 256;
/// The belt's way from one line's first dot to the next line's.
const LINE_DOTS: usize = 384;
/// T-states for a dot at full speed (Z4); the slow speed takes twice as long.
const DOT: u32 = 250;
/// About 20 metres of paper.
const MOST_LINES: usize = 40_000;

const POWER: u8 = 0x80;
const STOP: u8 = 0x04;
const SLOW: u8 = 0x02;

pub(crate) struct Printer {
    control: u8,
    dot: usize,
    into: u32,
    /// The encoder disc's pulse and the start-of-line pulse, held until the next write.
    ready: bool,
    line: bool,
    paper: Vec<u8>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    control: u8,
    dot: usize,
    into: u32,
    ready: bool,
    line: bool,
    paper: Vec<u8>,
}

impl Printer {
    pub(crate) fn new() -> Self {
        Self {
            control: STOP,
            dot: WIDTH,
            into: 0,
            ready: false,
            line: false,
            paper: Vec::new(),
        }
    }
}

impl Expansion for Printer {
    fn name(&self) -> &'static str {
        "zx_printer"
    }

    fn reset(&mut self) {
        self.control = STOP;
        self.ready = false;
        self.line = false;
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        (port as u8 == 0xFB).then(|| 0x3E | u8::from(self.line) << 7 | u8::from(self.ready))
    }

    fn io_write(&mut self, port: u16, value: u8) {
        if port as u8 == 0xFB {
            self.control = value;
            self.ready = false;
            self.line = false;
        }
    }

    fn tick(&mut self, tstates: u32) {
        if self.control & STOP != 0 {
            return;
        }
        let dot = if self.control & SLOW != 0 {
            DOT * 2
        } else {
            DOT
        };
        self.into += tstates;
        while self.into >= dot {
            self.into -= dot;
            if self.dot < WIDTH
                && self.control & POWER != 0
                && let Some(burnt) = self
                    .paper
                    .len()
                    .checked_sub(WIDTH)
                    .and_then(|line| self.paper.get_mut(line + self.dot))
            {
                *burnt = 1;
            }
            self.dot += 1;
            if self.dot == LINE_DOTS {
                self.dot = 0;
                self.line = true;
                if self.paper.len() < MOST_LINES * WIDTH {
                    self.paper.resize(self.paper.len() + WIDTH, 0);
                }
            }
            self.ready |= self.dot < WIDTH;
        }
    }

    fn paper(&self) -> Option<&[u8]> {
        Some(&self.paper)
    }

    fn save(&self, parts: &mut Parts) {
        parts.put(
            self.name(),
            &State {
                control: self.control,
                dot: self.dot,
                into: self.into,
                ready: self.ready,
                line: self.line,
                paper: self.paper.clone(),
            },
        );
    }

    fn restore(&mut self, parts: &Parts) -> Result<(), String> {
        let Some(s) = parts.get::<State>(self.name())? else {
            self.reset();
            return Ok(());
        };
        if s.dot >= LINE_DOTS || s.into >= DOT * 2 || s.paper.len() % WIDTH != 0 {
            return Err("the state holds an impossible ZX Printer".to_string());
        }
        self.control = s.control;
        self.dot = s.dot;
        self.into = s.into;
        self.ready = s.ready;
        self.line = s.line;
        self.paper = s.paper;
        Ok(())
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        vec![(
            "zx-printer",
            vec![
                ("control", self.control.into()),
                ("dot", self.dot as u64),
                ("ready", self.ready.into()),
                ("line_start", self.line.into()),
                ("lines_printed", (self.paper.len() / WIDTH) as u64),
            ],
            Vec::new(),
        )]
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        (port as u8 == 0xFB).then_some(crate::bus::LOG_PRINTER)
    }
}
