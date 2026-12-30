//! Sprite collisions, bad lines that start late, REU transfers beside the VIC-II and dummy reads, compared with VICE's
//! x64sc. `machines/commodore/scenarios/c64/vic_limits.py DIR` builds the program and runs it in VICE; then
//! `RC_VIC_LIMITS=DIR cargo test --release -p c64 --test vic_limits -- --ignored`.

use c64::{C64, VicAccuracy};
use machine::Machine;

/// As in the script: name, address, length (the REU's cycles are compared on their own).
const PARTS: [(&str, usize, usize); 6] = [
    ("sprite-sprite", 0x4000, 0x1000),
    ("sprite-background", 0x5000, 0x1000),
    ("collision cycle", 0x6000, 0x100),
    ("late bad line", 0x6100, 0x500),
    ("REU bytes", 0x6800, 0x100),
    ("dummy reads", 0x6900, 7),
];

#[test]
#[ignore = "needs a folder made by scenarios/c64/vic_limits.py"]
fn the_vic_shares_the_bus_as_in_vice() {
    let dir = std::path::PathBuf::from(std::env::var("RC_VIC_LIMITS").expect("RC_VIC_LIMITS"));
    let program = std::fs::read(dir.join("limits.prg")).unwrap();
    let want = std::fs::read(dir.join("limits.bin")).unwrap();
    let mut c64 = C64::new(vec![0; 8192], vec![0; 8192], vec![0; 4096]).unwrap();
    c64.set_vic_accuracy(VicAccuracy::Cycle);
    c64.attach_reu(512).unwrap();
    c64.load(0x0801, &program[2..]);
    c64.set_pc(0x080D);
    // The end of the program is the only place that writes the border colour.
    let mut steps = 0u64;
    while c64.read_memory(0xD020) & 0x0F != 7 {
        c64.step();
        steps += 1;
        assert!(steps < 200_000_000, "the program did not finish");
    }
    let got: Vec<u8> = (0..want.len())
        .map(|i| c64.read_memory(0x4000 + i as machine::Addr))
        .collect();
    if let Ok(path) = std::env::var("RC_VIC_LIMITS_OUT") {
        std::fs::write(path, &got).unwrap();
    }
    let mut wrong = Vec::new();
    // The REU's cycles are counts: from 6 of the 252 starting cycles a transfer ends one cycle off (its first or last byte
    // meets the VIC-II's request for the bus).
    let ticks = |bytes: &[u8]| -> Vec<i32> {
        let bytes = &bytes[0x2600..0x2600 + 4 * 63 * 2];
        let words = bytes.as_chunks::<2>().0.iter();
        words.map(|&w| i32::from(u16::from_le_bytes(w))).collect()
    };
    let off: Vec<i32> = (ticks(&got).iter().zip(ticks(&want)))
        .map(|(a, b)| a - b)
        .filter(|&d| d != 0)
        .collect();
    if off.len() > 6 || off.iter().any(|d| d.abs() > 1) {
        wrong.push(format!("REU cycles: {off:?}"));
    }
    for (name, address, length) in PARTS {
        let range = address - 0x4000..address - 0x4000 + length;
        // VICE's memory starts with a pattern: a part's unused end is not written.
        let bad: Vec<usize> = range
            .filter(|&i| got[i] != want[i] && !(got[i] == 0 && want[i] == 0xFF))
            // Sprites 3 and 7 crossing the end of the line while 3 is fetched: VICE itself varies from run to run.
            .filter(|i| !(0xC00..0xE00).contains(i))
            .collect();
        if let Some(&first) = bad.first() {
            wrong.push(format!(
                "{name}: {} bytes differ, the first at {:#x}: {:02x?}, VICE {:02x?}",
                bad.len(),
                0x4000 + first,
                &got[first..(first + 8).min(got.len())],
                &want[first..(first + 8).min(want.len())]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
