//! Processors that only wait. Most 32X programs keep one SH-2 in a loop that reads a word until the other one or the 68000
//! changes it. Such a loop comes back to the same state of the processor without having written anything; until something it
//! reads changes, or an interrupt comes, it stays there and need not be run.

use serde::{Deserialize, Serialize};
use sh2::Cpu;

/// Turns of the scheduler in which a loop has to close.
const TURNS: u8 = 32;
/// Places a waiting loop may read.
const PLACES: usize = 6;
/// The place of every register.
const REGISTERS: u32 = 0x4000 >> 4;

/// The place of the whole frame buffer.
const FRAME: u32 = 0x0400_0000 >> 4;

pub fn place(addr: u32) -> u32 {
    match addr {
        0..0x8000 => REGISTERS,
        0x0400_0000..0x0500_0000 => FRAME,
        _ => addr >> 4,
    }
}

/// What a processor did on the bus since `Wait::anchor` was taken.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Seen {
    places: [u32; PLACES],
    count: u8,
    too_many: bool,
    /// The sum of the squares of the bus times.
    squares: u64,
}

impl Seen {
    #[inline]
    pub fn read(&mut self, addr: u32) {
        let p = place(addr);
        let n = usize::from(self.count);
        if self.places[..n].contains(&p) {
            return;
        }
        if n == PLACES {
            self.too_many = true;
            return;
        }
        self.places[n] = p;
        self.count += 1;
    }

    /// It read something that ends by itself: the loop is not one to park.
    pub fn passing(&mut self) {
        self.too_many = true;
    }

    #[inline]
    pub fn bus(&mut self, length: u64) {
        self.squares += length * length;
    }

    fn has(&self, place: u32) -> bool {
        self.places[..usize::from(self.count)].contains(&place)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Anchor {
    t: u64,
    pc: u32,
    changes: u32,
    r: [u32; 16],
    other: [u32; 6],
}

fn others(cpu: &Cpu) -> [u32; 6] {
    [cpu.sr(), cpu.pr, cpu.gbr, cpu.vbr, cpu.mach, cpu.macl]
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Wait {
    anchor: Option<Anchor>,
    turns: u8,
    /// The clocks the loop takes, while the processor is parked in it.
    period: Option<u64>,
    pub seen: Seen,
}

impl Wait {
    pub fn parked(&self) -> bool {
        self.period.is_some()
    }

    /// Looks whether the processor is where it was: called after each of its turns.
    pub fn look(&mut self, cpu: &Cpu) {
        if let Some(a) = &self.anchor
            && a.changes == cpu.changes
            && self.turns < TURNS
        {
            self.turns += 1;
            if a.pc == cpu.pc
                && a.r == cpu.r
                && a.other == others(cpu)
                && cpu.t > a.t
                && !self.seen.too_many
                && cpu.is_quiet()
            {
                self.period = Some(cpu.t - a.t);
            }
            return;
        }
        self.turns = 0;
        self.seen = Seen::default();
        self.anchor = Some(Anchor {
            t: cpu.t,
            pc: cpu.pc,
            changes: cpu.changes,
            r: cpu.r,
            other: others(cpu),
        });
    }

    /// Something changed at `place` at clock `now`: a loop that reads it goes on, with the first turn after that.
    pub fn changed(&mut self, cpu: &mut Cpu, place: u32, now: u64) {
        if self.seen.has(place) {
            self.go_on(cpu, now);
        }
    }

    /// The registers show something else, and the frame buffers may have changed places.
    pub fn registers_changed(&mut self, cpu: &mut Cpu, now: u64) {
        self.changed(cpu, REGISTERS, now);
        self.changed(cpu, FRAME, now);
    }

    fn go_on(&mut self, cpu: &mut Cpu, now: u64) {
        if let Some(period) = self.period.take() {
            cpu.t += now.saturating_sub(cpu.t).div_ceil(period) * period;
            self.anchor = None;
        }
    }

    /// An interrupt at clock `now` ends the wait at once.
    pub fn interrupt(&mut self, cpu: &mut Cpu, now: u64) {
        if self.period.take().is_some() {
            cpu.t = cpu.t.max(now);
            self.anchor = None;
        }
    }

    /// Twice the clocks an access of the other processor waits for the loop's, on average, and the clocks that average is over:
    /// it comes at any point of the loop, and an access that holds the bus for n clocks makes it wait n / 2 with the
    /// probability n / period.
    pub fn load(&self) -> Option<(u64, u64)> {
        self.period.map(|p| (self.seen.squares, 2 * p))
    }

    pub fn is_consistent(&self) -> bool {
        self.period != Some(0)
            && usize::from(self.seen.count) <= PLACES
            && self.seen.squares < 1 << 40
            && self.period.is_none_or(|p| p < 1 << 32)
    }
}
