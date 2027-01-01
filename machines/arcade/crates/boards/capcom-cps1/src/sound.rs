//! The sound side: a Z80, a YM2151, an OKI M6295, 2 KB of RAM and a banked ROM (facts C40-C43).

use std::sync::Arc;

use okim6295::Okim6295;
use serde::{Deserialize, Serialize};
use ym2151::Ym2151;

/// The clock of the Z80 and the YM2151.
pub const Z80_HZ: u64 = 3_579_545;
/// Output samples a second.
pub const RATE: u32 = 48_000;
/// The OKI's clock.
const OKI_HZ: u64 = 1_000_000;
/// The most samples kept when nothing drains them: a second.
const MAX_SAMPLES: usize = RATE as usize;
/// The levels of the two chips in the mix (C43).
const YM_GAIN: f32 = 0.35;
const OKI_GAIN: f32 = 0.30;

#[derive(Clone, Serialize, Deserialize)]
pub struct Sound {
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    #[serde(skip)]
    samples_rom: Arc<Vec<u8>>,
    pub(crate) ram: Vec<u8>,
    pub ym: Ym2151,
    pub oki: Okim6295,
    pub(crate) latches: [u8; 2],
    bank: bool,
    pin7: bool,
    /// The sum of the YM2151's two outputs, as last made.
    ym_level: i32,
    /// The OKI's last two outputs.
    oki_levels: [i32; 2],
    oki_phase: u64,
    /// How much of the output sample being made has passed, in Z80 clocks times `RATE`.
    out_phase: u64,
    /// The mix summed over that time.
    mixed: f32,
    /// Since it was last set, the Z80 has changed nothing and has not read the OKI.
    #[serde(skip)]
    idle: bool,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    /// The clock of the 68000 that a run of the Z80 ends at, and the one it is at.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) log_until: u64,
    #[cfg(feature = "debug")]
    #[serde(skip)]
    log_at: u64,
    #[serde(skip)]
    pub(crate) samples: Vec<f32>,
}

/// The round of a loop the Z80 is in, from one jump back to the next one to the same place.
#[derive(Clone, Default)]
pub(crate) struct Round {
    /// The Z80 and the YM2151's status at the start of the round; none when it cannot be told to be a wait.
    start: Option<(z80::Cpu, u8)>,
    /// The clocks of each instruction since.
    steps: Vec<u8>,
}

/// The longest round looked at, in instructions.
const MAX_ROUND: usize = 64;

impl Round {
    /// Something outside the Z80 changed what it reads.
    pub(crate) fn forget(&mut self) {
        self.start = None;
    }
}

impl Sound {
    pub(crate) fn new(rom: Arc<Vec<u8>>, samples_rom: Arc<Vec<u8>>) -> Sound {
        Sound {
            rom,
            samples_rom,
            ram: vec![0; 0x800],
            ym: Ym2151::new(),
            oki: Okim6295::new(),
            latches: [0; 2],
            bank: false,
            pin7: true,
            ym_level: 0,
            oki_levels: [0; 2],
            oki_phase: 0,
            out_phase: 0,
            mixed: 0.0,
            idle: false,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            #[cfg(feature = "debug")]
            log_until: 0,
            #[cfg(feature = "debug")]
            log_at: 0,
            samples: Vec::new(),
        }
    }

    pub(crate) fn attach(&mut self, other: &Sound) {
        self.rom = other.rom.clone();
        self.samples_rom = other.samples_rom.clone();
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    pub(crate) fn fits(&self) -> bool {
        self.ram.len() == 0x800
            && self.ym.valid()
            && self.oki.valid()
            && self.oki_phase < Z80_HZ * 165
            && self.out_phase < Z80_HZ
            && self.mixed.is_finite()
    }

    pub(crate) fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        match addr {
            0x0000..=0x7FFF => self.rom[at],
            0x8000..=0xBFFF => self.rom[at + usize::from(self.bank) * 0x4000],
            0xD000..=0xD7FF => self.ram[at - 0xD000],
            0xF000 | 0xF001 => self.ym.status(),
            0xF002 => self.oki.status(),
            0xF008 => self.latches[0],
            0xF00A => self.latches[1],
            _ => 0xFF,
        }
    }

