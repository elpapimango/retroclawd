//! DIWHIGH (fact V19): on the ECS and AGA chips the upper bits of the display window come from it once it is written, and a write of
//! DIWSTRT or DIWSTOP puts the OCS rules back (V8 of the start 0, V8 of the stop the inverse of V7).
use agnus::bitplane::Bitplane;

fn window(diwstrt: u16, diwstop: u16) -> Bitplane {
    let mut b = Bitplane::new();
    b.write_diwstrt(diwstrt);
    b.write_diwstop(diwstop);
    b
}

#[test]
fn without_diwhigh_the_stop_line_gets_v8_from_the_inverse_of_v7() {
    let b = window(0x0181, 0x0281);
    assert_eq!(b.v_window(), (1, 0x102));
}

#[test]
fn diwhigh_gives_the_vertical_bits_of_start_and_stop() {
    // Kickstart 3.1 blanks the window with DIWSTRT $0181, DIWSTOP $0281 and DIWHIGH $2000: lines 1 to 2, so nothing is fetched until the
    // real window is set.
    let mut b = window(0x0181, 0x0281);
    b.write_diwhigh(0x2000);
    assert_eq!(b.v_window(), (1, 2));
    // V10-V8 of the stop in bits 10-8, of the start in bits 2-0.
    b.write_diwhigh(0x2000 | 0x0100 | 0x0001);
    assert_eq!(b.v_window(), (0x101, 0x102));
}

#[test]
fn diwhigh_gives_h8_of_start_and_stop() {
    let mut b = window(0x2C81, 0x2CC1);
    assert_eq!(b.h_window(), (0x81, 0x1C1));
    b.write_diwhigh(0x0020); // H8 of the start set, of the stop clear
    assert_eq!(b.h_window(), (0x181, 0xC1));
}

#[test]
fn a_write_of_diwstrt_or_diwstop_drops_diwhigh() {
    let mut b = window(0x0181, 0x0281);
    b.write_diwhigh(0x2000);
    b.write_diwstop(0x0281);
    assert_eq!(b.v_window(), (1, 0x102));
    b.write_diwhigh(0x2000);
    b.write_diwstrt(0x0181);
    assert_eq!(b.v_window(), (1, 0x102));
}
