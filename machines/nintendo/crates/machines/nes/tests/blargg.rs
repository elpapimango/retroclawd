//! blargg's NES test ROMs report through cartridge RAM: `$6001-$6003` hold `DE B0 61` once the result is valid, `$6000` is
//! `$80` while running and the result code afterwards (0 = passed), and the text starts at `$6004`.
//! Needs `RC_ROMS_DIR` (the test-ROM folder, `nes/` inside it); a ROM that is not there is skipped.
//! `BLARGG_ONLY=substring` limits the run, `BLARGG_FRAMES` raises the frame limit.

use std::path::PathBuf;

pub fn run(rom: &[u8], max_frames: u32) -> (u8, String, u32) {
    let mut nes = nes::Nes::from_ines(rom).unwrap();
    for f in 0..max_frames {
        nes.run_frame();
        let w = nes.sys.cart.wram();
        if w[1..4] == [0xDE, 0xB0, 0x61] && w[0] != 0x80 && !(w[0] == 0x81) {
            let text: String = w[4..]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| b as char)
                .collect();
            return (w[0], text, f);
        }
        if w[1..4] == [0xDE, 0xB0, 0x61] && w[0] == 0x81 {
            // the test asks for a reset after 100 ms
            for _ in 0..6 {
                nes.run_frame();
            }
            nes.reset();
        }
    }
    (0xFF, "no result".to_string(), max_frames)
}

fn roms() -> Vec<(String, Vec<u8>)> {
    let Some(dir) = std::env::var_os("RC_ROMS_DIR") else {
        return vec![];
    };
    let dir = PathBuf::from(dir).join("nes");
    let only = std::env::var("BLARGG_ONLY").ok();
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n.ends_with(".nes") && n.contains("__") && !n.starts_with("other"))
                .then(|| (n, e.path()))
        })
        .filter(|(n, _)| only.as_ref().is_none_or(|o| n.contains(o.as_str())))
        .map(|(n, p)| (n, std::fs::read(p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn blargg_roms_report() {
    let frames: u32 = std::env::var("BLARGG_FRAMES")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(1800);
    let list = roms();
    if list.is_empty() {
        eprintln!("RC_ROMS_DIR unset: skipped");
        return;
    }
    let mut failed = 0;
    let mut unexpected = Vec::new();
    for (name, rom) in &list {
        let r = std::panic::catch_unwind(|| run(rom, frames));
        match r {
            Ok((0, _, f)) => println!("PASS {name} ({f} frames)"),
            Ok((code, text, f)) => {
                failed += 1;
                if !KNOWN_FAILURES.iter().any(|k| name.contains(k)) {
                    unexpected.push(name.clone());
                }
                println!(
                    "FAIL {name} code {code:#04x} after {f} frames: {}",
                    text.lines().take(40).collect::<Vec<_>>().join("\n    ")
                );
            }
            Err(_) => {
                failed += 1;
                unexpected.push(name.clone());
                println!("PANIC {name}");
            }
        }
    }
    println!("{} of {} pass", list.len() - failed, list.len());
    assert!(
        unexpected.is_empty(),
        "blargg ROMs that must pass but do not: {unexpected:?}"
    );
}

/// ROMs that do not report through `$6000`; `cpu_timing_test6_shows_passed` judges that one by its screen.
const KNOWN_FAILURES: [&str; 1] = ["cpu_timing_test6"];

/// `cpu_timing_test6` writes its verdict on the screen only. After 3000 frames its picture is "PASSED" (checked by eye and
/// equal to Mesen's in the oracle test); the FNV-1a hash of that frame stands for it.
#[test]
fn cpu_timing_test6_shows_passed() {
    const PASSED_SCREEN: u64 = 0xe4475187bbf509ef;
    let Some(dir) = std::env::var_os("RC_ROMS_DIR") else {
        eprintln!("RC_ROMS_DIR unset: skipped");
        return;
    };
    let path = PathBuf::from(dir).join("nes/cpu_timing_test6__cpu_timing_test.nes");
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("cpu_timing_test6 not found: skipped");
        return;
    };
    let mut nes = nes::Nes::from_ines(&rom).unwrap();
    for _ in 0..3000 {
        nes.run_frame();
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for p in nes.frame_argb() {
        for b in p.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    println!("screen hash {h:#018x}");
    assert_eq!(
        h, PASSED_SCREEN,
        "the test's screen is not the recorded PASSED screen"
    );
}
