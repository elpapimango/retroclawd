//! Picture modes: hires, dual playfield, hold-and-modify, extra-half-brite and scroll (facts V1-V8).
use denise::{Denise, expand};

/// A Denise with palette entry n = n * $111 (n < 16) and the rest distinct.
fn denise(bplcon0: u16) -> Denise {
    let mut d = Denise::new();
    for i in 0..32u16 {
        let n = i & 15;
        d.write_color(
            i as usize,
            if i < 16 {
                n * 0x111
            } else {
                0x0F00 | (n * 0x10)
            },
        );
    }
    d.write_bplcon0(bplcon0);
    d.start_line();
    d
}

/// The colours of `clocks` colour clocks (four pixels each) after a group completes at colour clock 0.
fn run(d: &mut Denise, clocks: usize) -> Vec<[u8; 3]> {
    (0..clocks)
        .flat_map(|_| d.colour_clock([true; 4]))
        .collect()
}

fn rgb(c12: u16) -> [u8; 3] {
    expand(c12)
}

#[test]
fn hires_places_four_pixels_per_colour_clock_from_the_ddf_start() {
    let mut d = denise(0x9200); // hires, one plane
    d.feed_bitplane_word(0, 0b1010_0000_0000_0000);
    d.group_complete(0);
    let px = run(&mut d, 3);
    // the group starts at hires pixel 6: pixels 0-5 background, 6 set, 7 clear, 8 set, 9 clear
    assert!(px[..6].iter().all(|c| *c == rgb(0)));
    assert_eq!(px[6], rgb(0x111));
    assert_eq!(px[7], rgb(0));
    assert_eq!(px[8], rgb(0x111));
    assert_eq!(px[9], rgb(0));
}

#[test]
fn a_lores_pixel_is_two_hires_pixels_wide() {
    let mut d = denise(0x1200);
    d.feed_bitplane_word(0, 0b1000_0000_0000_0000);
    d.group_complete(0);
    let px = run(&mut d, 3);
    assert_eq!(
        (px[5], px[6], px[7], px[8]),
        (rgb(0), rgb(0x111), rgb(0x111), rgb(0))
    );
}

#[test]
fn dual_playfield_maps_odd_planes_to_playfield_one_and_even_to_two() {
    // two planes, dual playfield: plane 1 is playfield 1 (colours 1-7), plane 2 is playfield 2 (colours 9-15)
    let mut d = denise(0x2600);
    d.feed_bitplane_word(0, 0b1000_0000_0000_0000);
    d.feed_bitplane_word(1, 0b0100_0000_0000_0000);
    d.group_complete(0);
    let px = run(&mut d, 3);
    assert_eq!(px[6], rgb(0x111), "plane 1 alone: playfield 1 colour 1");
    assert_eq!(px[8], rgb(0x999), "plane 2 alone: playfield 2 colour 9");
}

#[test]
fn playfield_two_in_front_when_pf2pri_is_set() {
    for (bplcon2, want) in [(0x0000u16, 0x111u16), (0x0040, 0x999)] {
        let mut d = denise(0x2600);
        d.write_bplcon2(bplcon2);
        d.feed_bitplane_word(0, 0x8000);
        d.feed_bitplane_word(1, 0x8000);
        d.group_complete(0);
        let px = run(&mut d, 3);
        assert_eq!(px[6], rgb(want), "bplcon2 {bplcon2:04x}");
    }
}

