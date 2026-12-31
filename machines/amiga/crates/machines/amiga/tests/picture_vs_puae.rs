//! The picture modes against the reference core (facts V1-V10): each probe from `scenarios/gen_picture_probe.py` shows random bitplane data in one
#![allow(non_snake_case)]
//! mode; `scenarios/run_probe.py PROBE.s --compare-frame --ours` leaves the reference's canvas as `target/amiga/<probe>.puae.ppm` and the program
//! as `<probe>.payload.bin`. Here the program is injected after Kickstart's start-up (KS = Kickstart 1.3) and the canvas compared pixel by pixel
//! with the same tolerance as `compare_frame.py` (6 per channel: the reference's colour curve). Skipped when a file is missing.
use amiga::{Amiga, Config};
use std::path::Path;

fn read_ppm(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
    // "P6\nW H\n255\n" then the pixels
    let mut it = bytes.splitn(4, |&b| b == b'\n');
    it.next();
    let dims = String::from_utf8_lossy(it.next().unwrap()).to_string();
    it.next();
    let (w, h) = dims.split_once(' ').unwrap();
    (
        w.parse().unwrap(),
        h.parse().unwrap(),
        it.next().unwrap().to_vec(),
    )
}

fn compare(probe: &str, frames: u64) {
    compare_on(probe, frames, "KS", Config::a500);
}

/// `compare` with the Kickstart the variable `ks` names, on the machine `config` builds.
fn compare_on(probe: &str, frames: u64, ks: &str, config: fn(Vec<u8>) -> Config) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(want), Ok(code)) = (
        std::env::var(ks),
        std::fs::read(root.join(format!("{probe}.puae.ppm"))),
        std::fs::read(root.join(format!("{probe}.payload.bin"))),
    ) else {
        eprintln!("skipped: no KS, reference picture or program for {probe}");
        return;
    };
    let (w, h, want) = read_ppm(&want);
    let mut m = Amiga::new(config(std::fs::read(ks).unwrap())).unwrap();
    // the probe's disk, as the reference had it: Kickstart's start-up leaves other display registers behind without one
    if let Ok(adf) = std::fs::read(root.join(format!("{probe}.adf"))) {
        m.insert_disk_loaded(0, adf).unwrap();
    }
    while m.frames() < 250 {
        m.run_frame();
    }
    m.inject_program(0x30000, &code, 0x7_F000);
    while m.frames() < frames && m.stopped().is_none() {
        m.run_frame();
    }
    assert!(m.stopped().is_none(), "{:?}", m.stopped());
    assert_eq!(m.frame_size(), (w, h), "{probe}: canvas size");
    let got = m.frame();
    let bad = got
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let g = [(**p >> 16) as u8, (**p >> 8) as u8, **p as u8];
            (0..3).any(|c| g[c].abs_diff(want[i * 3 + c]) > 6)
        })
        .count();
    assert_eq!(bad, 0, "{probe}: {bad} pixels differ");
}

macro_rules! picture {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        fn $name() {
            compare(stringify!($name), 450);
        }
    )*};
}

picture!(
    p40_lores5,
    p40_hires4,
    p40_hires2,
    p40_lores_scroll,
    p40_hires_scroll,
    p40_hs_0007,
    p40_hs_0008,
    p40_hs_000F,
    p40_hs_0070,
    p40_hs_0080,
    p40_w_00D0,
    p40_h38,
    p40_h38s,
    p40_hires_scroll2,
    p61_h40,
    p41_dualpf,
    p41_dualpf_pri,
    p41_dualpf_hires,
    p41_dual_scroll,
    p41_dual_pri_values,
    p42_ham,
    p42_ham5,
    p42_ham_scroll,
    p43_ehb,
    p44_interlace,
    p75_right,
);

/// Super-hires on the A500 Plus (fact V14; `KS204` = the Kickstart 2.04 image, the references made with `--model A500PLUS`).
macro_rules! shres_picture {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        fn $name() {
            compare_on(stringify!($name), 450, "KS204", Config::a500_plus);
        }
    )*};
}

shres_picture!(p81_shres1, p81_shres2, p82_shres_scroll, p83_shres_lace);

/// Bitplane scan doubling on the A1200 (fact A11; `KS1200` = the Kickstart 3.1 image, the references made with `--model A1200`).
macro_rules! scan_double_picture {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        fn $name() {
            compare_on(stringify!($name), 450, "KS1200", Config::a1200);
        }
    )*};
}

