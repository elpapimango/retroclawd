//! The loops in which the programs wait for the vertical blank take half of the 68000's time and more. Once two rounds
//! of one came out the same, those that fit before anything can change are left out.

use m68k::m68000::RunState;

use crate::{Cave, M68000};

/// The longest loop looked at, in bytes.
const LOOP: u32 = 64;
/// A loop that turned out to be none that waits is looked at again after this many rounds.
const REST: u32 = 16;

/// The loop the 68000 is in, from one jump back to the next one to the same place.
#[derive(Clone, Default)]
pub(crate) struct Round {
    pc: u32,
    /// Rounds to let pass before the next look.
    rest: u32,
    /// The 68000 and its clock at the start of this round.
    start: Option<(M68000, u64)>,
}

/// What a round did, noted by the bus.
#[derive(Clone, Copy, Default)]
pub(crate) struct Traces {
    /// It touched something other than ROM and RAM.
    pub outside: bool,
    /// Writes that changed a word of RAM.
    pub changes: u32,
}

/// A loop that counts its rounds in RAM.
struct Counter {
    addr: u32,
    step: u16,
    byte: bool,
}

impl Cave {
    /// The 68000 just jumped back. Returns the clocks of the rounds left out.
    #[inline(never)]
    pub(crate) fn leave_out_rounds(&mut self) -> u32 {
        let traces = std::mem::take(&mut self.bus.traces);
        let round = &mut self.round;
        if round.pc != self.cpu.pc {
            let far = self.last_pc - self.cpu.pc > LOOP;
            *round = Round {
                pc: self.cpu.pc,
                rest: if far { REST } else { 1 },
                start: None,
            };
            return 0;
        }
        if round.rest > 0 {
            round.rest -= 1;
            return 0;
        }
        let Some((cpu, clock)) = round.start.take() else {
            round.start = Some((self.cpu.clone(), self.clock));
            return 0;
        };
        let period = self.clock - clock;
        let same = cpu == self.cpu && self.cpu.run_state() == RunState::Running;
        let counter = if traces.changes == 0 {
            None
        } else {
            self.counter()
        };
        if !same || traces.outside || (traces.changes > 0 && counter.is_none()) {
            self.round.rest = REST;
            return 0;
        }
        self.round.start = Some((cpu, self.clock));
        // a whole round is run before anything happens, so that the last one leaves the flags it should
        let until = self.next_event().min(self.bus.sound.quiet_until());
        let left = until.saturating_sub(self.clock);
        if self.bus.interrupt().is_some() || left <= 2 * period {
            return 0;
        }
        let rounds = left / period - 1;
        if let Some(Counter { addr, step, byte }) = counter {
            let word = self.bus.word(addr);
            let more = (rounds as u16).wrapping_mul(step);
            let [high, low] = word.to_be_bytes();
            let word = match (byte, addr & 1) {
                (false, _) => word.wrapping_add(more),
                (true, 0) => u16::from_be_bytes([high.wrapping_add(more as u8), low]),
                (true, _) => u16::from_be_bytes([high, low.wrapping_add(more as u8)]),
            };
            for (at, byte) in (addr & !1..).zip(word.to_be_bytes()) {
                self.bus.poke(at, byte);
            }
        }
        let skipped = rounds * period;
        self.clock += skipped;
        self.bus.cycles.skip(skipped);
        if let Some((_, clock)) = &mut self.round.start {
            *clock = self.clock;
        }
        skipped as u32
    }

