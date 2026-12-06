//! AGA fetch widths (fact A9): FMODE bits 1-0 make each plane fetch 16, 32 or 64 bits at a time. A fetch block is as long as the colour clocks
//! the fetched pixels last (lores 8, 16, 32; hires 8, 8, 16) and the count of blocks follows V18's rule with that length: blocks from DDFSTRT
//! through the first one starting at or after DDFSTOP. Measured: Workbench 3.0's hires screen (FMODE 3, DDF $38-$D8, BPL1MOD 72, rows of
//! 160 bytes) takes 88 bytes a row = 11 fetches of 8 bytes.
use agnus::bitplane::Bitplane;

fn plane0_fetches(hires: bool, fmode: u16, strt: u16, stop: u16) -> Vec<(u16, u8)> {
    let mut b = Bitplane::new();
    b.set_aga(true);
    b.write_fmode(fmode);
    b.bplcon0 = if hires { 0xA200 } else { 0x2200 };
    b.ddfstrt = strt;
    b.ddfstop = stop;
    b.diwstrt = 0x2C81;
    b.diwstop = 0xF4C1;
    b.start_line(0x2C);
    let mut v = Vec::new();
    for hpos in 0..227 {
        if let Some(f) = b.fetch(hpos, |_| 0).filter(|f| f.plane == 0) {
            v.push((hpos, f.n));
        }
    }
    v
}

#[test]
fn hires_64_bit_fetch_matches_workbench_3_0() {
    let f = plane0_fetches(true, 3, 0x38, 0xD8);
    assert_eq!(f.len(), 11, "eleven fetches of 8 bytes = 88 bytes a row");
    assert!(f.iter().all(|&(_, n)| n == 4), "four words each");
    assert_eq!(f[1].0 - f[0].0, 16, "one block every 16 colour clocks");
}

#[test]
fn lores_fetch_blocks_scale_with_the_width() {
    for (fmode, words, len) in [(0, 1u8, 8u16), (1, 2, 16), (2, 2, 16), (3, 4, 32)] {
        let f = plane0_fetches(false, fmode, 0x38, 0xD0);
        assert!(f.iter().all(|&(_, n)| n == words), "fmode {fmode}");
        assert_eq!(f[1].0 - f[0].0, len, "fmode {fmode}");
        let span: u16 = 0xD0 - 0x38;
        assert_eq!(f.len() as u16, span.div_ceil(len) + 1, "fmode {fmode}");
    }
}

#[test]
fn a_wide_fetch_reads_consecutive_words_and_advances_the_pointer_by_all_of_them() {
    let mut b = Bitplane::new();
    b.set_aga(true);
    b.write_fmode(3);
    b.bplcon0 = 0xA200;
    b.ddfstrt = 0x38;
    b.ddfstop = 0x38;
    b.diwstrt = 0x2C81;
    b.diwstop = 0xF4C1;
    b.write_bplpt(0, true, 0);
    b.write_bplpt(0, false, 0x1000);
    b.start_line(0x2C);
    let mut got = None;
    for hpos in 0..227 {
        let f = b.fetch(hpos, |a| (a & 0xFFFF) as u16);
        if got.is_none() {
            got = f.filter(|f| f.plane == 0);
        }
    }
    let f = got.unwrap();
    assert_eq!(f.n, 4);
    assert_eq!(f.words, [0x1000, 0x1002, 0x1004, 0x1006]);
}
