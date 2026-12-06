//! Sprites and collisions against the reference core: the probes `p28_sprites.s` (CLXDAT for 19 CLXCON values, attach, BPLCON2 variants) and
//! `p29_*.s` (edge cases) are run in PUAE by `scenarios/run_probe.py` (leaving target/amiga/<probe>.{puae.ram,bin}); here the same program is
//! injected after Kickstart's start-up. Skipped unless `KS` names a Kickstart image and the dump and program exist.
use amiga::{Amiga, Config};
use std::path::Path;

fn run(probe: &str, len: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(want), Ok(code)) = (
        std::env::var("KS"),
        std::fs::read(root.join(format!("{probe}.puae.ram"))),
        std::fs::read(root.join(format!("{probe}.payload.bin"))),
    ) else {
        eprintln!("skipped: no KS, reference dump or program for {probe}");
        return;
    };
    let mut m = Amiga::new(Config::a500(std::fs::read(ks).unwrap())).unwrap();
    while m.frames() < 250 {
        m.run_frame();
    }
    m.inject_program(0x30000, &code, 0x7_F000);
    while m.frames() < 700 && m.stopped().is_none() {
        m.run_frame();
    }
    assert!(m.stopped().is_none(), "{:?}", m.stopped());
    let got = &m.chip_ram()[0x40000..0x40000 + len];
    assert_eq!(
        got,
        &want[0x40000..0x40000 + len],
        "{probe}: CLXDAT table differs"
    );
}

#[test]
fn collision_table_equals_the_reference() {
    run("p28_sprites", 0x60);
}

#[test]
fn single_sprite_tables_equal_the_reference() {
    for n in 0..8 {
        run(&format!("p28_only{n}"), 0x60);
    }
}
