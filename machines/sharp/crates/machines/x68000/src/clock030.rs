//! What an instruction of the X68030's processor costs. `rc-m68k` 0.4 times the 68020 only and counts 4 clocks an access on a 68030, so
//! the machine works it out here from the accesses it sees: the fetches that miss the instruction cache run beside the
//! instruction's own work, its data accesses after it.
//!
//! The numbers are the cache-case times of the *MC68030 User's Manual*, section 11, recalled (fact T2). One is pinned: IPL ROM 1.3 counts
//! `DBF` loops against a timer and shows 25.0 MHz only when a taken `DBF` costs 6 clocks.

use serde::{Deserialize, Serialize};

/// The 256-byte instruction cache's tags (it holds no data: the words always come from the bus) and the tally of one instruction.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Clock030 {
    /// Longword addresses, by address bits 7-2.
    tags: [[u32; 32]; 2],
    valid: u64,
    /// The longword the last word came from.
    held: u32,
    enabled: bool,
    opcode: Option<u16>,
    end: u32,
    fetch: u32,
    data: u32,
}

impl Clock030 {
    pub(crate) fn begin(&mut self, cacr: u32) {
        self.enabled = cacr & 1 != 0;
        (self.opcode, self.fetch, self.data) = (None, 0, 0);
    }

    /// An instruction word at `a`; `price` is what a longword costs there.
    pub(crate) fn fetched(&mut self, a: u32, word: u16, price: u32) {
        self.opcode.get_or_insert(word);
        self.end = a + 2;
        let long = a >> 2;
        let i = long as usize & 63;
        let cached = self.enabled && self.valid >> i & 1 != 0 && self.tags[i / 32][i % 32] == long;
        if !cached && self.held != long {
            self.fetch += price;
        }
        self.held = long;
        if self.enabled {
            self.tags[i / 32][i % 32] = long;
            self.valid |= 1 << i;
        }
    }

    pub(crate) fn accessed(&mut self, price: u32) {
        self.data += price;
    }

    /// The instruction's clocks; `pc` is where it left the processor.
    pub(crate) fn finish(&mut self, pc: u32) -> u32 {
        let own = self.opcode.map_or(4, |op| {
            // MOVEC to a control register, which may be the one that clears the cache
            if op == 0x4E7B {
                self.valid = 0;
            }
            execution(op, pc & 0xFF_FFFF != self.end)
        });
        own.max(self.fetch) + self.data
    }
}

/// An instruction's own work, with its words in the cache and without its data accesses.
fn execution(op: u16, jumped: bool) -> u32 {
    let mode = op >> 3 & 7;
    let register = mode < 2;
    match op >> 12 {
        0 if op & 0x0100 != 0 || op & 0x0F00 == 0x0800 => {
            if op & 0x00C0 == 0 {
                4
            } else {
                6
            }
        }
        4 => match op {
            0x4E40..=0x4E4F => 18,
            0x4E73 => 18,
            0x4E75 => 8,
            0x4E72 => 8,
            _ if op & 0xFFC0 == 0x4C00 => 44,
            _ if op & 0xFFC0 == 0x4C40 => 80,
            _ if op & 0xFF80 == 0x4E80 => 4,
            _ if op & 0xFFC0 == 0x46C0 || op & 0xFFC0 == 0x40C0 => 8,
            // SWAP, EXT, MOVEM
            _ if op & 0xFB80 == 0x4880 || op & 0xFFF8 == 0x4840 => 4,
            _ => 2,
        },
        5 if op & 0xF0F8 == 0x50C8 => {
            if jumped {
                6
            } else {
                10
            }
        }
        5 if op & 0x00C0 == 0x00C0 => 4,
        6 => {
            if jumped {
                6
            } else {
                4
            }
        }
        8 if op & 0x01C0 == 0x00C0 => 44,
        8 if op & 0x01C0 == 0x01C0 => 56,
        0xC if op & 0x00C0 == 0x00C0 => 28,
        // EXG, ABCD
        0xC if op & 0x0130 == 0x0100 && register => 4,
        0xE if op & 0x08C0 == 0x08C0 => 12,
        0xE if op & 0x00C0 == 0x00C0 => 6,
        // the shifts: logical, arithmetic, rotate, rotate through X; a count in a register costs 2 more
        0xE => {
            let by_register = if op & 0x20 != 0 { 2 } else { 0 };
            by_register
                + match (op >> 3 & 3, op & 0x0100 != 0) {
                    (0, true) | (3, _) => 6,
                    (2, _) => 12,
                    _ => 4,
                }
        }
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `DBF` to itself, run from the cache.
    fn dbf_loop(clock: &mut Clock030, cacr: u32) -> u32 {
        clock.begin(cacr);
        clock.fetched(0xFF_6DC4, 0x51C8, 6);
        clock.fetched(0xFF_6DC6, 0xFFFE, 6);
        clock.finish(0xFF_6DC4)
    }

    #[test]
    fn a_cached_dbf_costs_six_clocks() {
        let mut c = Clock030::default();
        dbf_loop(&mut c, 1);
        assert_eq!(dbf_loop(&mut c, 1), 6);
    }

    #[test]
    fn a_movec_empties_the_cache_and_data_accesses_add_up() {
        let mut c = Clock030::default();
        for (pc, op) in [(0x1000, 0x2010u16), (0x2000, 0x4E7B), (0x1000, 0x2010)] {
            c.begin(1);
            c.fetched(pc, op, 9);
            c.accessed(4);
            let n = c.finish(pc + 2);
            assert_eq!(n, 13, "{pc:X}");
        }
        c.held = 0;
        c.begin(1);
        c.fetched(0x1000, 0x2010, 9);
        c.accessed(4);
        assert_eq!(c.finish(0x1002), 6);
    }
}
