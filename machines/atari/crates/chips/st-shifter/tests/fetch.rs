//! The picture window and the borders of a line (src/fetch.rs): rules fitted to Hatari's border sweeps.

use st_shifter::{LEFT_BYTES, LINE_BYTES, RIGHT_BYTES, Shifter};

/// A shifter at the start of a 50 Hz frame, with the sync mode at 50 Hz.
fn frame() -> Shifter {
    let mut s = Shifter::new(true);
    s.begin_frame();
    s
}

fn lines_to(s: &mut Shifter, last: u16) {
    for l in 1..=last {
        s.line_boundary(l);
    }
}

fn write(s: &mut Shifter, line: u16, clock: u64, reg: u32, value: u8) {
    s.set_line_start(0);
    s.set_line(line);
    s.write_at(reg, false, value as u16, clock);
}

const SYNC: u32 = 0xFF_820A;
const RES: u32 = 0xFF_8260;

#[test]
fn the_picture_of_a_50_hz_frame_starts_at_line_63_and_ends_at_263() {
    let mut s = frame();
    lines_to(&mut s, 62);
    assert!(!s.fetch().fetching(62));
    s.line_boundary(63);
    assert!(s.fetch().fetching(63));
    lines_to_from(&mut s, 64, 262);
    assert!(s.fetch().fetching(262));
    s.line_boundary(263);
    assert!(!s.fetch().fetching(263));
    assert_eq!(s.fetch().bytes_before(263), 200 * LINE_BYTES);
}

fn lines_to_from(s: &mut Shifter, from: u16, last: u16) {
    for l in from..=last {
        s.line_boundary(l);
    }
}

#[test]
fn a_60_hz_line_before_the_picture_opens_the_top_border() {
    let mut s = frame();
    lines_to(&mut s, 32);
    // 60 Hz is written during line 33 and 50 Hz is back during line 34.
    s.line_boundary(33);
    write(&mut s, 33, 100, SYNC, 0);
    s.line_boundary(34);
    write(&mut s, 34, 100, SYNC, 2);
    assert!(
        s.fetch().fetching(34),
        "the picture starts at 34 when line 34 begins in 60 Hz"
    );
    lines_to_from(&mut s, 35, 262);
    assert!(s.fetch().fetching(262));
    // 229 lines in all: 34 to 262; line 34 began in 60 Hz, so its fetch started at the 60 Hz point: one word more.
    s.line_boundary(263);
    assert_eq!(s.fetch().bytes_before(263), 229 * LINE_BYTES + 2);
}

#[test]
fn a_60_hz_line_just_before_line_63_misses_the_picture() {
    let mut s = frame();
    lines_to(&mut s, 61);
    s.line_boundary(62);
    write(&mut s, 62, 100, SYNC, 0);
    s.line_boundary(63);
    write(&mut s, 63, 100, SYNC, 2);
    lines_to_from(&mut s, 64, 300);
    assert!(!s.fetch().fetching(100));
    assert_eq!(s.fetch().bytes_before(300), 0);
}

#[test]
fn a_60_hz_line_at_the_end_of_the_picture_opens_the_bottom_border() {
    let mut s = frame();
    lines_to(&mut s, 262);
    // Line 262 begins and writes 60 Hz; line 263 begins in 60 Hz: not the end of a 50 Hz picture.
    write(&mut s, 262, 100, SYNC, 0);
    s.line_boundary(263);
    write(&mut s, 263, 100, SYNC, 2);
    assert!(s.fetch().fetching(263), "the 50 Hz end check saw 60 Hz");
    lines_to_from(&mut s, 264, 300);
    assert!(s.fetch().fetching(300));
}

#[test]
fn high_resolution_at_clock_370_and_low_again_opens_the_right_border() {
    let mut s = frame();
    lines_to(&mut s, 100);
    write(&mut s, 100, 364, RES, 2);
    write(&mut s, 100, 372, RES, 0);
    s.line_boundary(101);
    assert_eq!(s.fetch().borders(100), (false, true));
    assert_eq!(
        s.fetch().bytes_before(101),
        (100 - 63) * LINE_BYTES + LINE_BYTES + RIGHT_BYTES
    );
}

