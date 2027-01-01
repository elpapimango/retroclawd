//! The register write log of the debug build (`--log-writes`): which chip register was written, with what, and where
//! the beam was. A machine keeps one, pushes each write into it, and the host empties it after every frame.

pub mod reads;

use serde::{Deserialize, Serialize};

/// Writes kept until the host takes them; more in one frame than any machine can make.
const CAPACITY: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The chip, as an index into the machine's chip names.
    pub chip: u8,
    /// The raster line; `None` where the machine cannot say.
    pub line: Option<u16>,
    /// The position within the line, in the unit the machine documents; `None` where it cannot say.
    pub cycle: Option<u32>,
    pub address: u32,
    pub value: u32,
}

#[derive(Debug, Clone, Default)]
pub struct WriteLog {
    mask: u64,
    entries: Vec<Entry>,
}

impl WriteLog {
    /// Logs the chips named in `wanted` (`all` means every one) out of the machine's `chips`; none switches it off.
    pub fn enable(&mut self, chips: &[&str], wanted: &[String]) -> Result<(), String> {
        let mut mask = 0;
        for name in wanted {
            if name == "all" {
                mask = u64::MAX;
                continue;
            }
            let index = chips.iter().position(|c| c == name).ok_or_else(|| {
                format!(
                    "no chip \"{name}\" to log here (chips: {}, or all)",
                    chips.join(", ")
                )
            })?;
            mask |= 1 << index;
        }
        self.mask = mask;
        self.entries.clear();
        Ok(())
    }

    pub fn wants(&self, chip: u8) -> bool {
        self.mask & (1 << chip) != 0
    }

    #[inline]
    pub fn push(
        &mut self,
        chip: u8,
        line: impl Into<Option<u16>>,
        cycle: Option<u32>,
        address: u32,
        value: u32,
    ) {
        if self.wants(chip) && self.entries.len() < CAPACITY {
            self.entries.push(Entry {
                chip,
                line: line.into(),
                cycle,
                address,
                value,
            });
        }
    }

    pub fn take(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.entries)
    }
}

/// Where the beam is, to tell the line of any other clock from it.
#[derive(Debug, Clone, Copy)]
pub struct Beam {
    pub line: u16,
    /// The clock at which that line began.
    pub start: u64,
    pub line_clocks: u64,
    /// Lines in a frame.
    pub lines: u64,
}

impl Beam {
    /// The line at `clock` and the clocks since it began.
    pub fn at(&self, clock: u64) -> (u16, u32) {
        let (length, lines) = (self.line_clocks.max(1) as i64, self.lines.max(1) as i64);
        let past = clock as i64 - self.start as i64;
        let line = (i64::from(self.line) + past.div_euclid(length)).rem_euclid(lines);
        (line as u16, past.rem_euclid(length) as u32)
    }
}

/// A log of a machine that runs its processors in turns: each side of the machine has one, in the same clock, and
/// [`ClockLog::merge`] puts the writes back in the order they happened.
#[derive(Debug, Clone, Default)]
pub struct ClockLog {
    log: WriteLog,
    /// The clock of each entry of `log`.
    clocks: Vec<u64>,
}

impl ClockLog {
    /// As [`WriteLog::enable`].
    pub fn enable(&mut self, chips: &[&str], wanted: &[String]) -> Result<(), String> {
        self.log.enable(chips, wanted)?;
        self.clocks.clear();
        Ok(())
    }

    #[inline]
    pub fn push(&mut self, chip: u8, clock: u64, address: u32, value: u32) {
        if self.log.wants(chip) {
            self.log.push(chip, None, None, address, value);
            // the log may be full
            self.clocks.resize(self.log.entries.len(), clock);
        }
    }

    /// Turns the clocks of the entries, which count another rate than the other side's, into `times / per` of them.
    pub fn rescale(&mut self, times: u64, per: u64) {
        for clock in &mut self.clocks {
            *clock = (u128::from(*clock) * u128::from(times) / u128::from(per)) as u64;
        }
    }

    /// Empties the logs: every entry, in order of time and with its place on the screen.
    pub fn merge(logs: &mut [&mut ClockLog], beam: Beam) -> Vec<Entry> {
        let mut entries: Vec<(u64, Entry)> = logs
            .iter_mut()
            .flat_map(|side| {
                std::mem::take(&mut side.clocks)
                    .into_iter()
                    .zip(side.log.take())
            })
            .collect();
        entries.sort_by_key(|&(clock, _)| clock);
        entries
            .into_iter()
            .map(|(clock, entry)| {
                let (line, cycle) = beam.at(clock);
                Entry {
                    line: Some(line),
                    cycle: Some(cycle),
                    ..entry
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sides_come_out_in_order_of_time_with_their_lines() {
        let all = ["all".to_string()];
        let mut sides = [ClockLog::default(), ClockLog::default()];
        for side in &mut sides {
            side.push(0, 1, 0, 0);
            side.enable(&["a", "b"], &all).unwrap();
        }
        let [main, sound] = &mut sides;
        // line 1 began at clock 1000
        main.push(0, 1005, 1, 1);
        main.push(0, 1100, 2, 2);
        sound.push(1, 899, 3, 3);
        sound.push(1, 1050, 4, 4);
        let beam = Beam {
            line: 1,
            start: 1000,
            line_clocks: 100,
            lines: 262,
        };
        let seen: Vec<_> = ClockLog::merge(&mut [main, sound], beam)
            .iter()
            .map(|e| (e.address, e.line.unwrap(), e.cycle.unwrap()))
            .collect();
        // clock 899 is in the last line of the frame before
        assert_eq!(seen, [(3, 261, 99), (1, 1, 5), (4, 1, 50), (2, 2, 0)]);
        assert!(ClockLog::merge(&mut [main, sound], beam).is_empty());
    }

    #[test]
    fn only_the_wanted_chips_are_kept_and_unknown_names_list_the_chips() {
        let chips = ["vdp", "psg"];
        let mut log = WriteLog::default();
        log.push(0, 1, None, 2, 3);
        assert!(log.take().is_empty(), "off until enabled");
        log.enable(&chips, &["psg".to_string()]).unwrap();
        log.push(0, 1, None, 2, 3);
        log.push(1, 4, Some(5), 6, 7);
        assert_eq!(log.take().len(), 1);
        assert_eq!(
            log.enable(&chips, &["sid".to_string()]).unwrap_err(),
            "no chip \"sid\" to log here (chips: vdp, psg, or all)"
        );
    }
}
