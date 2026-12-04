use agnus::{Beam, Dmacon, Region};

#[test]
fn pal_line_is_227_colour_clocks() {
    let mut b = Beam::new(Region::Pal);
    let ev = b.advance(226);
    assert_eq!((b.hpos(), ev.new_line), (226, 0));
    let ev = b.advance(1);
    assert_eq!((b.hpos(), b.vpos(), ev.new_line), (0, 1, 1));
}

#[test]
fn pal_long_frame_is_313_lines_and_short_312() {
    let mut b = Beam::new(Region::Pal);
    let ev = b.advance(313 * 227);
    assert_eq!((ev.new_line, ev.frame_start, b.vpos()), (313, 1, 0));
    b.write_vposw(0); // LOF cleared: a short frame
    let ev = b.advance(312 * 227);
    assert_eq!((ev.frame_start, b.vpos()), (1, 0));
}

#[test]
fn vposr_reports_chip_id_lof_and_v8() {
    let mut b = Beam::new(Region::Pal);
    assert_eq!(b.vposr(), 0x8000);
    b.advance(260 * 227);
    assert_eq!(b.vposr(), 0x8001);
    assert_eq!(b.vhposr() >> 8, 4); // line 260 = $104: V7-V0 = 4
    assert_eq!(Beam::new(Region::Ntsc).vposr() >> 8 & 0x7F, 0x10);
}

#[test]
fn vhposr_counts_colour_clocks_in_the_low_byte() {
    let mut b = Beam::new(Region::Pal);
    b.advance(219);
    assert_eq!(b.vhposr() & 0xFF, 219);
    b.advance(31);
    assert_eq!(
        b.vhposr(),
        1 << 8 | 23,
        "219 + 31 wraps the 227-clock line to 23 on the next line (probe p10)"
    );
}

#[test]
fn ntsc_lines_alternate_227_and_228() {
    let mut b = Beam::new(Region::Ntsc);
    b.advance(227);
    assert_eq!((b.vpos(), b.hpos()), (1, 0));
    b.advance(227);
    assert_eq!(
        (b.vpos(), b.hpos()),
        (1, 227),
        "line 1 is the 228-clock line"
    );
}

#[test]
fn beam_write_registers_set_the_counters() {
    let mut b = Beam::new(Region::Pal);
    b.write_vhposw(0x2A10);
    b.write_vposw(0x8001);
    assert_eq!((b.vpos(), b.hpos(), b.lof()), (0x12A, 0x10, true));
}

#[test]
fn dmacon_set_clear_semantics() {
    let mut d = Dmacon::new();
    d.write(0x8000 | 0x0200 | 0x0100);
    assert!(d.enabled(0x0100));
    d.write(0x0100);
    assert!(!d.enabled(0x0100));
    d.write(0x8000 | 0x0100);
    d.write(0x0200);
    assert!(!d.enabled(0x0100), "the master enable gates every channel");
    assert_eq!(d.read(true, false) & 0x4000, 0x4000);
}
