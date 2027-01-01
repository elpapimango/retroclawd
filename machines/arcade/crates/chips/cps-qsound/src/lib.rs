//! The sound side of the CPS2 boards and the last CPS1 boards: a Z80 at 8 MHz, the QSound chip, RAM shared with the
//! 68000 and a banked ROM (facts P40-P43 and C52 in `machines/arcade/docs/hardware-facts.md`). Time is counted in the
//! master clocks of the board.
#![forbid(unsafe_code)]

use std::sync::Arc;

use qsound::QSound;
use serde::{Deserialize, Serialize};

/// Bytes the 68000 and the Z80 share.
pub const SHARED: usize = 0x1000;
const RAM: usize = 0x1000;
/// Where the banks start in the ROM region, and their size.
const BANKS: usize = 0x1_0000;
const BANK: usize = 0x4000;
/// Interrupts of the Z80 a second.
const INTERRUPTS: u64 = 250;
/// The most samples kept when nothing drains them: a second of stereo.
const MAX_SAMPLES: usize = 2 * qsound::RATE as usize;

/// The places in a board's list of chips of the two whose writes are logged here: the QSound chip and the bank register.
#[cfg(feature = "debug")]
pub const LOG_QSOUND: u8 = 0;
#[cfg(feature = "debug")]
pub const LOG_SOUND_IO: u8 = 1;

/// The clock a board counts its time in.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timing {
    pub master_hz: u64,
    /// Master clocks in a clock of the Z80.
    pub z80_clock: u64,
}

/// How far an instruction is, for a Z80 whose opcodes are encrypted another way than its data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Fetch {
    #[default]
    First,
    /// After `CB` or `ED`: the instruction's last opcode byte.
    Last,
    /// After `DD` or `FD`.
    Indexed,
    /// After `DD CB` or `FD CB`, where the byte after the displacement is read as data.
    IndexedBit,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Sound {
    #[serde(skip)]
    timing: Timing,
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    /// What opcode fetches read below the banks, where that is not what data reads see.
    #[serde(skip)]
    opcodes: Option<Arc<Vec<u8>>>,
    #[serde(skip)]
    fetch: Fetch,
    /// The Z80's memory from $F000. A board whose 68000 reaches it too keeps it and lends it for each turn.
    pub ram: Vec<u8>,
    /// The shared memory while the Z80 runs; between its turns the 68000's bus has it.
    #[serde(skip)]
    shared: Vec<u8>,
    pub chip: QSound,
    bank: u8,
    /// Master clocks: how far the Z80 has run, and when its next interrupt comes.
    pub clock: u64,
    pub next_interrupt: u64,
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
    pub samples: Vec<f32>,
    /// The writes to the chip and the bank, in master clocks.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub write_log: write_log::ClockLog,
}

impl Sound {
    /// `rom` holds the program and, from 64 KB on, its banks; `opcodes` the first 32 KB as opcode fetches read them,
    /// for a program encrypted that way.
    pub fn new(
        rom: Arc<Vec<u8>>,
        opcodes: Option<Arc<Vec<u8>>>,
        chip: QSound,
        timing: Timing,
    ) -> Result<Sound, String> {
        if rom.len() < BANKS + BANK || opcodes.as_ref().is_some_and(|o| o.len() < 0x8000) {
            return Err("the sound program is too short".to_string());
        }
        Ok(Sound {
            timing,
            rom,
            opcodes,
            fetch: Fetch::First,
            ram: vec![0; RAM],
            shared: Vec::new(),
            chip,
            bank: 0,
            clock: 0,
            next_interrupt: timing.master_hz / INTERRUPTS,
            interrupt: false,
            chip_clock: 0,
            phase: 0,
            running: true,
            idle: false,
            samples: Vec::new(),
            #[cfg(feature = "debug")]
            write_log: Default::default(),
        })
    }