    /// Runs the Z80 and the chips until `owed` is used up; a Z80 clock takes `cost` of it.
    pub(crate) fn run(&mut self, cpu: &mut z80::Cpu, round: &mut Round, owed: &mut i64, cost: i64) {
        while *owed > 0 {
            // the YM2151's interrupt output is a level: asked for only while the Z80 takes it, so none stays behind
            if self.ym.irq() && cpu.iff1 {
                cpu.request_interrupt();
            }
            #[cfg(feature = "debug")]
            {
                self.log_at = self.log_until.saturating_sub(*owed as u64 / Z80_HZ);
            }
            let from = cpu.pc;
            let t = cpu.step(self).max(1);
            self.advance(u32::from(t));
            *owed -= i64::from(t) * cost;
            if round.steps.len() < MAX_ROUND {
                round.steps.push(t);
            } else {
                round.start = None;
            }
            // a jump back to a place after the round's start, such as a return, is a part of the round
            if cpu.pc < from && round.start.as_ref().is_none_or(|(old, _)| cpu.pc <= old.pc) {
                let status = self.ym.status();
                if self.idle
                    && let Some((old, at)) = &round.start
                    && *at == status
                    && waits(old, cpu)
                {
                    let r = old.r;
                    self.skip_rounds(cpu, r, &round.steps, owed, cost);
                }
                round.start = Some((*cpu, self.ym.status()));
                round.steps.clear();
                self.idle = true;
            }
        }
    }

    /// The Z80 went round a loop that changes nothing, its instructions taking `steps` clocks and its refresh counter
    /// at `r` before. Until the YM2151's status changes every round is the same, so only the chips are run for the
    /// rounds that fit, in the same steps, as the mix depends on them. The driver waits so for a timer.
    fn skip_rounds(&mut self, cpu: &mut z80::Cpu, r: u8, steps: &[u8], owed: &mut i64, cost: i64) {
        let period: u32 = steps.iter().map(|&t| u32::from(t)).sum();
        let whole = i64::from(period) * cost;
        let refreshes = cpu.r.wrapping_sub(r);
        // the busy flag falls by itself
        if self.ym.status() & 0x80 != 0 {
            return;
        }
        // rounds that end before the time is used up and before a timer runs out
        let fit = |time: i64, round: i64| (time - 1).max(0) / round;
        let mut rounds = fit(*owed, whole);
        if let Some(left) = self.ym.next_timeout() {
            rounds = rounds.min(fit(i64::from(left), i64::from(period)));
        }
        for _ in 0..rounds {
            for &t in steps {
                self.advance(u32::from(t));
            }
        }
        *owed -= rounds * whole;
        let counted = (rounds as u8).wrapping_mul(refreshes);
        cpu.r = cpu.r & 0x80 | cpu.r.wrapping_add(counted) & 0x7F;
    }

    /// The OKI makes a sample every 132 of its clocks with pin 7 high, else every 165; in `oki_phase`'s unit.
    fn oki_period(&self) -> u64 {
        Z80_HZ * if self.pin7 { 132 } else { 165 }
    }

    /// The mix of the two chips now.
    fn level(&self) -> f32 {
        let ym = self.ym_level as f32 / 32768.0 * YM_GAIN;
        // a line between the OKI's samples: at its low rate, steps would hiss
        let [last, now] = self.oki_levels.map(|v| v as f32);
        let mut oki = last;
        // mostly it is silent, and a level line needs no division
        if now != last {
            oki += (now - last) * (self.oki_phase as f32 / self.oki_period() as f32).min(1.0);
        }
        ym + oki / 2048.0 * OKI_GAIN
    }

    /// Lets the chips run for `clocks` Z80 clocks.
    pub(crate) fn advance(&mut self, clocks: u32) {
        let level = &mut self.ym_level;
        self.ym.tick(clocks, |l, r| *level = l + r);
        let period = self.oki_period();
        self.oki_phase += u64::from(clocks) * OKI_HZ;
        while self.oki_phase >= period {
            self.oki_phase -= period;
            self.oki_levels = [self.oki_levels[1], self.oki.sample(&self.samples_rom)];
        }
        // an output sample is the mix's average over its time: the chips run faster than the output, and taking one
        // point of them would add noise across the whole spectrum
        let level = self.level();
        let mut left = u64::from(clocks) * u64::from(RATE);
        while left > 0 {
            let part = left.min(Z80_HZ - self.out_phase);
            self.mixed += level * part as f32;
            self.out_phase += part;
            left -= part;
            if self.out_phase == Z80_HZ {
                if self.samples.len() < MAX_SAMPLES {
                    self.samples
                        .push((self.mixed / Z80_HZ as f32).clamp(-1.0, 1.0));
                }
                self.out_phase = 0;
                self.mixed = 0.0;
            }
        }
    }
}

/// Whether a round of a loop left the Z80 as it was. Its refresh counter always counts on; the drivers never read it.
fn waits(old: &z80::Cpu, new: &z80::Cpu) -> bool {
    let mut same = *old;
    same.r = new.r;
    same == *new
}

