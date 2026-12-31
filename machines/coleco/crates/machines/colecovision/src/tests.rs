use super::*;

/// A machine whose BIOS is `code`, padded with NOPs.
fn machine(code: &[u8], cart: Option<Vec<u8>>) -> ColecoVision {
    let mut bios = vec![0; BIOS_SIZE];
    bios[..code.len()].copy_from_slice(code);
    ColecoVision::new(bios, cart, Tv::Ntsc).unwrap()
}

#[test]
fn an_opcode_fetch_waits_a_clock_and_a_sound_write_thirty_two() {
    // nop; ld ix,0 (two opcode fetches); out ($FF),a
    let mut m = machine(&[0x00, 0xDD, 0x21, 0, 0, 0xD3, 0xFF], None);
    assert_eq!(m.step().0, 4 + 1);
    assert_eq!(m.step().0, 14 + 2);
    assert_eq!(m.step().0, 11 + 1 + 32);
}

#[test]
fn a_frame_is_262_lines() {
    let mut m = machine(&[0x18, 0xFE], None);
    m.run_frame();
    let mut clocks = 0;
    for _ in 0..100 {
        loop {
            let (t, done) = m.step();
            clocks += t;
            if done {
                break;
            }
        }
    }
    assert!((i64::from(clocks) - 100 * 262 * 228).abs() < 20, "{clocks}");
}

#[test]
fn the_ram_repeats_every_kilobyte_and_nothing_else_can_be_written() {
    let mut m = machine(&[], Some(vec![0x55; 0x8000]));
    for a in [0x0000u16, 0x4000, 0x6001, 0x9000] {
        m.sys.write(a, 0xAA);
    }
    assert_eq!(
        [0x6001u16, 0x6401, 0x7C01].map(|a| m.sys.peek(a)),
        [0xAA; 3]
    );
    assert_eq!(
        [0x0000u16, 0x4000, 0x9000].map(|a| m.sys.peek(a)),
        [0x00, 0xFF, 0x55]
    );
}

#[test]
fn a_controller_shows_its_stick_or_its_keypad() {
    let mut m = machine(&[], None);
    for k in ["Joy1Up", "Joy1Fire1", "Joy1Key5", "Joy1Fire2", "Joy2Left"] {
        assert!(m.key(k, true), "{k}");
    }
    assert!(!m.key("Joy1Key", true) && !m.key("Joy3Up", true) && !m.key("Up", true));
    m.sys.write_io(0xC0, 0);
    assert_eq!([m.sys.read_io(0xFC), m.sys.read_io(0xFF)], [0x3E, 0x77]);
    m.sys.write_io(0x80, 0);
    assert_eq!([m.sys.read_io(0xFC), m.sys.read_io(0xFF)], [0x33, 0x7F]);
    m.key("Joy1Key5", false);
    assert_eq!(m.sys.read_io(0xFC), 0x3F);
}

#[test]
fn the_frame_interrupt_is_one_nmi_until_the_status_is_read() {
    // jr $, and an NMI routine that counts in RAM and does not read the status
    let mut code = vec![0x18, 0xFE];
    code.resize(0x66, 0);
    code.extend([0x21, 0x00, 0x60, 0x34, 0xED, 0x45]); // ld hl,$6000; inc (hl); retn
    let mut m = machine(&code, None);
    m.cpu.sp = 0x6100;
    m.sys.vdp.set_register(1, 0x20);
    for _ in 0..3 {
        m.run_frame();
    }
    assert_eq!(m.sys.peek(0x6000), 1);
    m.sys.read_io(0xBF);
    m.run_frame();
    assert_eq!(m.sys.peek(0x6000), 2);
}

#[test]
fn a_megacart_keeps_its_last_bank_low_and_switches_the_high_one_by_reading() {
    let rom: Vec<u8> = (0..8u8).flat_map(|b| vec![b; BANK]).collect();
    let mut m = machine(&[], Some(rom));
    assert_eq!([m.sys.peek(0x8000), m.sys.peek(0xC000)], [7, 0]);
    m.sys.read(0xFFC5);
    assert_eq!([m.sys.peek(0xBFFF), m.sys.peek(0xC000)], [7, 5]);
    m.sys.peek(0xFFC1);
    assert_eq!(m.sys.peek(0xC000), 5, "looking is not reading");
    for size in [0, 0x8001, 0xC000, 0x200_0000] {
        assert!(Cart::new(vec![0; size]).is_err(), "{size:#X}");
    }
}

#[test]
fn a_state_resumes_exactly_and_bad_ones_are_refused() {
    // ld hl,$6000; loop: inc (hl); out ($FF),a; jr loop
    let mut m = machine(
        &[0x21, 0x00, 0x60, 0x34, 0xD3, 0xFF, 0x18, 0xFB],
        Some(vec![0; 0x20000]),
    );
    m.run_frame();
    m.sys.read(0xFFC3);
    let saved = m.save_state();
    m.run_frame();
    let later = m.save_state();
    m.load_state(&saved).unwrap();
    assert_eq!(m.sys.cart.as_ref().unwrap().bank, 3);
    m.run_frame();
    assert!(m.save_state() == later);
    let mut other = machine(&[0], Some(vec![0; 0x20000]));
    assert!(other.load_state(&saved).is_err());
    assert!(m.load_state(&saved[..saved.len() - 1]).is_err());
}
