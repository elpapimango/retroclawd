//! The NTSC machine: frame length, clock, canvas and the clock chip's second (facts I17-I19).
use amiga::{Amiga, Config, Region};

fn ntsc() -> Amiga {
    // a ROM of zeros runs ORI.B #0,D0 for ever: a steady load for counting clocks
    let mut cfg = Config::a500(vec![0u8; 262_144]);
    cfg.region = Region::Ntsc;
    Amiga::new_unhashed(cfg).unwrap()
}

fn clocks_of_a_frame(m: &mut Amiga) -> u64 {
    while m.frames() < 2 {
        m.step();
    }
    let start = m.frames();
    let mut n = 0u64;
    while m.frames() == start {
        n += u64::from(m.step());
    }
    n
}

#[test]
fn an_ntsc_frame_is_262_or_263_lines_and_the_cpu_clock_is_7159090() {
    let mut m = ntsc();
    assert_eq!(m.clock_and_frame(), (7_159_090, 119_664));
    let n = clocks_of_a_frame(&mut m);
    // 263 lines of 227.5 colour clocks, two CPU clocks each, give 119 664; an instruction of 8 clocks may overshoot
    assert!((119_664..119_664 + 8).contains(&n), "{n}");
}

#[test]
fn the_ntsc_canvas_is_720_by_242() {
    let m = ntsc();
    assert_eq!(m.frame_size(), (720, 242));
    assert_eq!(m.frame().len(), 720 * 242);
}

#[test]
fn the_pal_machine_keeps_its_canvas_and_clock() {
    let m = Amiga::new_unhashed(Config::a500(vec![0u8; 262_144])).unwrap();
    assert_eq!(m.frame_size(), (720, 287));
    assert_eq!(m.clock_and_frame(), (7_093_790, 142_102));
}