impl machine::Bus for Sound {
    fn read(&mut self, addr: u16) -> u8 {
        // the OKI's status changes as its voices end
        self.idle &= addr != 0xF002;
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, val: u8) {
        // the same return address goes on the stack every time a waiting loop makes a call
        self.idle &= matches!(addr, 0xD000..=0xD7FF) && self.peek(addr) == val;
        #[cfg(feature = "debug")]
        {
            let chip = match addr {
                0xF000 | 0xF001 => Some(crate::LOG_YM2151),
                0xF002 | 0xF006 => Some(crate::LOG_OKI),
                0xF004 => Some(crate::LOG_SOUND_IO),
                _ => None,
            };
            if let Some(chip) = chip {
                self.write_log
                    .push(chip, self.log_at, addr.into(), val.into());
            }
        }
        match addr {
            0xD000..=0xD7FF => self.ram[usize::from(addr - 0xD000)] = val,
            0xF000 => self.ym.write_address(val),
            0xF001 => self.ym.write_data(val),
            0xF002 => self.oki.write(val, &self.samples_rom),
            0xF004 => self.bank = val & 1 != 0,
            0xF006 => self.pin7 = val & 1 != 0,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaving out the rounds of a wait gives the same Z80, chips, memory and sound as running each one, with one timer
    /// polled and the other interrupting.
    #[test]
    fn a_skipped_waiting_loop_ends_where_a_run_one_does() {
        // LD A,($F001); AND 1
        waits_as_if_run(&[0x3A, 0x01, 0xF0, 0xE6, 0x01]);
        // CALL $0200
        waits_as_if_run(&[0xCD, 0x00, 0x02]);
    }

    /// The driver's wait calls or holds `poll`, which leaves the zero flag set while there is nothing to do.
    fn waits_as_if_run(poll: &[u8]) {
        let mut rom = vec![0; 0x1_0000];
        // LD SP,$D7F0; IM 1
        let mut main = vec![0x31, 0xF0, 0xD7, 0xED, 0x56];
        // timer A: 16 samples, timer B: 5 * 16 samples; both run, B interrupts
        for (register, value) in [(0x10, 0xFC), (0x12, 0xFB), (0x14, 0x3B)] {
            // LD A,register; LD ($F000),A; LD A,value; LD ($F001),A
            main.extend([0x3E, register, 0x32, 0x00, 0xF0]);
            main.extend([0x3E, value, 0x32, 0x01, 0xF0]);
        }
        // LD HL,$D000; EI; wait: poll; JR Z,wait
        main.extend([0x21, 0x00, 0xD0, 0xFB]);
        main.extend(poll);
        main.extend([0x28, (-2 - poll.len() as i8) as u8]);
        // INC (HL); LD A,$1B (clears flag A); LD ($F001),A; JR wait
        main.extend([
            0x34,
            0x3E,
            0x1B,
            0x32,
            0x01,
            0xF0,
            0x18,
            (-10 - poll.len() as i8) as u8,
        ]);
        rom[0x100..][..main.len()].copy_from_slice(&main);
        rom[..3].copy_from_slice(&[0xC3, 0x00, 0x01]);
        // LD A,($F001); AND 1; RET
        rom[0x200..][..6].copy_from_slice(&[0x3A, 0x01, 0xF0, 0xE6, 0x01, 0xC9]);
        // the interrupt: PUSH AF; INC L; INC (HL); DEC L; LD A,$2B (clears flag B); LD ($F001),A; POP AF; EI; RET
        let handler = [
            0xF5, 0x2C, 0x34, 0x2D, 0x3E, 0x2B, 0x32, 0x01, 0xF0, 0xF1, 0xFB, 0xC9,
        ];
        rom[0x38..][..handler.len()].copy_from_slice(&handler);
        let rom = Arc::new(rom);
        let run = |stretch: i64| {
            let mut sound = Sound::new(rom.clone(), Arc::new(vec![0; 0x4_0000]));
            let (mut cpu, mut round) = (z80::Cpu::new(), Round::default());
            let (mut owed, mut left) = (0, 200_000);
            while left > 0 {
                let now = stretch.min(left);
                owed += now;
                left -= now;
                sound.run(&mut cpu, &mut round, &mut owed, 1);
                if stretch == 1 {
                    round.forget();
                }
            }
            let state = bincode::serde::encode_to_vec(&sound, bincode::config::standard());
            (cpu, owed, sound.ram.clone(), state.unwrap(), sound.samples)
        };
        let every_round = run(1);
        assert!(every_round.2[0] > 180 && every_round.2[1] > 30);
        assert!(run(229) == every_round);
        assert!(run(3_665) == every_round);
        assert!(run(200_000) == every_round);
    }
}
