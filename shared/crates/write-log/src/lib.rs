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

#[cfg(test)]
mod tests {
    use super::*;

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