#[test]
fn ham_modifies_one_channel_per_pixel_and_holds_the_rest() {
    // six planes, hold-and-modify: the top two planes (5, 6) choose, the low four are the value
    let mut d = denise(0x6A00);
    // pixel 0: control 00 colour 5 (0x555); pixel 1: 01 blue = 2; pixel 2: 10 red = 9; pixel 3: 11 green = 7
    let words: [[u8; 4]; 6] = [
        // bits of data, one per plane: (plane 1..4 data bit 0..3, plane 5 = control bit 0, plane 6 = control bit 1)
        [1, 0, 1, 1], // data bit 0
        [0, 1, 0, 1], // data bit 1
        [1, 0, 0, 1], // data bit 2
        [0, 0, 1, 0], // data bit 3
        [0, 1, 0, 1], // control bit 0 (plane 5)
        [0, 0, 1, 1], // control bit 1 (plane 6)
    ];
    for (p, bits) in words.iter().enumerate() {
        let w = bits
            .iter()
            .enumerate()
            .fold(0u16, |w, (i, b)| w | u16::from(*b) << (15 - i));
        d.feed_bitplane_word(p as u8, w);
    }
    d.group_complete(0);
    let px = run(&mut d, 4);
    // lores pixels are drawn twice: pixel k is hires pixels 6 + 2k and 7 + 2k
    assert_eq!(px[6], [0x55, 0x55, 0x55], "set from palette entry 5");
    assert_eq!(px[8], [0x55, 0x55, 0x22], "blue = 2, red and green held");
    assert_eq!(px[10], [0x99, 0x55, 0x22], "red = 9");
    assert_eq!(px[12], [0x99, 0x77, 0x22], "green = 7");
}

#[test]
fn ehb_halves_the_base_colour_for_index_32_to_63() {
    let mut d = denise(0x6200);
    // only plane 6 set: index 32 = palette entry 0 halved; planes 1 and 6: index 33 = entry 1 halved
    d.feed_bitplane_word(5, 0xC000);
    d.feed_bitplane_word(0, 0x4000);
    d.group_complete(0);
    let px = run(&mut d, 4);
    assert_eq!(px[6], [0, 0, 0]);
    // entry 1 is $111 -> 1 >> 1 = 0 per channel
    assert_eq!(px[8], [0, 0, 0]);
    let mut d = denise(0x6200);
    d.write_color(3, 0x0ACE);
    d.feed_bitplane_word(5, 0x8000);
    d.feed_bitplane_word(0, 0x8000);
    d.feed_bitplane_word(1, 0x8000);
    d.group_complete(0);
    let px = run(&mut d, 4);
    assert_eq!(px[6], [(0xA >> 1) * 17, (0xC >> 1) * 17, (0xE >> 1) * 17]);
}

#[test]
fn scroll_works_in_hires_with_two_pixels_a_unit_and_three_bits() {
    // BPLCON1 odd-plane scroll 3: the group starts six hires pixels later; the unit is a lores pixel in both resolutions
    let mut d = denise(0x9200);
    d.write_bplcon1(0x0003);
    d.feed_bitplane_word(0, 0x8000);
    d.group_complete(0);
    let px = run(&mut d, 4);
    assert_eq!(px[12], rgb(0x111));
    assert_eq!(px[6], rgb(0));
    // a fourth bit is not a hires scroll bit: 8 behaves as 0
    let mut d = denise(0x9200);
    d.write_bplcon1(0x0008);
    d.feed_bitplane_word(0, 0x8000);
    d.group_complete(0);
    let px = run(&mut d, 2);
    assert_eq!(px[6], rgb(0x111));
}

/// A wide fetch (AGA, fact A9) hands Denise two or four words a plane at once; they shift out one after the other without a gap.
#[test]
fn a_two_word_group_shifts_out_32_pixels_in_order() {
    let mut d = Denise::new();
    d.write_bplcon0(0x8000 | 0x1000); // hires, one plane
    d.write_color(1, 0x0FFF);
    d.start_line();
    d.feed_bitplane_words(0, &[0x8000, 0x0001]);
    d.group_complete(0x40);
    let mut bits = Vec::new();
    for _ in 0..200 {
        for px in d.colour_clock([true; 4]) {
            bits.push(px != [0, 0, 0]);
        }
    }
    let first = bits.iter().position(|&b| b).expect("pixel 0 of word 0");
    assert!(
        bits[first + 31],
        "the last bit of the second word, 31 pixels later"
    );
    assert!(!bits[first + 1..first + 31].iter().any(|&b| b));
}
