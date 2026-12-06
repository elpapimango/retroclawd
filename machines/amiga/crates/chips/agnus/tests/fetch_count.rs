//! How many words a line fetches (fact V18): hires blocks of eight colour clocks run from DDFSTRT up to and including the first block that
//! starts at or after DDFSTOP, so the count depends only on `DDFSTOP - DDFSTRT` (measured against the reference: bytes a row for a hires
//! screen of four planes).
use agnus::bitplane::Bitplane;

fn words_per_plane(hires: bool, strt: u16, stop: u16) -> usize {
    let mut b = Bitplane::new();
    b.bplcon0 = if hires { 0xC200 } else { 0x4200 };
    b.ddfstrt = strt;
    b.ddfstop = stop;
    b.diwstrt = 0x2C81;
    b.diwstop = 0xF4C1;
    b.start_line(0x2C);
    let mut n = 0;
    for hpos in 0..227 {
        if b.fetch(hpos, |_| 0).is_some_and(|f| f.plane == 0) {
            n += 1;
        }
    }
    n
}

#[test]
fn hires_words_follow_the_span_rounded_up_to_whole_blocks() {
    // (DDFSTRT, DDFSTOP) -> words a plane, as the reference fetches them (80, 84, 80, 80, 76, 80, 80, 76, 72, 76 bytes a row).
    for (strt, stop, words) in [
        (0x38, 0xD0, 40),
        (0x38, 0xD4, 42),
        (0x3C, 0xD0, 40),
        (0x3C, 0xD4, 40),
        (0x40, 0xD0, 38),
        (0x40, 0xD4, 40),
        (0x40, 0xD8, 40),
        (0x44, 0xD0, 38),
        (0x48, 0xD0, 36),
        (0x48, 0xD4, 38),
    ] {
        assert_eq!(
            words_per_plane(true, strt, stop),
            words,
            "DDF {strt:#X}-{stop:#X}"
        );
    }
}

#[test]
fn lores_words_follow_the_same_rule() {
    // Bytes a row of a four-plane lores screen in the reference: 40, 42, 40, 40, 38.
    for (strt, stop, words) in [
        (0x38, 0xD0, 20),
        (0x38, 0xD4, 21),
        (0x3C, 0xD0, 20),
        (0x3C, 0xD4, 20),
        (0x40, 0xD0, 19),
    ] {
        assert_eq!(
            words_per_plane(false, strt, stop),
            words,
            "DDF {strt:#X}-{stop:#X}"
        );
    }
}
