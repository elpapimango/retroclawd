//! One rule of the picture per test, with tiles and tables of our own.

use capcom_1942::Capcom1942;
use std::collections::BTreeMap;

fn regions() -> BTreeMap<String, Vec<u8>> {
    let mut r: BTreeMap<String, Vec<u8>> = [
        ("maincpu", 0x20000),
        ("audiocpu", 0x4000),
        ("gfx1", 0x2000),
        ("gfx2", 0xC000),
        ("gfx3", 0x10000),
        ("palproms", 0x300),
        ("charprom", 0x100),
        ("tileprom", 0x100),
        ("sprprom", 0x100),
        ("irqprom", 0x100),
    ]
    .into_iter()
    .map(|(n, len)| (n.to_string(), vec![0u8; len]))
    .collect();
    // the main CPU stays where it is
    r.get_mut("maincpu").unwrap()[..2].copy_from_slice(&[0x18, 0xFE]);
    // colour n shows as red from its low nibble and green from its high one
    for n in 0..256 {
        r.get_mut("palproms").unwrap()[n] = (n & 15) as u8;
        r.get_mut("palproms").unwrap()[256 + n] = (n >> 4) as u8;
    }
    // the lookup tables hand the pixel value through
    for i in 0..256 {
        for table in ["charprom", "tileprom", "sprprom"] {
            r.get_mut(table).unwrap()[i] = (i & 15) as u8;
        }
    }
    r
}

/// The level of a 4-bit colour gun (A24).
fn level(n: u8) -> u8 {
    [0x0E, 0x1F, 0x43, 0x8F]
        .iter()
        .enumerate()
        .filter(|(bit, _)| n & (1 << bit) != 0)
        .map(|(_, w)| w)
        .sum()
}

fn rgb(colour: u8) -> [u8; 3] {
    [level(colour & 15), level(colour >> 4), 0]
}

/// The picture after a whole frame, read at raster coordinates (x 0-255, y 16-239).
fn draw(m: &mut Capcom1942) -> impl Fn(usize, usize) -> [u8; 3] + use<> {
    let mut frames = 0;
    while frames < 2 {
        frames += usize::from(m.step().1);
    }
    let (w, h, data) = m.render_rgb();
    assert_eq!((w, h, data.len()), (224, 256, 224 * 256 * 3));
    move |x, y| {
        let at = ((255 - x) * 224 + (y - 16)) * 3;
        [data[at], data[at + 1], data[at + 2]]
    }
}

#[test]
fn text_pixels_decode_and_0_is_transparent() {
    let mut r = regions();
    // tile 1, row 0: pixel 0 = 2 (high bit only), pixel 1 = 1, pixel 4 = 3
    r.get_mut("gfx1").unwrap()[16] = 0b0100_1000;
    r.get_mut("gfx1").unwrap()[17] = 0b1000_1000;
    let mut m = Capcom1942::new(&r).unwrap();
    m.bus.fg_ram[2 * 32 + 3] = 1;
    let at = draw(&mut m);
    let y = 16;
    assert_eq!(at(24, y), rgb(0x82));
    assert_eq!(at(25, y), rgb(0x81));
    assert_eq!(at(28, y), rgb(0x83));
    assert_eq!(at(26, y), rgb(0x00), "transparent: the background shows");
}

#[test]
fn background_scrolls_and_flips() {
    let mut r = regions();
    // tile 1: only its first pixel set, in the plane of the high bit
    r.get_mut("gfx2").unwrap()[32] = 0x80;
    let mut m = Capcom1942::new(&r).unwrap();
    // column 3, row 2 (raster y 32-47)
    m.bus.bg_ram[3 * 32 + 2] = 1;
    let at = draw(&mut m);
    assert_eq!(at(48, 32), rgb(4));
    assert_eq!(at(49, 32), rgb(0));
    m.bus.scroll = 8;
    assert_eq!(draw(&mut m)(40, 32), rgb(4));
    m.bus.scroll = 0;
    m.bus.bg_ram[3 * 32 + 16 + 2] = 0x20;
    assert_eq!(draw(&mut m)(63, 32), rgb(4), "flipped in x");
    m.bus.bg_ram[3 * 32 + 16 + 2] = 0x40;
    assert_eq!(draw(&mut m)(48, 47), rgb(4), "flipped in y");
    m.bus.bg_ram[3 * 32 + 16 + 2] = 0;
    m.bus.palette_bank = 2;
    assert_eq!(draw(&mut m)(48, 32), rgb(0x24), "the palette bank");
}

/// Sprite tile `code` with its top left pixel set to value `v`.
fn sprite_pixel(r: &mut BTreeMap<String, Vec<u8>>, code: usize, v: u8) {
    let g = r.get_mut("gfx3").unwrap();
    g[code * 64] = ((v & 1) << 7) | ((v >> 1 & 1) << 3);
    g[0x8000 + code * 64] = ((v >> 2 & 1) << 7) | ((v >> 3 & 1) << 3);
}

