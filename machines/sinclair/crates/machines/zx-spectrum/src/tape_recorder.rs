//! Records the cassette output line (the ULA's MIC, bit 3 of every write to a port with A0 low) into timed pulses,
//! so a program's `SAVE` can be written back out as a tape file (`zx_tape::write_tzx` or `write_voc`).
//!
//! A Spectrum has no motor relay the program can see, so every edge is recorded from the first one; the stretch
//! before the first edge is idle line, not tape. A level held for longer than [`MAX_HOLD_TSTATES`] (the program is
//! done saving and the line sits there) is cut to that length, so the file does not carry minutes of silence.

/// Longest stretch one level is kept for: about one second at 3.5 MHz.
const MAX_HOLD_TSTATES: u64 = 3_500_000;
/// Safety bound on recorded pulses (a 48K `SAVE` is around a million): past it recording stops.
const MAX_PULSES: usize = 4_000_000;
/// The clock `zx_tape` expresses pulse lengths in.
const TAPE_CLOCK_HZ: u64 = 3_546_900;

#[derive(Debug, Clone, Default)]
pub(crate) struct TapeRecorder {
    /// MIC level right now.
    level: bool,
    /// Absolute T-state at which the current pulse began.
    since: u64,
    /// Whether the first edge has been seen.
    started: bool,
    /// Completed pulses: `(duration in CPU T-states, level held)`.
    pulses: Vec<(u64, bool)>,
}

impl TapeRecorder {
    /// A write to a port with A0 low left the MIC line at `level`, at absolute T-state `now`.
    pub(crate) fn mic(&mut self, now: u64, level: bool) {
        if level == self.level {
            return;
        }
        if self.started {
            let duration = now.saturating_sub(self.since).min(MAX_HOLD_TSTATES);
            if duration > 0 && self.pulses.len() < MAX_PULSES {
                self.pulses.push((duration, self.level));
            }
        }
        self.started = true;
        self.since = now;
        self.level = level;
    }

    pub(crate) fn pulse_count(&self) -> usize {
        self.pulses.len()
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            level: self.level,
            ..Self::default()
        };
    }

    /// The recording as a tape (durations converted from the machine's `clock_hz` to `zx_tape`'s clock, carrying the
    /// sub-T-state remainder so long recordings do not drift), or `None` when nothing was recorded.
    pub(crate) fn to_tape(&self, clock_hz: u64) -> Option<zx_tape::Tape> {
        if self.pulses.is_empty() || clock_hz == 0 {
            return None;
        }
        let mut remainder = 0u64;
        let pulses = self.pulses.iter().map(|&(duration, level)| {
            let scaled = duration * TAPE_CLOCK_HZ + remainder;
            remainder = scaled % clock_hz;
            zx_tape::Pulse {
                cycles: u32::try_from(scaled / clock_hz).unwrap_or(u32::MAX),
                level,
            }
        });
        Some(zx_tape::Tape::from_pulses(pulses))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stretch_before_the_first_edge_is_not_tape_and_each_edge_closes_a_pulse() {
        let mut r = TapeRecorder::default();
        r.mic(1000, true); // first edge: starts the tape
        r.mic(1600, false); // closes a high pulse of 600
        r.mic(2000, true); // closes a low pulse of 400
        assert_eq!(r.pulses, vec![(600, true), (400, false)]);
    }

    #[test]
    fn a_write_that_leaves_the_level_alone_is_not_an_edge() {
        let mut r = TapeRecorder::default();
        r.mic(10, true);
        r.mic(20, true);
        r.mic(30, false);
        assert_eq!(r.pulses, vec![(20, true)]);
    }

    #[test]
    fn a_level_held_for_minutes_is_cut_to_one_second() {
        let mut r = TapeRecorder::default();
        r.mic(0, true);
        r.mic(500_000_000, false);
        assert_eq!(r.pulses, vec![(MAX_HOLD_TSTATES, true)]);
    }

    #[test]
    fn durations_are_converted_to_the_tape_clock_without_drift() {
        let mut r = TapeRecorder::default();
        r.mic(0, true);
        let mut now = 0;
        for i in 0..1000u64 {
            now += 1710;
            r.mic(now, i % 2 == 1);
        }
        let tape = r.to_tape(3_500_000).unwrap();
        let total = tape.total_cycles();
        let raw: u64 = r.pulses.iter().map(|p| p.0).sum();
        let expected = raw * TAPE_CLOCK_HZ / 3_500_000;
        assert!(total.abs_diff(expected) <= 1, "{total} vs {expected}");
    }

    #[test]
    fn nothing_recorded_gives_no_tape() {
        assert!(TapeRecorder::default().to_tape(3_500_000).is_none());
    }
}
