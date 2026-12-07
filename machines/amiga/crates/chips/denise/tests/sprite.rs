use denise::sprite::X_OFFSET;
use denise::{Denise, expand};

const WHITE: u16 = 0xFFF;

fn line(d: &mut Denise, ccs: usize, display: bool) -> Vec<[u8; 3]> {
    d.start_line();
    let mut out = Vec::new();
    for _ in 0..ccs {
        for p in d.colour_clock([display; 4]) {
            out.push(p);
        }
    }
    out
}

fn arm(d: &mut Denise, n: usize, hstart: u16, a: u16, b: u16, ctl_extra: u16) {
    d.write_sprite(n, 0, (hstart >> 1) | 0x5000);
    d.write_sprite(n, 1, ctl_extra | (hstart & 1) | 0x6000);
    d.write_sprite(n, 3, b);
    d.write_sprite(n, 2, a);
}

/// The raster pixel (4 per colour clock, lores doubled) of lores pixel `px`.
fn at(out: &[[u8; 3]], px: i32) -> [u8; 3] {
    out[(px * 2) as usize]
}

#[test]
fn a_sprite_draws_16_lores_pixels_at_its_horizontal_position() {
    let mut d = Denise::new();
    d.write_color(0, 0x000);
    d.write_color(17, 0xF00);
    arm(&mut d, 0, 100, 0xFFFF, 0x0000, 0);
    let out = line(&mut d, 80, false);
    let red = expand(0xF00);
    let first = (0..160).find(|&p| at(&out, p) == red).unwrap();
    assert_eq!(first, 100 + X_OFFSET);
    assert_eq!((first..160).take_while(|&p| at(&out, p) == red).count(), 16);
}

#[test]
fn sprite_colours_come_from_the_pair_s_four_registers() {
    let mut d = Denise::new();
    for (i, c) in [
        (17, 0x100),
        (18, 0x200),
        (19, 0x300),
        (21, 0x400),
        (22, 0x500),
        (23, 0x600),
    ] {
        d.write_color(i, c);
    }
    arm(&mut d, 0, 40, 0x8000, 0x4000, 0); // pixel 0: colour 1 (DATA is bit 0), pixel 1: colour 2 (DATB is bit 1)
    arm(&mut d, 3, 60, 0xC000, 0xC000, 0); // sprite 3 uses registers 21-23: colour 3 = 23
    let out = line(&mut d, 80, false);
    assert_eq!(at(&out, 40 + X_OFFSET), expand(0x100));
    assert_eq!(at(&out, 41 + X_OFFSET), expand(0x200));
    assert_eq!(at(&out, 60 + X_OFFSET), expand(0x600));
}

#[test]
fn an_attached_pair_makes_four_bit_colours_from_register_16() {
    let mut d = Denise::new();
    d.write_color(16 + 9, 0xABC);
    // sprite 0: DATA bit 0 = 1; sprite 1: DATB bit set gives bit 3: value 1001 = 9; attach is bit 7 of the odd sprite's SPRxCTL
    arm(&mut d, 0, 50, 0x8000, 0x0000, 0);
    arm(&mut d, 1, 50, 0x0000, 0x8000, 0x80);
    let out = line(&mut d, 60, false);
    assert_eq!(at(&out, 50 + X_OFFSET), expand(0xABC));
}

#[test]
fn the_lower_numbered_sprite_group_is_in_front() {
    let mut d = Denise::new();
    d.write_color(21, 0xF00); // sprite 2: register 16 + 4 + 1
    d.write_color(25, 0x0F0); // sprite 4: register 16 + 8 + 1
    arm(&mut d, 2, 70, 0xFFFF, 0, 0);
    arm(&mut d, 4, 70, 0xFFFF, 0, 0);
    let out = line(&mut d, 80, false);
    assert_eq!(at(&out, 70 + X_OFFSET), expand(0xF00));
}

/// A playfield of one plane set everywhere (colour 1 white) and sprite `n` over it; returns the pixel at lores 72.
fn over_playfield(bplcon2: u16, n: usize) -> [u8; 3] {
    let mut d = Denise::new();
    d.write_bplcon0(0x1200);
    d.write_bplcon2(bplcon2);
    d.write_color(1, WHITE);
    d.write_color(16 + 4 * (n / 2) + 1, 0xF00);
    arm(&mut d, n, 70, 0xFFFF, 0, 0);
    d.start_line();
    let mut px = [[0u8; 3]; 4];
    for cc in 0..80u16 {
        if cc % 8 == 0 {
            d.feed_bitplane_word(0, 0xFFFF);
            d.group_complete(cc);
        }
        let c = d.colour_clock([true; 4]);
        if cc == 36 {
            px = c;
        }
    }
    px[0]
}

