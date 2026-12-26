//! The board with small programs and tables of our own.

use capcom_1942::{Capcom1942, FRAME_CLOCKS};
use std::collections::BTreeMap;

fn regions() -> BTreeMap<String, Vec<u8>> {
    [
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
    .collect()
}

fn put(r: &mut BTreeMap<String, Vec<u8>>, region: &str, at: usize, bytes: &[u8]) {
    r.get_mut(region).unwrap()[at..at + bytes.len()].copy_from_slice(bytes);
}

fn frames(m: &mut Capcom1942, n: usize) {
    let mut done = 0;
    while done < n {
        done += usize::from(m.step().1);
    }
}

/// `HALT` in a loop with interrupts on; `RST 08h` counts at `E000`, `RST 10h` at `E001`.
fn interrupt_program(r: &mut BTreeMap<String, Vec<u8>>, enable: bool) {
    let ei = if enable { 0xFB } else { 0xF3 };
    put(r, "maincpu", 0, &[0x31, 0x00, 0xF0, 0xC3, 0x40, 0x00]);
    put(r, "maincpu", 0x08, &[0x21, 0x00, 0xE0, 0x34, 0xFB, 0xC9]);
    put(r, "maincpu", 0x10, &[0x21, 0x01, 0xE0, 0x34, 0xFB, 0xC9]);
    put(r, "maincpu", 0x40, &[0xED, 0x46, ei, 0x18, 0xFE]);
}

#[test]
fn the_prom_raises_rst_08_and_10_on_its_lines() {
    let mut r = regions();
    interrupt_program(&mut r, true);
    put(&mut r, "irqprom", 10, &[0x09]);
    put(&mut r, "irqprom", 20, &[0x0A]);
    put(&mut r, "irqprom", 30, &[0x0A]);
    let mut m = Capcom1942::new(&r).unwrap();
    frames(&mut m, 3);
    assert_eq!((m.peek(0xE000), m.peek(0xE001)), (3, 6));
}

#[test]
fn a_masked_interrupt_stays_pending() {
    let mut r = regions();
    interrupt_program(&mut r, false);
    // DI, wait about two frames, then EI
    put(
        &mut r,
        "maincpu",
        0x40,
        &[
            0xED, 0x46, 0xF3, 0x01, 0x00, 0x10, 0x0B, 0x78, 0xB1, 0x20, 0xFB, 0xFB, 0x18, 0xFE,
        ],
    );
    put(&mut r, "irqprom", 10, &[0x09]);
    let mut m = Capcom1942::new(&r).unwrap();
    frames(&mut m, 1);
    assert_eq!(m.peek(0xE000), 0);
    frames(&mut m, 2);
    assert!(m.peek(0xE000) >= 1);
}

#[test]
fn a_frame_is_50304_clocks() {
    let mut m = Capcom1942::new(&regions()).unwrap();
    frames(&mut m, 1);
    let mut clocks = 0;
    loop {
        let (c, end) = m.step();
        clocks += u64::from(c);
        if end {
            break;
        }
    }
    assert_eq!(FRAME_CLOCKS, 50_304);
    assert!(clocks.abs_diff(FRAME_CLOCKS) < 24, "{clocks}");
}

#[test]
fn the_bank_register_maps_16k_and_what_no_rom_fills_reads_ff() {
    let mut r = regions();
    put(&mut r, "maincpu", 0x10000, &[0x11]);
    put(&mut r, "maincpu", 0x14000, &[0x22]);
    r.get_mut("maincpu").unwrap()[0x1C000..].fill(0xFF);
    // for bank in 1, 3: LD A,bank; LD (C806),A; LD A,(8000); LD (E000+n),A
    put(
        &mut r,
        "maincpu",
        0,
        &[
            0x3A, 0x00, 0x80, 0x32, 0x00, 0xE0, 0x3E, 0x01, 0x32, 0x06, 0xC8, 0x3A, 0x00, 0x80,
            0x32, 0x01, 0xE0, 0x3E, 0x03, 0x32, 0x06, 0xC8, 0x3A, 0x00, 0x80, 0x32, 0x02, 0xE0,
            0x18, 0xFE,
        ],
    );
    let mut m = Capcom1942::new(&r).unwrap();
    frames(&mut m, 1);
    assert_eq!(
        [m.peek(0xE000), m.peek(0xE001), m.peek(0xE002)],
        [0x11, 0x22, 0xFF]
    );
}

#[test]
fn inputs_are_active_low_and_the_switches_read_back() {
    let mut m = Capcom1942::new(&regions()).unwrap();
    assert_eq!(
        (0xC000..=0xC004).map(|a| m.peek(a)).collect::<Vec<u8>>(),
        [0xFF, 0xFF, 0xFF, 0xF7, 0xFF]
    );
    for key in ["Start1", "Coin1", "Joy1Right", "Joy1B", "Joy2Up", "Service"] {
        assert!(m.set_key(key, true), "{key}");
    }
    assert!(!m.set_key("Joy1C", true));
    assert_eq!(
        [m.peek(0xC000), m.peek(0xC001), m.peek(0xC002)],
        [0x6E, 0xDE, 0xF7]
    );
    m.set_key("Joy1Right", false);
    assert_eq!(m.peek(0xC001), 0xDF);
    m.set_dips(0x37, 0xDF);
    assert_eq!((m.peek(0xC003), m.peek(0xC004)), (0x37, 0xDF));
}

#[test]
fn the_sound_cpu_reads_the_latches_and_is_held_by_c804_bit_4() {
    let mut r = regions();
    // main: latch 1 = 0x5A, hold the sound CPU, wait, release it
    put(
        &mut r,
        "maincpu",
        0,
        &[
            0x3E, 0x10, 0x32, 0x04, 0xC8, 0x3E, 0x5A, 0x32, 0x01, 0xC8, 0x01, 0x00, 0x10, 0x0B,
            0x78, 0xB1, 0x20, 0xFB, 0xAF, 0x32, 0x04, 0xC8, 0x18, 0xFE,
        ],
    );
    // sound: LD A,(6001); LD (4000),A; loop
    put(
        &mut r,
        "audiocpu",
        0,
        &[0x3A, 0x01, 0x60, 0x32, 0x00, 0x40, 0x18, 0xFE],
    );
    let mut m = Capcom1942::new(&r).unwrap();
    frames(&mut m, 1);
    assert_eq!(m.audio_peek(0x4000), 0, "held in reset");
    frames(&mut m, 3);
    assert_eq!(m.audio_peek(0x4000), 0x5A);
}

#[test]
fn an_ay_tone_reaches_the_audio() {
    let mut r = regions();
    let mut program = Vec::new();
    for (chip, reg, value) in [(0xC0, 0, 100u8), (0xC0, 7, 0x3E), (0xC0, 8, 0x0F)] {
        program.extend([0x3E, reg, 0x32, 0x00, chip, 0x3E, value, 0x32, 0x01, chip]);
    }
    program.extend([0x18, 0xFE]);
    put(&mut r, "audiocpu", 0, &program);
    let mut m = Capcom1942::new(&r).unwrap();
    frames(&mut m, 1);
    m.drain_audio();
    frames(&mut m, 1);
    let samples = m.drain_audio();
    assert!((795..815).contains(&samples.len()), "{}", samples.len());
    let (lo, hi) = samples
        .iter()
        .fold((1.0f32, 0.0f32), |(l, h), &s| (l.min(s), h.max(s)));
    assert!(hi - lo > 0.1, "{lo} {hi}");
}
