//! The recorder: it plays a `.cas` image as the signal the BIOS listens to, while the motor relay is closed (facts TP1-TP5).

use std::sync::Arc;

use msx_cas::Pulse;
use serde::{Deserialize, Serialize};

#[derive(Clone)]
pub struct Tape {
    pulses: Arc<Vec<Pulse>>,
    /// The image's CRC: a saved position belongs to one tape.
    pub crc: u32,
    pub position: Position,
    /// 1, or 2: 2400 baud, the other rate the BIOS reads.
    speed: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    index: usize,
    left: u32,
    pub level: bool,
}

impl Tape {
    pub fn new(image: &[u8], speed: u32) -> Result<Self, String> {
        if !(1..=2).contains(&speed) {
            return Err(format!(
                "the MSX reads its tapes at speed 1 or 2, not {speed}"
            ));
        }
        Ok(Self {
            speed,
            pulses: Arc::new(msx_cas::pulses(image)?),
            crc: crc32fast::hash(image),
            position: Position::default(),
        })
    }

    pub fn speed(&self) -> u32 {
        self.speed
    }

    pub fn len(&self) -> usize {
        self.pulses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pulses.is_empty()
    }

    pub fn at(&self) -> usize {
        self.position.index
    }

    pub fn finished(&self) -> bool {
        self.position.index >= self.pulses.len()
    }

    /// The tape runs for `clocks` clocks of a CPU at `clock_hz`.
    pub fn run(&mut self, clocks: u32, clock_hz: u32) {
        let p = &mut self.position;
        let mut clocks = clocks * self.speed;
        while clocks >= p.left {
            clocks -= p.left;
            let Some(pulse) = self.pulses.get(p.index) else {
                p.left = 0;
                return;
            };
            p.index += 1;
            p.left = match pulse {
                Pulse::Short => clock_hz / 4800,
                Pulse::Long => clock_hz / 2400,
                Pulse::Silence => clock_hz / 4,
            };
            p.level = *pulse != Pulse::Silence && !p.level;
        }
        p.left -= clocks;
    }

    /// A position from a state file: past the end is the end.
    pub fn check(&self, position: &Position, clock_hz: u32) -> bool {
        position.index <= self.pulses.len() && position.left <= clock_hz
    }
}
