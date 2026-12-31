//! Memory the debugger wants to know the reads of (GDB's `rwatch` and `awatch`). A machine calls [`note`] for each data
//! read of its primary CPU; nothing is kept in the machine, so a save state or a copy of it does not carry a watch. The
//! list belongs to the thread, as the debugger and the machine it steps do.

use std::cell::{Cell, RefCell};

/// The first reads of an instruction are enough to say why the machine stopped.
const KEPT: usize = 64;

#[derive(Default)]
struct Watched {
    ranges: Vec<(u64, u32)>,
    seen: Vec<u64>,
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WATCHED: RefCell<Watched> = const { RefCell::new(Watched { ranges: Vec::new(), seen: Vec::new() }) };
}

/// The ranges to look for from now on, as start and length; none switches the watching off.
pub fn watch(ranges: Vec<(u64, u32)>) {
    ON.set(!ranges.is_empty());
    WATCHED.set(Watched {
        ranges,
        seen: Vec::new(),
    });
}

/// The CPU reads `len` bytes at `address`, of which the lines in `lines` are decoded.
#[inline]
pub fn note(address: u32, len: u32, lines: u32) {
    if ON.get() {
        look(address, len, lines);
    }
}

#[cold]
fn look(address: u32, len: u32, lines: u32) {
    WATCHED.with_borrow_mut(|w| {
        for &(start, watched) in &w.ranges {
            let into = address.wrapping_sub(start as u32) & lines;
            let before = (start as u32).wrapping_sub(address) & lines;
            if w.seen.len() < KEPT && (into < watched || before < len) {
                let offset = if into < watched { into } else { 0 };
                w.seen.push(start + u64::from(offset));
            }
        }
    });
}

/// The watched addresses read since the last call, in the form the watch gave them.
pub fn take() -> Vec<u64> {
    if !ON.get() {
        return Vec::new();
    }
    WATCHED.with_borrow_mut(|w| std::mem::take(&mut w.seen))
}

/// For an `m68k::Bus`: a program counter relative operand is read from program space like the instructions, but it is data.
#[macro_export]
macro_rules! note_program_operands {
    () => {
        fn read_program_operand(
            &mut self,
            addr: u32,
            size: m68k::Size,
            fc: m68k::FunctionCode,
        ) -> Result<u32, m68k::BusFault> {
            $crate::reads::note(addr, size.bytes(), 0xFF_FFFF);
            self.read(addr, size, fc)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_is_seen_when_it_touches_a_watched_byte() {
        note(0x100, 1, 0xFFFF);
        assert!(take().is_empty(), "nothing watched");
        watch(vec![(0x100, 2), (0xFF_FF80_0002, 1)]);
        for a in [0xFF, 0x102, 0x00] {
            note(a, 1, 0xFFFF);
        }
        assert!(take().is_empty());
        note(0x101, 1, 0xFFFF);
        note(0xFE, 4, 0xFFFF);
        assert_eq!(take(), [0x101, 0x100]);
        // a 68000 sees 24 address lines; the answer is in the watch's own form
        note(0x80_0000, 4, 0xFF_FFFF);
        assert_eq!(take(), [0xFF_FF80_0002]);
        watch(Vec::new());
        note(0x101, 1, 0xFFFF);
        assert!(take().is_empty());
    }
}
