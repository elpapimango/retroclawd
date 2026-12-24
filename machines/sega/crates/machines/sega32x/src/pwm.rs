//! The pulse width sound of the 32X (facts X40-X46): two channels of pulses as long as the program says, one a cycle, each fed
//! from a queue of three. Times are SH-2 clocks.

use genesis::SAMPLE_MASTER_CLOCKS;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// SH-2 clocks of one output sample: a whole number, 432.
const SAMPLE_CLOCKS: u64 = SAMPLE_MASTER_CLOCKS * 3 / 7;
/// Samples kept when nobody takes them (half a second).
const MAX_QUEUE: usize = 26_700;
/// The full swing of a pulse against that of the console's own sound.
const LEVEL: f32 = 0.5;
/// How much of the steady part stays after one sample: the corner is near 10 Hz.
const COUPLING: f32 = 0.9988;

const FULL: u16 = 0x8000;
const EMPTY: u16 = 0x4000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pwm {
    control: u16,
    cycle: u16,
    fifo: [VecDeque<u16>; 2],
    /// The pulse of the current cycle.
    width: [u16; 2],
    /// Cycles to the next timer interrupt.
    timer: u8,
    /// The clock at which the next cycle begins; none while both channels are off.
    next: Option<u64>,
    /// The level now, what it has added up to in the sample so far, and up to which clock.
    level: [f32; 2],
    sum: [f32; 2],
    done: u64,
    out: VecDeque<[f32; 2]>,
    /// The output without its steady part: the last level and the last output.
    coupling: [[f32; 2]; 2],
}

impl Default for Pwm {
    fn default() -> Self {
        Self::new()
    }
}

impl Pwm {
    pub fn new() -> Self {
        Self {
            control: 0,
            cycle: 0,
            fifo: Default::default(),
            width: [0; 2],
            timer: 0,
            next: None,
            level: [0.0; 2],
            sum: [0.0; 2],
            done: 0,
            out: VecDeque::new(),
            coupling: [[0.0; 2]; 2],
        }
    }

    pub fn is_consistent(&self) -> bool {
        self.fifo.iter().all(|f| f.len() <= 3)
            && self.out.len() <= MAX_QUEUE
            && self
                .level
                .iter()
                .chain(&self.sum)
                .chain(self.coupling.iter().flatten())
                .all(|v| v.is_finite())
    }

    fn on(&self) -> bool {
        // a cycle of 1 leaves no length to count (fact X42)
        self.control & 0x0F != 0 && self.cycle != 1
    }

    /// Clocks from one pulse to the next (fact X42).
    fn period(&self) -> u64 {
        u64::from(self.cycle.wrapping_sub(1) & 0xFFF).max(1)
    }

    /// Cycles between two timer interrupts: 0 stands for 16.
    fn interval(&self) -> u8 {
        match (self.control >> 8 & 15) as u8 {
            0 => 16,
            n => n,
        }
    }

    /// Whether the timer also asks for a DMA transfer (channel 1).
    pub fn asks_for_dma(&self) -> bool {
        self.control & 0x80 != 0
    }

    pub fn next_event(&self) -> Option<u64> {
        self.next
    }

    /// A register by its offset from the control register.
    pub fn read(&self, offset: u32) -> u16 {
        let state = |n: usize| match self.fifo[n].len() {
            0 => EMPTY,
            3 => FULL,
            _ => 0,
        };
        match offset & !1 {
            0x0 => self.control,
            0x2 => self.cycle,
            0x4 => state(0),
            0x6 => state(1),
            // the mono register shows what both queues are
            0x8 => state(0) & state(1),
            _ => 0,
        }
    }

    /// Writes the bits of `mask`; `sh2` for the processors that may change the timer (fact X41).
    pub fn write(&mut self, offset: u32, value: u16, mask: u16, sh2: bool, now: u64) {
        let put = |old: u16, keep: u16| old & !(mask & keep) | value & mask & keep;
        match offset & !1 {
            0x0 => {
                self.control = put(self.control, if sh2 { 0x0F8F } else { 0x000F });
                self.start(now);
                self.set_level(now);
            }
            0x2 => {
                self.cycle = put(self.cycle, 0xFFF);
                self.start(now);
            }
            0x4 => self.push(0, value),
            0x6 => self.push(1, value),
            0x8 => {
                self.push(0, value);
                self.push(1, value);
            }
            _ => {}
        }
    }

    /// The counter starts and stops with the channels.
    fn start(&mut self, now: u64) {
        if !self.on() {
            self.next = None;
        } else if self.next.is_none() {
            self.timer = self.interval();
            self.next = Some(now + self.period());
        }
    }

    /// A full queue loses its oldest value (fact X43).
    fn push(&mut self, n: usize, value: u16) {
        if self.fifo[n].len() == 3 {
            self.fifo[n].pop_front();
        }
        self.fifo[n].push_back(value & 0xFFF);
    }

    /// The next cycle begins. Returns whether the timer has run out.
    pub fn cycle_starts(&mut self, now: u64) -> bool {
        for (w, f) in self.width.iter_mut().zip(&mut self.fifo) {
            // an empty queue repeats the last pulse
            *w = f.pop_front().unwrap_or(*w);
        }
        self.set_level(now);
        self.next = self.on().then(|| now + self.period());
        self.timer = self.timer.saturating_sub(1);
        if self.timer == 0 {
            self.timer = self.interval();
            return true;
        }
        false
    }

    fn set_level(&mut self, now: u64) {
        self.run_to(now);
        let period = self.period() as f32;
        let of = |n: usize| {
            let w = f32::from(self.width[n]).min(period);
            LEVEL * 2.0 * w / period
        };
        // bits 1-0: the left output, 01 its own channel, 10 the other; bits 3-2 the right one
        let pick = |bits: u16, own: usize| match bits & 3 {
            1 => of(own),
            2 => of(own ^ 1),
            _ => 0.0,
        };
        self.level = [pick(self.control, 0), pick(self.control >> 2, 1)];
    }

    /// Adds the level up to `now` to the samples it covers.
    pub fn run_to(&mut self, now: u64) {
        while self.done < now {
            let end = (self.done / SAMPLE_CLOCKS + 1) * SAMPLE_CLOCKS;
            let until = end.min(now);
            let n = (until - self.done) as f32;
            for (s, l) in self.sum.iter_mut().zip(self.level) {
                *s += l * n;
            }
            self.done = until;
            if until == end {
                self.out
                    .push_back(self.sum.map(|s| s / SAMPLE_CLOCKS as f32));
                self.sum = [0.0; 2];
                if self.out.len() > MAX_QUEUE {
                    self.out.pop_front();
                }
            }
        }
    }

    /// Adds the sound to the console's samples.
    pub fn mix(&mut self, out: &mut [f32]) {
        for pair in out.as_chunks_mut::<2>().0 {
            let Some(level) = self.out.pop_front() else {
                break;
            };
            for ((out, x), [last_x, last_y]) in pair.iter_mut().zip(level).zip(&mut self.coupling) {
                *last_y = x - *last_x + COUPLING * *last_y;
                *last_x = x;
                *out += *last_y;
            }
        }
    }

    pub fn fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("control", self.control.into()),
            ("cycle", self.cycle.into()),
            ("left", self.width[0].into()),
            ("right", self.width[1].into()),
            ("left_queue", self.fifo[0].len() as u64),
            ("right_queue", self.fifo[1].len() as u64),
            ("timer", self.timer.into()),
        ]
    }
}
