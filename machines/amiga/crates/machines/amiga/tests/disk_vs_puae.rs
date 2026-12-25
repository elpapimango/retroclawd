//! Floppy timing and the raw track against the reference core's captures (facts F1, F2, F8, F9; probes p32 and p34).
//! Needs `KS` and the probes built and run by `scenarios/run_probe.py` (target/amiga/p32_disk_read.{adf,payload.bin,puae.ram},
//! p34_disk_timing.{...}); skipped without them. The tolerances are the spread of the reference's own runs (facts F2, F3, F9).
use amiga::{Amiga, Config};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga")
}

/// Runs a probe in this machine the way run_probe.py does (the probe's own disk in DF0, code injected after Kickstart start-up, at frame
/// `start`).
fn run_ours(name: &str, start: u64, frames: u64) -> Option<(Vec<u8>, Vec<u8>)> {
    let ks = std::env::var("KS").ok()?;
    let code = std::fs::read(root().join(format!("{name}.payload.bin"))).ok()?;
    let adf = std::fs::read(root().join(format!("{name}.adf"))).ok()?;
    let reference = std::fs::read(root().join(format!("{name}.puae.ram"))).ok()?;
    let mut m = Amiga::new(Config::a500(std::fs::read(ks).ok()?)).unwrap();
    m.insert_disk_loaded(0, adf).unwrap();
    while m.frames() < start {
        m.run_frame();
    }
    m.inject_program(0x30000, &code, 0x7_F000);
    while m.frames() < frames {
        m.run_frame();
    }
    Some((m.chip_ram().to_vec(), reference))
}

fn word(r: &[u8], at: usize) -> u32 {
    u32::from(r[at]) << 8 | u32::from(r[at + 1])
}

/// A CIA timer stamp { TB, TA } at `at` as elapsed E clock ticks.
fn stamp(r: &[u8], at: usize) -> u64 {
    u64::from(0xFFFF - word(r, at)) * 65536 + u64::from(0xFFFF - word(r, at + 2))
}

#[test]
fn drive_timing_matches_the_reference() {
    // The start frame shifts the probe against the CIA timers: from 252 and 255 a stamp falls on a borrow (issue #236).
    std::thread::scope(|s| {
        for start in [250, 252, 255] {
            s.spawn(move || check_drive_timing(start));
        }
    });
}

fn check_drive_timing(start: u64) {
    let Some((ours, theirs)) = run_ours("p34_disk_timing", start, 1100) else {
        eprintln!("skipped: no KS or probe artefacts");
        return;
    };
    for r in [&ours, &theirs] {
        assert_eq!(
            &r[0x40000..0x40004],
            &[0x60, 0x0D, 0xF0, 0x0D],
            "the probe finished"
        );
    }
    // layout: PRA (selected, motor off), stamp, PRA (motor on), stamp (at /RDY), PRA, then 8 index stamps
    for k in 0..3 {
        assert_eq!(
            word(&ours, 0x40004 + 6 * k),
            word(&theirs, 0x40004 + 6 * k),
            "PRA read {k}"
        );
    }
    let spin = |r: &[u8]| (stamp(r, 0x4000C) - stamp(r, 0x40006)) * 5;
    let (a, b) = (spin(&ours), spin(&theirs));
    assert!(
        a.abs_diff(b) <= 1000,
        "spin-up {a} against {b} colour clocks"
    );
    let index = |r: &[u8], i: usize| stamp(r, 0x40012 + 4 * i);
    for (name, r) in [("ours", &ours), ("reference", &theirs)] {
        for i in 0..7 {
            let period = (index(r, i + 1) - index(r, i)) * 5;
            assert!(
                period.abs_diff(709_408) <= 40,
                "{name}, start {start}: index period {period}"
            );
        }
    }
}

/// The sectors of a raw capture (8192 words at $60000) by number: the 8704 bits from two words before each sync pair.
fn sectors(ram: &[u8]) -> std::collections::BTreeMap<u32, Vec<bool>> {
    let bits: Vec<bool> = ram[0x60000..0x64000]
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 != 0))
        .collect();
    let pair: Vec<bool> = (0..32)
        .map(|i| (0x4489_4489u32 >> (31 - i)) & 1 != 0)
        .collect();
    let mut out = std::collections::BTreeMap::new();
    for i in 32..bits.len().saturating_sub(8704) {
        if bits[i..i + 32] == pair[..] {
            let info = &bits[i + 32..i + 96];
            let v = (0..16).fold(0u32, |a, k| {
                a << 2 | u32::from(info[1 + 2 * k]) << 1 | u32::from(info[33 + 2 * k])
            });
            out.entry(v >> 8 & 0xFF)
                .or_insert_with(|| bits[i - 32..i - 32 + 8704].to_vec());
        }
    }
    out
}

#[test]
fn the_raw_track_is_the_references_bit_for_bit() {
    let Some((ours, theirs)) = run_ours("p32_disk_read", 250, 1100) else {
        eprintln!("skipped: no KS or probe artefacts");
        return;
    };
    let (a, b) = (sectors(&ours), sectors(&theirs));
    assert_eq!(a.len(), 11, "all 11 sectors in our capture");
    assert_eq!(b.len(), 11, "all 11 sectors in the reference's capture");
    for (n, bits) in &a {
        assert!(bits == &b[n], "sector {n} differs");
    }
}