fn sprite(m: &mut Capcom1942, i: usize, entry: [u8; 4]) {
    m.bus.sprite_ram[i * 4..i * 4 + 4].copy_from_slice(&entry);
}

#[test]
fn sprite_pixels_decode_and_15_is_transparent() {
    let mut r = regions();
    sprite_pixel(&mut r, 2, 0x0D);
    sprite_pixel(&mut r, 4, 0x0F);
    let mut m = Capcom1942::new(&r).unwrap();
    sprite(&mut m, 0, [2, 0, 100, 50]);
    sprite(&mut m, 1, [4, 0, 100, 80]);
    let at = draw(&mut m);
    assert_eq!(at(50, 100), rgb(0x4D));
    assert_eq!(at(80, 100), rgb(0));
}

#[test]
fn tall_sprites_show_their_tiles_and_do_not_wrap_past_255() {
    let mut r = regions();
    for code in 0..4 {
        sprite_pixel(&mut r, code, code as u8 + 1);
    }
    let mut m = Capcom1942::new(&r).unwrap();
    // two tiles high; the code's low bit is dropped
    sprite(&mut m, 0, [3, 0x40, 100, 50]);
    // at y 250 nothing may come round to the top
    sprite(&mut m, 1, [0, 0xC0, 250, 80]);
    let at = draw(&mut m);
    assert_eq!(at(50, 100), rgb(0x43));
    assert_eq!(at(50, 116), rgb(0x44));
    assert_eq!(at(80, 16), rgb(0));
}

#[test]
fn the_earlier_entry_wins_and_the_list_splits_at_line_128() {
    let mut r = regions();
    sprite_pixel(&mut r, 1, 1);
    sprite_pixel(&mut r, 2, 2);
    let mut m = Capcom1942::new(&r).unwrap();
    sprite(&mut m, 3, [1, 0, 60, 10]);
    sprite(&mut m, 4, [2, 0, 60, 10]);
    // entries 16-23 show above the middle only, 24-31 below only
    sprite(&mut m, 16, [1, 0, 60, 40]);
    sprite(&mut m, 17, [1, 0, 200, 40]);
    sprite(&mut m, 24, [2, 0, 60, 70]);
    sprite(&mut m, 25, [2, 0, 200, 70]);
    let at = draw(&mut m);
    assert_eq!(at(10, 60), rgb(0x41));
    assert_eq!((at(40, 60), at(40, 200)), (rgb(0x41), rgb(0)));
    assert_eq!((at(70, 60), at(70, 200)), (rgb(0), rgb(0x42)));
}

#[test]
fn flip_screen_turns_the_picture_round() {
    let mut r = regions();
    sprite_pixel(&mut r, 1, 1);
    let mut m = Capcom1942::new(&r).unwrap();
    sprite(&mut m, 0, [1, 0, 60, 10]);
    m.bus.control = 0x80;
    assert_eq!(draw(&mut m)(255 - 10, 255 - 60), rgb(0x41));
}

/// Fact A26: the picture is taken whole at line 240, so text written while the beam passes it is not shown in part.
#[test]
fn a_write_in_the_middle_of_the_picture_shows_whole() {
    let mut r = regions();
    // text tile 1: value 1 all over
    r.get_mut("gfx1").unwrap()[16..32].fill(0xF0);
    let mut m = Capcom1942::new(&r).unwrap();
    let step_to = |m: &mut Capcom1942, line: u16| {
        while m.line() != line {
            m.step();
        }
    };
    step_to(&mut m, 120);
    for row in 10..20 {
        m.bus.fg_ram[row * 32] = 1;
    }
    // drawn at line 240: what is written and flipped after it waits for the next picture
    step_to(&mut m, 241);
    m.bus.fg_ram[10 * 32] = 0;
    m.bus.control = 0x80;
    step_to(&mut m, 0);
    let (_, _, data) = m.render_rgb();
    let at = |y: usize| {
        let at = (255 * 224 + (y - 16)) * 3;
        [data[at], data[at + 1], data[at + 2]]
    };
    assert_eq!(at(79), rgb(0));
    for y in 80..160 {
        assert_eq!(at(y), rgb(0x81), "line {y}");
    }
}

/// Fact A22: turned round, the list splits two lines further up.
#[test]
fn flip_screen_moves_the_split_of_the_sprite_list() {
    let mut r = regions();
    // tiles 1 and 2 with values 1 and 2 in the left pixel of every row
    for row in 0..16 {
        let g = r.get_mut("gfx3").unwrap();
        g[64 + row * 2] = 0x80;
        g[128 + row * 2] = 0x08;
    }
    let mut m = Capcom1942::new(&r).unwrap();
    sprite(&mut m, 16, [1, 0, 120, 40]);
    sprite(&mut m, 24, [2, 0, 120, 40]);
    let at = draw(&mut m);
    assert_eq!((at(40, 128), at(40, 129)), (rgb(0x41), rgb(0x42)));
    m.bus.control = 0x80;
    let at = draw(&mut m);
    let turned = |y: usize| at(255 - 40, 255 - y);
    assert_eq!((turned(126), turned(127)), (rgb(0x41), rgb(0x42)));
}