#[test]
fn the_sync_sequence_50_60_50_around_clock_372_opens_the_right_border() {
    let mut s = frame();
    lines_to(&mut s, 100);
    write(&mut s, 100, 372, SYNC, 0);
    write(&mut s, 100, 380, SYNC, 2);
    s.line_boundary(101);
    assert_eq!(s.fetch().borders(100), (false, true));
    assert_eq!(
        s.fetch().bytes_before(101),
        (100 - 63) * LINE_BYTES + LINE_BYTES + RIGHT_BYTES
    );
    // Four clocks earlier or later it does not.
    for first in [364u64, 368, 376] {
        let mut s = frame();
        lines_to(&mut s, 100);
        write(&mut s, 100, first, SYNC, 0);
        write(&mut s, 100, first + 8, SYNC, 2);
        s.line_boundary(101);
        assert_eq!(
            s.fetch().borders(100),
            (false, false),
            "60 Hz from clock {first}"
        );
    }
}

#[test]
fn sixty_hz_at_the_60_hz_end_point_ends_the_fetch_a_word_early() {
    let mut s = frame();
    lines_to(&mut s, 100);
    // 60 Hz from clock 100 to the end of the line: the fetch ends at the 60 Hz point (370), one word short.
    write(&mut s, 100, 100, SYNC, 0);
    s.line_boundary(101);
    assert_eq!(s.fetch().borders(100), (false, false));
    assert_eq!(
        s.fetch().bytes_before(101),
        (100 - 63) * LINE_BYTES + LINE_BYTES - 2
    );
}

#[test]
fn high_resolution_over_the_line_boundary_opens_the_left_border() {
    let mut s = frame();
    lines_to(&mut s, 100);
    write(&mut s, 100, 508, RES, 2);
    s.line_boundary(101);
    write(&mut s, 101, 4, RES, 0);
    s.line_boundary(102);
    assert_eq!(s.fetch().borders(101), (true, false));
    assert_eq!(
        s.picture_line(101),
        Some(((101 - 63) * LINE_BYTES, true)),
        "the visible picture starts {LEFT_BYTES} bytes into the line's data"
    );
    assert_eq!(
        s.fetch().bytes_before(102),
        (101 - 63) * LINE_BYTES + LINE_BYTES + LEFT_BYTES
    );
}

#[test]
fn a_hostile_register_storm_stays_bounded() {
    let mut s = frame();
    for l in 1..=312u16 {
        s.line_boundary(l);
        for c in 0..600u64 {
            write(
                &mut s,
                l,
                c,
                if c % 2 == 0 { SYNC } else { RES },
                (c % 4) as u8,
            );
        }
    }
    assert!(s.fetch().bytes_before(312) < 313 * 400);
}

/// The mono monitor's picture is 400 lines of 80 bytes from line 34 whatever the sync mode and resolution writes say: it has
/// no borders to open and no 50/60 Hz choice.
#[test]
fn the_mono_picture_is_a_fixed_window_without_borders() {
    let mut s = Shifter::new(true);
    s.set_mono(true);
    s.begin_frame();
    lines_to(&mut s, 33);
    assert!(!s.fetch().fetching(33));
    s.line_boundary(34);
    // The sequences that open the colour borders do nothing here.
    write(&mut s, 34, 4, RES, 0);
    write(&mut s, 34, 8, RES, 2);
    write(&mut s, 34, 100, SYNC, 0);
    assert!(s.fetch().fetching(34));
    assert_eq!(s.current_borders(), (false, false));
    lines_to_from(&mut s, 35, 433);
    assert!(s.fetch().fetching(433));
    s.line_boundary(434);
    assert!(!s.fetch().fetching(434));
    assert_eq!(s.fetch().bytes_before(434), 400 * 80);
}
