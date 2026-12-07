//! AGA sprite widths against the reference core (fact A10): `scenarios/gen_sprite_probe.py --wide N` makes the probe, `run_probe.py PROBE.s
//! --compare-frame --ours --model A1200 --ks kick40068.A1200 --chip 4 --slow 0 --fast 2` leaves the reference's canvas as
//! `target/amiga/<probe>.puae.ppm` and the program as `<probe>.adf` (the boot disk). Skipped unless `KS1200` names the Kickstart 3.1 image and the files exist.
//! Only the rows above `rows` are compared: below them the reference keeps reading data past VSTOP (it never fetches the next control block of a
//! 32 or 64-bit sprite), which the hardware does not do (fact A10).
use amiga::{Amiga, Config};
use std::path::Path;

fn read_ppm(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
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

fn compare(probe: &str, rows: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(want), Ok(adf)) = (
        std::env::var("KS1200"),
        std::fs::read(root.join(format!("{probe}.puae.ppm"))),
        std::fs::read(root.join(format!("{probe}.adf"))),
    ) else {
        eprintln!("skipped: no KS1200, reference picture or disk for {probe}");
        return;
    };
    let (w, h, want) = read_ppm(&want);
    let mut m = Amiga::new(Config::a1200(std::fs::read(ks).unwrap())).unwrap();
    m.insert_disk_loaded(0, adf).expect("insert the boot disk");
    while m.frames() < 700 && m.stopped().is_none() {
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
            i / w < rows && (0..3).any(|c| g[c].abs_diff(want[i * 3 + c]) > 6)
        })
        .count();
    assert_eq!(bad, 0, "{probe}: {bad} pixels differ above row {rows}");
}

#[test]
fn p70_wide1() {
    compare("p70_wide1", 115);
}

#[test]
fn p70_wide2() {
    compare("p70_wide2", 115);
}

#[test]
fn p70_wide4() {
    compare("p70_wide4", 84);
}

/// 16-bit sprites from the left border (HSTART $70 on): clipped to the display window, and shown with BRDSPRT and ECSENA (fact S12). The rows
/// below 200 are the probe's plane memory past its data, which the reference leaves as it was.
#[test]
fn p75_clip() {
    compare("p75_clip", 200);
}

#[test]
fn p75_brdsprt() {
    compare("p75_brdsprt", 200);
}
