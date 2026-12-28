//! The sound side: a Z80, the QSound chip, RAM shared with the 68000 and a banked ROM (facts P40-P43).

use std::sync::Arc;

use qsound::QSound;
use serde::{Deserialize, Serialize};

use crate::{MASTER_HZ, Z80_CLOCK};

/// Bytes the 68000 and the Z80 share.
pub(crate) const SHARED: usize = 0x1000;
const RAM: usize = 0x1000;
pub(crate) const ROM: usize = 0x5_0000;
/// Where the banks start in the ROM region, and their size.
const BANKS: usize = 0x1_0000;
const BANK: usize = 0x4000;
/// Master clocks from one interrupt to the next, 250 a second.
const INTERRUPT_PERIOD: u64 = MASTER_HZ / 250;
/// The most samples kept when nothing drains them: a second of stereo.
const MAX_SAMPLES: usize = 2 * qsound::RATE as usize;

#[derive(Clone, Serialize, Deserialize)]
pub struct Sound {
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    ram: Vec<u8>,
    /// The shared memory while the Z80 runs; between its turns the 68000's bus has it.
    #[serde(skip)]
    shared: Vec<u8>,
    pub chip: QSound,
    bank: u8,
    /// Master clocks: how far the Z80 has run, and when its next interrupt comes.
    pub(crate) clock: u64,
    pub(crate) next_interrupt: u64,
    /// The interrupt stands until the Z80 takes it.
    interrupt: bool,
    /// How far the chip has run, and the part of a sample left over (in master clocks times the sample rate).
    chip_clock: u64,
    phase: u64,
    running: bool,
    /// Since it was last set, the Z80 has written nothing and read nothing that changes by itself.
    #[serde(skip)]
    idle: bool,
    #[serde(skip)]
    pub(crate) samples: Vec<f32>,
}

impl Sound {
    pub(crate) fn new(rom: Arc<Vec<u8>>, chip: QSound) -> Sound {
        Sound {
            rom,
            ram: vec![0; RAM],
            shared: Vec::new(),
            chip,
            bank: 0,
            clock: 0,
            next_interrupt: INTERRUPT_PERIOD,
            interrupt: false,
            chip_clock: 0,
            phase: 0,
            running: true,
            idle: false,
            samples: Vec::new(),
        }
    }

    pub(crate) fn attach(&mut self, other: &Sound) {
        self.rom = other.rom.clone();
        self.chip.attach(&other.chip);
    }

    pub(crate) fn fits(&self, now: u64) -> bool {
        // the Z80 is never left far behind or ahead, or it would run for ever
        let near = |clock: u64| clock.abs_diff(now) < MASTER_HZ / 20;
        self.ram.len() == RAM
            && self.bank < 16
            && self.chip.valid()
            && self.phase < MASTER_HZ
            && near(self.clock)
            && near(self.chip_clock)
            && near(self.next_interrupt)
    }

    /// The 68000 holds the Z80 in reset or, from the master clock `now`, lets it run; its interrupts count from there.
    pub(crate) fn set_running(&mut self, cpu: &mut z80::Cpu, on: bool, now: u64) {
        if on && !self.running {
            *cpu = z80::Cpu::new();
            self.interrupt = false;
            self.next_interrupt = now + INTERRUPT_PERIOD;
        }
        self.running = on;
    }

    /// Brings the Z80 up to the master clock `until`.
    pub(crate) fn run(&mut self, cpu: &mut z80::Cpu, shared: &mut Vec<u8>, until: u64) {
        if !self.running {
            self.clock = self.clock.max(until);
            return;
        }
        std::mem::swap(&mut self.shared, shared);
        // the state after the last jump back, and when that was
        let mut before: Option<(z80::Cpu, u64)> = None;
        while self.clock < until {
            if self.interrupt && cpu.iff1 {
                self.interrupt = false;
                cpu.request_interrupt();
            }
            let from = cpu.pc;
            self.clock += u64::from(cpu.step(self).max(1)) * Z80_CLOCK;
            if cpu.pc < from {
                if self.idle && before.is_some_and(|(old, _)| waits(&old, cpu)) {
                    let (old, at) = before.take().expect("just compared");
                    self.skip_loops(cpu, old.r, self.clock - at, until);
                } else {
                    before = Some((*cpu, self.clock));
                    self.idle = true;
                }
            }
        }
        std::mem::swap(&mut self.shared, shared);
    }

    /// The Z80 went round a loop that changes nothing, in `period` master clocks and with its refresh counter at `r`
    /// before: nothing else changes until `until` either, so the rounds that fit are not run. The driver spends most
    /// of its time in such a loop, waiting for its interrupt.
    fn skip_loops(&mut self, cpu: &mut z80::Cpu, r: u8, period: u64, until: u64) {
        let rounds = until.saturating_sub(self.clock) / period;
        self.clock += rounds * period;
        let refreshes = u64::from(cpu.r.wrapping_sub(r) & 0x7F) * rounds;
        cpu.r = cpu.r & 0x80 | (u64::from(cpu.r) + refreshes) as u8 & 0x7F;
    }

