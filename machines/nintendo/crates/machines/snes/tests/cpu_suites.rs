//! gilyon/snes-tests (MIT; the prebuilt ROMs from its releases, never committed): the 65C816 test (`cputest-full`, `cputest-basic`) and
//! the SPC700 test (`spctest`). Each runs its tests on screen and ends on "Running tests... Success" with the test count; a
//! failure shows "Failed", the registers and the test number instead (`tests-*.txt` in the release lists every test). The final
//! picture's hash is recorded here, and the same ROMs end on the identical picture in bsnes (checked with `tests/oracle.rs`).
//! The files are looked up in `$RC_ROMS_DIR/snes-gilyon/` (`cputest__cputest-full.sfc` ...) and the test is skipped without them.

use refharness::video_hash;
use std::path::PathBuf;

fn final_picture_hash(rom: &[u8], frames: usize) -> String {
    let sfc = sfc::Sfc::parse(rom).unwrap();
    let mut s = snes::Snes::from_sfc(&sfc);
    for _ in 0..frames {
        s.run_frame();
    }
    let h = s.sys.ppu.frame_height;
    let rgb: Vec<u8> = s.sys.ppu.frame[..256 * h]
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    video_hash(&rgb, 256, h)
}

/// (file, frames to run, hash of the "Success" picture)
const SUITES: [(&str, usize, &str); 3] = [
    (
        "cputest__cputest-basic.sfc",
        1500,
        "a1c9d918ed8c1cb2c431954d1c3ceb475134fc7936ba0e48cc902a21b8af9be1",
    ),
    (
        "cputest__cputest-full.sfc",
        4000,
        "1e092a324c9cd6cc226c099f16bea5dc5483cdd3303bbddf8bb0ff0e8c2c2cc7",
    ),
    (
        "spctest__spctest.sfc",
        1500,
        "ad9f1a09d47e4f6f08e15a4112faba495e6be60d53b946f677f91868c7c94e46",
    ),
];

#[test]
fn the_cpu_test_roms_end_on_success() {
    let Some(dir) = std::env::var_os("RC_ROMS_DIR") else {
        eprintln!("RC_ROMS_DIR unset: skipped");
        return;
    };
    let dir = PathBuf::from(dir).join("snes-gilyon");
    let mut wrong = Vec::new();
    for (file, frames, want) in SUITES {
        let Ok(rom) = std::fs::read(dir.join(file)) else {
            eprintln!("{file} not found: skipped");
            continue;
        };
        let got = final_picture_hash(&rom, frames);
        println!("{file}: {got}");
        if got != want {
            wrong.push(format!("{file}: {got} (want {want})"));
        }
    }
    assert!(wrong.is_empty(), "not the Success picture: {wrong:?}");
}
