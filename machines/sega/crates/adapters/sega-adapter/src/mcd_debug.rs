//! The Mega-CD for the debugger: its chips' registers and its memories (the sub-CPU is in `lib.rs`).

use super::sub_side;
use adapter_api::{AddressSpaceInfo, ChipSnapshot};
use genesis::Genesis;

/// The memories: name, address bits. They are shown as stored: `word-ram` holds in 1M mode the two banks one after the other.
const SPACES: [(&str, u8); 5] = [
    ("prg-ram", 19),
    ("word-ram", 18),
    ("backup-ram", 13),
    ("cdc-ram", 14),
    ("wave-ram", 16),
];

pub(super) fn spaces(machine: &Genesis) -> Vec<AddressSpaceInfo> {
    sub_side(machine).map_or_else(Vec::new, |_| {
        SPACES
            .iter()
            .map(|&(name, bits)| AddressSpaceInfo {
                name: name.to_string(),
                addr_width_bits: bits,
                bank_context: Vec::new(),
            })
            .collect()
    })
}

pub(super) fn read_space(machine: &Genesis, space: &str, at: u64) -> Option<u8> {
    let side = sub_side(machine)?;
    let bytes = match space {
        "prg-ram" => side.prg_ram(),
        "word-ram" => side.word_ram(),
        "backup-ram" => side.backup_ram(),
        "cdc-ram" => side.cdc_ram(),
        "wave-ram" => side.wave_ram(),
        _ => return None,
    };
    Some(bytes[at as usize % bytes.len()])
}

pub(super) fn chips(machine: &Genesis) -> Vec<ChipSnapshot> {
    sub_side(machine).map_or_else(Vec::new, |side| {
        side.chip_dumps()
            .into_iter()
            .map(|(id, fields)| ChipSnapshot::new(id, fields))
            .collect()
    })
}