    pub fn attach(&mut self, other: &Sound) {
        self.timing = other.timing;
        self.rom = other.rom.clone();
        self.opcodes = other.opcodes.clone();
        self.chip.attach(&other.chip);
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    /// Whether a loaded state is one that `other`, the running board's side, can be in at the master clock `now`.
    pub fn fits(&self, other: &Sound, now: u64) -> bool {
        let hz = other.timing.master_hz;
        // the Z80 is never left far behind or ahead, or it would run for ever
        let near = |clock: u64| clock.abs_diff(now) < hz / 20;
        self.ram.len() == RAM
            && other.has_bank(self.bank)
            && self.chip.valid()
            && self.phase < hz
            && near(self.clock)
            && near(self.chip_clock)
            && near(self.next_interrupt)
    }

    fn has_bank(&self, bank: u8) -> bool {
        BANKS + (usize::from(bank) + 1) * BANK <= self.rom.len()
    }

    /// The 68000 holds the Z80 in reset or, from the master clock `now`, lets it run; its interrupts count from there.
    pub fn set_running(&mut self, cpu: &mut z80::Cpu, on: bool, now: u64) {
        if on && !self.running {
            *cpu = z80::Cpu::new();
            self.interrupt = false;
            self.next_interrupt = now + self.timing.master_hz / INTERRUPTS;
        }
        self.running = on;
    }

    /// Brings the Z80 up to the master clock `until`.
    pub fn run(&mut self, cpu: &mut z80::Cpu, shared: &mut Vec<u8>, until: u64) {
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
            self.clock += u64::from(cpu.step(self).max(1)) * self.timing.z80_clock;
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
    pub fn raise_interrupt(&mut self) {
        self.next_interrupt += self.timing.master_hz / INTERRUPTS;
        // a Z80 in reset does not see it
        self.interrupt |= self.running;
    }

    /// Lets the chip make the samples due up to the master clock `now`.
    pub fn run_chip(&mut self, now: u64) {
        self.phase += now.saturating_sub(self.chip_clock) * u64::from(qsound::RATE);
        self.chip_clock = self.chip_clock.max(now);
        while self.phase >= self.timing.master_hz {
            self.phase -= self.timing.master_hz;
            let sample = self.chip.sample();
            if self.samples.len() < MAX_SAMPLES {
                self.samples.extend(sample.map(|s| f32::from(s) / 32768.0));
            }
        }
    }

    /// A byte of the Z80's address space, without side effects.
    pub fn peek(&self, shared: &[u8], addr: u16) -> u8 {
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

    fn fetch_opcode(&mut self, addr: u16) -> u8 {
        let Some(opcodes) = &self.opcodes else {
            return self.read(addr);
        };
        let at = usize::from(addr);
        if self.fetch == Fetch::IndexedBit {
            self.fetch = Fetch::First;
            return self.read(addr);
        }
        let opcode = if at < 0x8000 {
            opcodes[at]
        } else {
            self.read(addr)
        };
        self.fetch = match (self.fetch, opcode) {
            (Fetch::Last, _) => Fetch::First,
            (Fetch::Indexed, 0xCB) => Fetch::IndexedBit,
            (_, 0xCB | 0xED) => Fetch::Last,
            (_, 0xDD | 0xFD) => Fetch::Indexed,
            _ => Fetch::First,
        };
        opcode
    }

    fn write(&mut self, addr: u16, val: u8) {
        self.idle = false;
        #[cfg(feature = "debug")]
        if let 0xD000..=0xD003 = addr {
            let chip = if addr == 0xD003 {
                LOG_SOUND_IO
            } else {
                LOG_QSOUND
            };
            self.write_log
                .push(chip, self.clock, addr.into(), val.into());
        }
        match addr {
            0xC000..=0xCFFF => self.shared[usize::from(addr - 0xC000)] = val,
            0xD000..=0xD002 => {
                if addr == 0xD002 {
                    self.run_chip(self.clock);
                }
                self.chip.write(addr - 0xD000, val);
            }
            // a bank past the ROM is the first one
            0xD003 => self.bank = Some(val & 0x0F).filter(|&b| self.has_bank(b)).unwrap_or(0),
            0xF000..=0xFFFF => self.ram[usize::from(addr - 0xF000)] = val,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use machine::Bus as _;

    const TIMING: Timing = Timing {
        master_hz: 472_000_000,
        z80_clock: 59,
    };
    const ROM: usize = 0x5_0000;

    fn chip() -> QSound {
        QSound::new(&vec![0; qsound::ROM_BYTES], Arc::new(vec![0; 2])).unwrap()
    }

    /// Opcodes and prefixes come from their own copy of the ROM, operands and the last byte of `DD CB d op` from the
    /// other; a bank past the ROM is bank 0.
    #[test]
    fn opcodes_and_data_come_from_their_own_copies() {
        let mut data = vec![0x11; BANKS + 6 * BANK];
        data[BANKS..].fill(0x22);
        data[BANKS + 5 * BANK..].fill(0x55);
        let mut opcodes = vec![0x99; 0x8000];
        let mut sound = |program: &[u8], reads: &str| -> Vec<u8> {
            opcodes[..program.len()].copy_from_slice(program);
            let opcodes = Some(Arc::new(opcodes.clone()));
            let mut sound = Sound::new(Arc::new(data.clone()), opcodes, chip(), TIMING).unwrap();
            (0..)
                .zip(reads.chars())
                .map(|(at, how)| match how {
                    'o' => sound.fetch_opcode(at),
                    _ => sound.read(at),
                })
                .collect()
        };
        // SET 0,(IX+d) then NOP; SET 3,L then BIT 0,B
        assert_eq!(
            sound(&[0xDD, 0xCB, 0, 0, 0], "oodoo"),
            [0xDD, 0xCB, 0x11, 0x11, 0]
        );
        assert_eq!(
            sound(&[0xCB, 0xDD, 0xCB, 0x40], "oooo"),
            [0xCB, 0xDD, 0xCB, 0x40]
        );
        let mut sound = Sound::new(Arc::new(data), None, chip(), TIMING).unwrap();
        for (bank, byte) in [(5, 0x55), (6, 0x22), (0, 0x22)] {
            sound.write(0xD003, bank);
            assert_eq!(sound.read(0x8000), byte);
        }
    }

    /// Every instruction group runs from its encrypted opcodes: the data copy holds other instructions.
    #[test]
    fn encrypted_instructions_of_every_kind_run() {
        let program = [
            0x3E, 0x05, // LD A,5
            0x01, 0x00, 0x02, // LD BC,$0200
            0x80, // ADD A,B
            0x3C, // INC A
            0x03, // INC BC
            0xCB, 0x27, // SLA A
            0xED, 0x44, // NEG
            0xB8, // CP B
            0xC5, // PUSH BC
            0xE1, // POP HL
            0x28, 0x01, // JR Z,+1
            0x57, // LD D,A
        ];
        let is_data = [1, 3, 4, 16];
        let data: Vec<u8> = (0..ROM)
            .map(|at| {
                if is_data.contains(&at) {
                    program[at]
                } else {
                    0xA6
                }
            })
            .collect();
        let mut opcodes = program.to_vec();
        opcodes.resize(0x8000, 0);
        let mut sound =
            Sound::new(Arc::new(data), Some(Arc::new(opcodes)), chip(), TIMING).unwrap();
        let mut cpu = z80::Cpu::new();
        cpu.sp = 0xFF00;
        while cpu.pc < program.len() as u16 {
            cpu.step(&mut sound);
        }
        // (5 + 2 + 1) * 2, negated
        assert_eq!((cpu.af >> 8, cpu.de >> 8), (0xF0, 0xF0));
        assert_eq!((cpu.bc, cpu.hl), (0x0201, 0x0201));
    }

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
            let mut sound = Sound::new(rom.clone(), None, chip(), TIMING).unwrap();
            let (mut cpu, mut shared) = (z80::Cpu::new(), vec![0; SHARED]);
            let end = 10 * TIMING.master_hz / INTERRUPTS;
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
        let every_round = run(4 * TIMING.z80_clock);
        assert_eq!(every_round.3, 9);
        assert_eq!(run(30_208), every_round);
        assert_eq!(run(u64::MAX / 2), every_round);
    }
}
