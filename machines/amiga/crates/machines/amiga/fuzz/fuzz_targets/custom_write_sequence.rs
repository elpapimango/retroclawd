//! A sequence of (register, value) writes to the custom chips and colour clocks run between them: the machine may stop with a report, never panic.
#![no_main]

use amiga::{Bus, Config};
use libfuzzer_sys::fuzz_target;
use m68k::{FunctionCode, Bus as M68kBus, Size};

fuzz_target!(|data: &[u8]| {
    let mut b = Bus::unchecked(&Config::a500_plus(vec![0u8; 262_144]));
    for c in data.chunks(5) {
        if c.len() < 5 {
            break;
        }
        let reg = u32::from(u16::from_be_bytes([c[0], c[1]]) & 0x1FE);
        let val = u32::from(u16::from_be_bytes([c[2], c[3]]));
        let _ = b.write(0xDFF000 + reg, Size::Word, val, FunctionCode::SUPERVISOR_DATA);
        b.run_colour_clocks(u64::from(c[4]) * 8);
        if b.stop_report().is_some() {
            return;
        }
    }
});
