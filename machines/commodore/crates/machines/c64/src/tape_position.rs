//! Where on a tape its KERNAL-format programs end.

use c64_tape::Tape;
use c64_tape::rom_format::decode_files;

/// Pulses of one byte (a marker, eight bits and the parity, two pulses each).
const BYTE: usize = 20;
/// A pulse longer than this belongs to a byte marker, not to a leader.
const LONG: u32 = 596;

/// The pulse after each of the first `count` programs `decode_files` finds, both copies of their data included.
pub(crate) fn file_ends(pulses: &[u32], count: usize) -> Vec<usize> {
    let mut ends = Vec::with_capacity(count);
    let mut from = 0;
    for _ in 0..count {
        let program = |length: usize| {
            decode_files(&Tape::from_pulses(pulses[from..from + length].to_vec()))
                .into_iter()
                .next()
        };
        let all = pulses.len() - from;
        let mut high = 40_000.min(all);
        while high < all && program(high).is_none() {
            high = (high * 2).min(all);
        }
        let Some(file) = program(high) else { break };
        let mut low = 0;
        while high - low > 1 {
            let middle = (low + high) / 2;
            if program(middle).is_some() {
                high = middle;
            } else {
                low = middle;
            }
        }
        // The first copy is complete here; the second follows after a short leader.
        let mut end = from + high;
        let gap = pulses[end..]
            .iter()
            .take(200)
            .skip(2)
            .position(|&p| p > LONG);
        if let Some(gap) = gap {
            end = (end + 2 + gap + (9 + file.data.len() + 1) * BYTE).min(pulses.len());
        }
        ends.push(end);
        from = end;
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    use c64_tape::rom_format::encode_program;

    #[test]
    fn a_program_ends_where_the_next_thing_on_the_tape_begins() {
        let first = encode_program(3, b"LOADER", 0x02A7, &[7; 89]);
        let turbo = vec![0x1A * 8; 5000];
        let second = encode_program(1, b"GAME", 0x0801, &(0..=255).collect::<Vec<u8>>());
        let pulses = [first.clone(), turbo.clone(), second.clone()].concat();
        let ends = file_ends(&pulses, 2);
        assert_eq!(ends.len(), 2);
        // Up to the leader-out behind the second copy.
        assert!(
            (first.len() - 100..=first.len()).contains(&ends[0]),
            "{} of {}",
            ends[0],
            first.len()
        );
        assert!((pulses.len() - 100..=pulses.len()).contains(&ends[1]));
    }
}