    /// The loop at the 68000's place, when it is `ADDQ #n,counter; TST flag; Bcc` back. Nothing in it looks at the
    /// counter or at the flags the addition leaves, so leaving out rounds only adds to the counter.
    fn counter(&self) -> Option<Counter> {
        let pc = self.cpu.pc;
        let word = |n: u32| self.bus.word(pc + 2 * n);
        let address = |n: u32| (u32::from(word(n)) << 16 | u32::from(word(n + 1))) & 0xFF_FFFF;
        let [add, test, branch] = [0, 3, 6].map(word);
        let sizes = [add, test].map(|op| op >> 6 & 3);
        let fits = self.bus.is_rom(pc)
            && add & 0xF13F == 0x5039
            && test & 0xFF3F == 0x4A39
            && sizes.iter().all(|&size| size < 2)
            && branch & 0xF000 == 0x6000
            // back over the three instructions, 14 bytes
            && branch & 0xFF == 0xF2
            && address(1) / 2 != address(4) / 2;
        fits.then(|| Counter {
            addr: address(1),
            // 0 stands for 8
            step: (add >> 9).wrapping_sub(1) % 8 + 1,
            byte: sizes[0] == 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME;

    const COUNTER: u32 = 0x10_0003;
    const FLAG: u32 = 0x10_0010;

    fn ddonpach(program: &[u16], ymz: Vec<u8>) -> Cave {
        let mut rom = vec![0; 0x10_0000];
        let mut put = |at: usize, words: &[u16]| {
            for (to, word) in rom[at..].as_chunks_mut::<2>().0.iter_mut().zip(words) {
                *to = word.to_be_bytes();
            }
        };
        // the stack, the start and the level 1 interrupt
        put(0, &[0x0010, 0x8000, 0, 0x0400]);
        put(0x64, &[0, 0x0300]);
        // the handler: MOVE.W $800004,D7; MOVE.W $800000,D6; ADDQ.W #1,FLAG; RTE
        put(0x300, &[0x3E39, 0x0080, 0x0004, 0x3C39, 0x0080, 0x0000]);
        put(0x30C, &[0x5279, 0x0010, 0x0010, 0x4E73]);
        put(0x400, program);
        let regions = [
            ("maincpu", rom),
            ("eeprom", vec![0; 128]),
            ("sprites0", vec![0; 0x1000]),
            ("layer0", vec![0; 0x1000]),
            ("layer1", vec![0; 0x1000]),
            ("layer2", vec![0; 0x1000]),
            ("ymz", ymz),
        ]
        .map(|(name, bytes)| (name.to_string(), bytes));
        Cave::new("ddonpach", &regions.into_iter().collect()).unwrap()
    }

    /// Runs `program` both ways and compares everything at the end of each frame. Returns how many steps each took.
    fn same_both_ways(program: &[u16], ymz: &[u8]) -> [u32; 2] {
        let mut boards = [true, false].map(|hurry| {
            let mut board = ddonpach(program, ymz.to_vec());
            board.set_hurry(hurry);
            board
        });
        let mut steps = [0; 2];
        for frame in 0..8 {
            for (board, steps) in boards.iter_mut().zip(&mut steps) {
                let mut clocks = 0;
                loop {
                    let (cycles, ended) = board.step();
                    clocks += u64::from(cycles);
                    *steps += 1;
                    if ended {
                        break;
                    }
                }
                assert!(clocks.abs_diff(FRAME) < 400, "{clocks}");
            }
            let [a, b] = boards.each_ref().map(Cave::save_state);
            assert!(a == b, "frame {frame}");
        }
        assert!(boards[0].peek(FLAG + 1) > 0, "no interrupt came");
        steps
    }

    /// MOVE #$2000,SR lets the interrupt in.
    const LET_IN: u16 = 0x46FC;

    #[test]
    fn a_loop_that_only_looks_is_left_out() {
        // wait: TST.W FLAG; BEQ wait; CLR.W FLAG... the flag stays, so the second loop waits for the next one:
        // MOVE.W FLAG,D0; again: CMP.W FLAG,D0; BEQ again; BRA to the MOVE
        let program = [
            LET_IN, 0x2000, 0x4A79, 0x0010, 0x0010, 0x67F8, 0x3039, 0x0010, 0x0010, 0xB079, 0x0010,
            0x0010, 0x67F8, 0x60F0,
        ];
        let [hurried, all] = same_both_ways(&program, &[0; 16]);
        assert!(hurried * 20 < all, "{hurried} of {all}");
    }

    #[test]
    fn a_loop_that_counts_its_rounds_adds_them_up() {
        // a byte and a word counter, by 1 and by 8
        for (add, counter) in [(0x5239, COUNTER), (0x5079, COUNTER - 1)] {
            // wait: ADDQ #n,counter; TST.W $100020; BEQ wait
            let program = [
                LET_IN,
                0x2000,
                add,
                0x0010,
                counter as u16,
                0x4A79,
                0x0010,
                0x0020,
                0x67F2,
            ];
            let [hurried, all] = same_both_ways(&program, &[0; 16]);
            assert!(hurried * 20 < all, "{hurried} of {all}");
        }
    }

    #[test]
    fn a_loop_that_uses_its_counter_is_run() {
        // wait: ADDQ.B #1,counter; BNE wait; ADDQ.W #1,$100020; BRA wait
        let program = [
            LET_IN, 0x2000, 0x5239, 0x0010, 0x0003, 0x66F8, 0x5279, 0x0010, 0x0020, 0x60F0,
        ];
        let [hurried, all] = same_both_ways(&program, &[0; 16]);
        assert_eq!(hurried, all);
    }

    #[test]
    fn a_loop_that_reads_the_hardware_is_run() {
        // wait: MOVE.W $800000,D0; BRA wait
        let program = [LET_IN, 0x2000, 0x3039, 0x0080, 0x0000, 0x60F8];
        let [hurried, all] = same_both_ways(&program, &[0; 16]);
        assert_eq!(hurried, all);
    }

    #[test]
    fn a_sound_that_ends_interrupts_the_wait_in_time() {
        // the chip's voice 0: 8-bit samples to $4000 at a middle pitch, interrupt on
        let mut program = vec![];
        for (register, value) in [
            (0xFF, 0x90),
            (0xFE, 0x01),
            (0x60, 0x00),
            (0x63, 0x07),
            (0x43, 0x07),
            (0x00, 0x81),
            (0x02, 0xFF),
            (0x03, 0x08),
            (0x01, 0xC0),
        ] {
            // MOVE.W #register,$300000; MOVE.W #value,$300002
            program.extend([0x33FC, register, 0x0030, 0x0000]);
            program.extend([0x33FC, value, 0x0030, 0x0002]);
        }
        // wait: ADDQ.B #1,counter; TST.W $100020; BEQ wait
        program.extend([LET_IN, 0x2000]);
        program.extend([0x5239, 0x0010, 0x0003, 0x4A79, 0x0010, 0x0020, 0x67F2]);
        let ymz: Vec<u8> = (0..0x8000u32).map(|n| (n * 7) as u8).collect();
        let [hurried, all] = same_both_ways(&program, &ymz);
        assert!(hurried < all, "{hurried} of {all}");
    }
}