scan_double_picture!(p84_bscan, p84b_bscan);

/// A programmable screen mode on the A1200 (facts V25-V28). The reference shows a fixed window of it whose place varies, ours the part the
/// program does not blank: `step` columns of the reference are one of ours, its pixel (0, 0) is ours at `(x0, y0)`. `edge` is how many
/// pixels at the border of the reference's window it leaves undrawn.
fn compare_programmed(probe: &str, step: usize, x0: isize, y0: isize, edge: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(want), Ok(code)) = (
        std::env::var("KS1200"),
        std::fs::read(root.join(format!("{probe}.puae.ppm"))),
        std::fs::read(root.join(format!("{probe}.payload.bin"))),
    ) else {
        eprintln!("skipped: no KS1200, reference picture or program for {probe}");
        return;
    };
    let (w, h, want) = read_ppm(&want);
    let config = Config::a1200(std::fs::read(ks).unwrap());
    let mut m = Amiga::new(config.clone()).unwrap();
    if let Ok(adf) = std::fs::read(root.join(format!("{probe}.adf"))) {
        m.insert_disk_loaded(0, adf).unwrap();
    }
    while m.frames() < 250 {
        m.run_frame();
    }
    m.inject_program(0x30000, &code, 0x7_F000);
    while m.frames() < 448 && m.stopped().is_none() {
        m.run_frame();
    }
    // the mode survives a save state
    let state = m.save_state().unwrap();
    let mut m = Amiga::new(config).unwrap();
    m.load_state(&state).unwrap();
    m.run_frame();
    m.run_frame();
    assert!(m.stopped().is_none(), "{:?}", m.stopped());
    let (gw, gh) = m.frame_size();
    let got = m.frame();
    let (mut bad, mut compared) = (0, 0);
    for y in 0..h {
        for x in (0..w).step_by(step) {
            let (gx, gy) = (x0 + (x / step) as isize, y0 + y as isize);
            if gx < 0 || gy < 0 || gx >= gw as isize || gy >= gh as isize {
                continue;
            }
            let p = got[gy as usize * gw + gx as usize];
            let at = (y * w + x) * 3;
            let g = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
            compared += 1;
            if (0..3).any(|c| g[c].abs_diff(want[at + c]) > 6) {
                bad += 1;
            }
        }
    }
    assert!(compared > 80_000, "{probe}: {compared} pixels compared");
    assert_eq!(bad, edge, "{probe}: pixels that differ");
}

#[test]
fn programmable_modes_show_the_references_pixels() {
    compare_programmed("p90_prod_hires", 2, 8, 15, 0);
    compare_programmed("p91_prod_shres", 1, 16, 15, 0);
    compare_programmed("p92_dblpal_hires", 2, 0, 15, 0);
    // the reference cuts the first line and the last two columns of its window
    compare_programmed("p93_super72_hires", 1, 66, -21, 870);
    // and here two lines at the top and the last one
    compare_programmed("p94_prod_lace", 2, 8, -57, 960);
}

// Fact V17 (hires with DDFSTRT $38) is closed by V18: the fetch count follows the span DDFSTOP - DDFSTRT rounded up to whole blocks (`p40_h38*`, `p61_h40`).

/// The Kickstart 2.04 insert-disk screen after 500 frames (`KS204` = the 2.04 image; `target/amiga/k2.ppm` from `capture_amiga_puae.py A500
/// kick37175.A500 --frames 500 --out-frame k2.png`, converted): hires on the first line of text, so it needs V1.
#[test]
fn kickstart_204_screen_equals_the_reference() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(want)) = (std::env::var("KS204"), std::fs::read(root.join("k2.ppm"))) else {
        eprintln!("skipped: no KS204 or reference picture");
        return;
    };
    let (w, h, want) = read_ppm(&want);
    let mut m = Amiga::new(Config::a500(std::fs::read(ks).unwrap())).unwrap();
    while m.frames() < 500 {
        m.run_frame();
    }
    assert_eq!(m.frame_size(), (w, h));
    let bad = m
        .frame()
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let g = [(**p >> 16) as u8, (**p >> 8) as u8, **p as u8];
            (0..3).any(|c| g[c].abs_diff(want[i * 3 + c]) > 6)
        })
        .count();
    assert_eq!(bad, 0, "{bad} pixels differ");
}
