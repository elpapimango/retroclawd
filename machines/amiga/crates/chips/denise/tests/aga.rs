//! The AGA palette and plane count (facts A1, A2).
use denise::Denise;

fn aga() -> Denise {
    let mut d = Denise::new();
    d.set_aga(true);
    d
}

#[test]
fn a_loct_clear_write_copies_the_high_nibbles_into_the_low_ones() {
    let mut d = aga();
    d.write_color(1, 0x0F7);
    assert_eq!(d.rgb_of(1), [0x00, 0xFF, 0x77]);
}

#[test]
fn a_loct_write_sets_only_the_low_nibbles() {
    let mut d = aga();
    d.write_color(1, 0x0F7);
    d.write_bplcon3(0x0C00 | 0x0200);
    d.write_color(1, 0x123);
    assert_eq!(d.rgb_of(1), [0x01, 0xF2, 0x73]);
}

#[test]
fn the_bank_bits_name_the_block_of_thirty_two() {
    let mut d = aga();
    d.write_bplcon3(0x0C00 | 3 << 13);
    d.write_color(2, 0xABC);
    assert_eq!(d.rgb_of(3 * 32 + 2), [0xAA, 0xBB, 0xCC]);
    assert_eq!(d.rgb_of(2), [0, 0, 0]);
}

#[test]
fn a_twelve_bit_chip_ignores_the_bank_and_loct() {
    let mut d = Denise::new();
    d.write_bplcon3(0x0C00 | 3 << 13);
    d.write_color(2, 0xABC);
    assert_eq!(d.color(2), 0xABC);
}

/// The first pixel of plane 1 that shows, in hires pixels, for a fetch of `words` words that completes at colour clock `cc`.
fn first_pixel(bplcon0: u16, bplcon1: u16, words: usize, cc: u16) -> usize {
    let mut d = aga();
    d.write_color(1, 0xFFF);
    d.write_bplcon0(bplcon0);
    d.write_bplcon1(bplcon1);
    d.start_line();
    // the line's pixels are numbered from colour clock 0
    let mut px = Vec::new();
    for at in 0..cc + 60 {
        if at == cc {
            let mut data = vec![0u16; words];
            data[0] = 0x8000;
            d.feed_bitplane_words(0, &data);
            d.group_complete(cc);
        }
        px.extend(d.colour_clock([true; 4]));
    }
    px.iter()
        .position(|p| *p == [0xFF; 3])
        .expect("the pixel shows")
}

#[test]
fn a_wide_fetch_starts_on_a_multiple_of_its_width_whenever_it_ends() {
    // fact A13: 64 bits of lores pixels are 128 hires pixels
    let starts: Vec<usize> = (20..52).map(|cc| first_pixel(0x1200, 0, 4, cc)).collect();
    assert!(
        starts.iter().all(|s| s % 128 == starts[0] % 128),
        "{starts:?}"
    );
    for (cc, s) in (20..52).zip(&starts) {
        assert!((4 * cc..4 * cc + 140).contains(s), "{cc}: {s}");
    }
}

#[test]
fn the_extra_scroll_bits_move_by_16_and_32_and_by_half_a_lores_pixel() {
    let cc = 21;
    let at = |bplcon0, scroll, words| first_pixel(bplcon0, scroll, words, cc);
    let width = 128;
    let base = at(0x1200, 0, 4);
    for (scroll, hires_pixels) in [
        (0x0001, 2),
        (0x000F, 30),
        (0x0400, 32),
        (0x0800, 64),
        (0x0C0F, 126),
    ] {
        let moved = at(0x1200, scroll, 4);
        assert_eq!((moved + width - base) % width, hires_pixels, "{scroll:04x}");
    }
    // half a lores pixel is one hires pixel: it shows in hires and not in lores
    assert_eq!(at(0x1200, 0x0200, 4), base);
    assert_eq!(at(0x9200, 0x0200, 4), at(0x9200, 0, 4) + 1);
    // the even planes' bits do not move plane 1
    assert_eq!(at(0x1200, 0xF0F0, 4), base);
}

/// The palette entries of a line with sprites 0 and 1, whose first pixel is lores pixel 11: one entry a super-hires pixel.
fn sprite_line(bplcon3: u16, bplcon4: u16, ctl: u16, attached: bool) -> Vec<u8> {
    let mut d = aga();
    for n in 0..=255u16 {
        d.write_bplcon3(0x0C00 | (n >> 5) << 13);
        d.write_color(usize::from(n & 31), (n & 15) << 8 | (n >> 4) << 4);
    }
    d.write_bplcon3(0x0C00 | bplcon3);
    d.write_bplcon4(bplcon4);
    d.write_bplcon0(0x0040);
    for n in 0..2 {
        d.write_sprite(n, 0, 5);
        d.write_sprite(n, 1, ctl | if attached && n == 1 { 0x80 } else { 0 });
        d.write_sprite(n, 3, 0);
        d.write_sprite(n, 2, 0x8000);
    }
    if !attached {
        d.write_sprite(0, 1, ctl); // sprite 0 is disarmed: sprite 1 shows
    }
    d.start_line();
    (0..12)
        .flat_map(|_| d.colour_clock_shres([true; 8]))
        .map(|[r, g, _]| (r >> 4) | (g & 0xF0))
        .collect()
}

#[test]
fn sprites_use_their_banks_pixel_sizes_and_fine_positions() {
    // fact A15: (BPLCON3, BPLCON4, SPRxCTL, attached) and what shows: first super-hires pixel, length, entry
    for (con3, con4, ctl, attached, at, len, entry) in [
        (0x0040, 0x11, 0x00, false, 44, 4, 17u8),
        (0x0000, 0x11, 0x00, false, 44, 2, 17),
        (0x0080, 0x23, 0x10, false, 46, 2, 0x31),
        (0x00C0, 0x23, 0x19, false, 51, 1, 0x31),
        (0x0040, 0x2F, 0x08, true, 45, 4, 0xF5),
    ] {
        let line = sprite_line(con3, con4, ctl, attached);
        let shown: Vec<usize> = (0..line.len()).filter(|i| line[*i] != 0).collect();
        assert_eq!(
            shown,
            (at..at + len).collect::<Vec<_>>(),
            "{con3:04x} {con4:02x} {ctl:02x}"
        );
        assert_eq!(line[at], entry);
    }
}