#[test]
fn sprite_priority_follows_bplcon2() {
    // a single playfield takes its place among the sprites from PF2P (bits 5-3); PF1P (bits 2-0) changes nothing (fact S10)
    assert_eq!(
        over_playfield(0x00, 0),
        expand(WHITE),
        "PF2P 0: the playfield is in front of every sprite"
    );
    assert_eq!(
        over_playfield(0x08, 0),
        expand(0xF00),
        "PF2P 1: sprites 0 and 1 are in front of it"
    );
    assert_eq!(
        over_playfield(0x08, 2),
        expand(WHITE),
        "PF2P 1: sprite 2 is behind the playfield"
    );
    assert_eq!(
        over_playfield(0x10, 2),
        expand(0xF00),
        "PF2P 2: sprite 2 is in front"
    );
    assert_eq!(
        over_playfield(0x01, 0),
        expand(WHITE),
        "PF1P alone changes nothing"
    );
}

#[test]
fn collisions_set_the_clxdat_bits_selected_by_clxcon() {
    let mut d = Denise::new();
    d.write_bplcon0(0x1200);
    arm(&mut d, 0, 40, 0xFFFF, 0, 0);
    arm(&mut d, 2, 44, 0xFFFF, 0, 0);
    d.write_clxcon(0);
    line(&mut d, 60, false);
    assert_eq!(
        d.read_clxdat() & 0x0200,
        0x0200,
        "sprite 0 to sprite 2 is bit 9"
    );
    assert_eq!(
        d.read_clxdat(),
        0x8000,
        "reading clears the bits; bit 15 stays set"
    );
    // an odd sprite counts only when CLXCON enables it
    let mut d = Denise::new();
    arm(&mut d, 1, 40, 0xFFFF, 0, 0);
    arm(&mut d, 2, 44, 0xFFFF, 0, 0);
    d.write_clxcon(0);
    line(&mut d, 60, false);
    assert_eq!(
        d.read_clxdat() & 0x0200,
        0,
        "sprite 1 is ignored without ENSP1"
    );
    d.write_clxcon(0x1000);
    line(&mut d, 60, false);
    assert_eq!(
        d.read_clxdat() & 0x0200,
        0x0200,
        "sprite 1 counts with ENSP1"
    );
}

/// AGA sprite widths (fact A10): a sprite fetched 32 or 64 bits wide shows 32 or 64 lores pixels, the words left to right.
#[test]
fn a_wide_sprite_draws_one_word_after_another() {
    for (words, wide) in [(2usize, 32), (4, 64)] {
        let mut d = Denise::new();
        d.write_color(0, 0x000);
        d.write_color(17, 0xF00);
        d.write_sprite(0, 0, (100 >> 1) | 0x5000);
        d.write_sprite(0, 1, 0x6000);
        let mut a = [0u16; 4];
        a[words - 1] = 0x8000; // only the first pixel of the last word
        a[0] = 0x8000; // and the first pixel of the first word
        d.write_sprite_wide(0, &a[..words], &[0u16; 4][..words]);
        let out = line(&mut d, 100, false);
        let red = expand(0xF00);
        let lit: Vec<i32> = (0..200).filter(|&p| at(&out, p) == red).collect();
        assert_eq!(
            lit,
            vec![100 + X_OFFSET, 100 + X_OFFSET + wide - 16],
            "{words} words"
        );
    }
}

/// The reference clips a sprite to the horizontal display window unless BPLCON0 ECSENA (bit 0) and BPLCON3 BRDSPRT (bit 1) are both set
/// (fact S12); a clipped sprite does not collide either.
#[test]
fn a_sprite_outside_the_display_window_is_clipped_unless_brdsprt_and_ecsena_are_set() {
    let red = expand(0xF00);
    let lit = |d: &mut Denise, display: bool| {
        d.write_color(0, 0x000);
        d.write_color(17, 0xF00);
        arm(d, 0, 100, 0xFFFF, 0x0000, 0);
        let out = line(d, 80, display);
        (0..160).any(|p| at(&out, p) == red)
    };
    let mut d = Denise::new();
    d.set_sprite_window_clip(true);
    assert!(!lit(&mut d, false), "clipped in the border");
    let mut d = Denise::new();
    d.set_sprite_window_clip(true);
    assert!(lit(&mut d, true), "shown in the window");
    let mut d = Denise::new();
    d.set_sprite_window_clip(true);
    d.write_bplcon0(0x0001);
    d.write_bplcon3(0x0002);
    assert!(
        lit(&mut d, false),
        "BRDSPRT with ECSENA shows it in the border"
    );
    let mut d = Denise::new();
    d.set_sprite_window_clip(true);
    d.write_bplcon3(0x0002);
    assert!(!lit(&mut d, false), "BRDSPRT without ECSENA does not");
    let mut d = Denise::new();
    assert!(lit(&mut d, false), "unclipped by default");
}