    /// The interrupt's time has come.
    pub(crate) fn raise_interrupt(&mut self) {
        self.next_interrupt += INTERRUPT_PERIOD;
        // a Z80 in reset does not see it
        self.interrupt |= self.running;
    }

    /// Lets the chip make the samples due up to the master clock `now`.
    pub(crate) fn run_chip(&mut self, now: u64) {
        self.phase += now.saturating_sub(self.chip_clock) * u64::from(qsound::RATE);
        self.chip_clock = self.chip_clock.max(now);
        while self.phase >= MASTER_HZ {
            self.phase -= MASTER_HZ;
            let sample = self.chip.sample();
            if self.samples.len() < MAX_SAMPLES {
                self.samples.extend(sample.map(|s| f32::from(s) / 32768.0));
            }
        }
    }

    /// A byte of the Z80's address space, without side effects.
    pub(crate) fn peek(&self, shared: &[u8], addr: u16) -> u8 {
        let at = usize::from(addr);
        match addr {
            0x0000..=0x7FFF => self.rom[at],
            0x8000..=0xBFFF => self.rom[BANKS + usize::from(self.bank) * BANK + at - 0x8000],
            0xC000..=0xCFFF => shared[at - 0xC000],
            0xD007 => self.chip.status(),
            0xF000..=0xFFFF => self.ram[at - 0xF000],
            _ => 0,
        }
    }
}

/// Whether a round of a loop left the Z80 as it was. Its refresh counter always counts on; the driver never reads it.
fn waits(old: &z80::Cpu, new: &z80::Cpu) -> bool {
    let mut same = *old;
    same.r = new.r;
    same == *new
}

impl machine::Bus for Sound {
    fn read(&mut self, addr: u16) -> u8 {
        if addr == 0xD007 {
            self.idle = false;
            self.run_chip(self.clock);
        }
        self.peek(&self.shared, addr)
    }

    fn write(&mut self, addr: u16, val: u8) {
        self.idle = false;
        match addr {
            0xC000..=0xCFFF => self.shared[usize::from(addr - 0xC000)] = val,
            0xD000..=0xD002 => {
                if addr == 0xD002 {
                    self.run_chip(self.clock);
                }
                self.chip.write(addr - 0xD000, val);
            }
            0xD003 => self.bank = val & 0x0F,
            0xF000..=0xFFFF => self.ram[usize::from(addr - 0xF000)] = val,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rounds of a waiting loop that are left out leave the same state behind as when each one is run.
    #[test]
    fn a_skipped_waiting_loop_ends_where_a_run_one_does() {
        let mut rom = vec![0; ROM];
        // LD SP,$FF00; IM 1; EI; then LD A,($F000); OR A; JR Z,-6; XOR A; LD ($F000),A; JR -12
        let main = [
            0x31, 0x00, 0xFF, 0xED, 0x56, 0xFB, 0x3A, 0x00, 0xF0, 0xB7, 0x28, 0xFA, 0xAF, 0x32,
            0x00, 0xF0, 0x18, 0xF4,
        ];
        rom[..main.len()].copy_from_slice(&main);
        // the interrupt: LD A,1; LD ($F000),A; LD HL,$C000; INC (HL); EI; RET
        let handler = [
            0x3E, 1, 0x32, 0x00, 0xF0, 0x21, 0x00, 0xC0, 0x34, 0xFB, 0xC9,
        ];
        rom[0x38..][..handler.len()].copy_from_slice(&handler);
        let rom = Arc::new(rom);
        let run = |stretch: u64| {
            let chip = QSound::new(&vec![0; qsound::ROM_BYTES], Arc::new(vec![0; 2])).unwrap();
            let mut sound = Sound::new(rom.clone(), chip);
            let (mut cpu, mut shared) = (z80::Cpu::new(), vec![0; SHARED]);
            let end = 10 * INTERRUPT_PERIOD;
            let mut now = 0;
            while now < end {
                now = (now + stretch).min(end).min(sound.next_interrupt);
                sound.run(&mut cpu, &mut shared, now);
                if now == sound.next_interrupt {
                    sound.raise_interrupt();
                }
            }
            (cpu, sound.clock, sound.ram, shared[0])
        };
        // a stretch of four clocks holds one instruction: nothing can be left out
        let every_round = run(4 * Z80_CLOCK);
        assert_eq!(every_round.3, 9);
        assert_eq!(run(30_208), every_round);
        assert_eq!(run(u64::MAX / 2), every_round);
    }
}
