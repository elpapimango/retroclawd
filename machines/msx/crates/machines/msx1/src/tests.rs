use super::*;
use cart::Mapper;

fn machine(code: &[u8], carts: [Option<Cart>; 2]) -> Msx {
    let mut bios = vec![0; 0x8000];
    bios[..code.len()].copy_from_slice(code);
    Msx::new(bios, carts, None).unwrap()
}

/// A ROM of `n` 8 KB banks, each filled with its number.
fn banked(n: usize) -> Vec<u8> {
    (0..n).flat_map(|b| vec![b as u8; 0x2000]).collect()
}

#[test]
fn each_quarter_of_the_address_space_has_its_own_slot() {
    let mut rom = vec![0x11; 0x4000];
    rom[..2].copy_from_slice(b"AB");
    let cart = Cart::new(rom.clone(), Mapper::guess(&rom)).unwrap();
    let mut m = machine(&[0x22], [Some(cart), None]);
    // page 0 the BIOS, page 1 the cartridge, page 2 the empty slot, page 3 RAM
    m.sys.write_io(0xA8, 0b11_10_01_00);
    for a in [0x0000u16, 0x4010, 0x8000, 0xC000] {
        m.sys.write(a, 0x99);
    }
    assert_eq!(
        [0x0000u16, 0x4010, 0x8000, 0xC000].map(|a| m.sys.peek(a)),
        [0x22, 0x11, 0xFF, 0x99]
    );
    m.sys.write_io(0xA8, 0xFF);
    assert_eq!([0x0000u16, 0xC000].map(|a| m.sys.peek(a)), [0x00, 0x99]);
    assert_eq!(m.sys.read_io(0xA8), 0xFF);
}

#[test]
fn a_plain_rom_goes_where_its_header_says() {
    let with = |size: usize, words: &[(usize, u16)]| {
        let mut rom = vec![0; size];
        rom[..2].copy_from_slice(b"AB");
        for (at, v) in words {
            rom[*at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        Mapper::guess(&rom)
    };
    assert_eq!(with(0x4000, &[(2, 0x4010)]), Mapper::Plain(0x4000));
    assert_eq!(with(0x4000, &[(2, 0x8010)]), Mapper::Plain(0x8000));
    assert_eq!(
        with(0x4000, &[(8, 0x8010)]),
        Mapper::Plain(0x8000),
        "a BASIC program"
    );
    assert_eq!(with(0x8000, &[(2, 0x8010)]), Mapper::Plain(0x4000));
    assert_eq!(with(0xC000, &[]), Mapper::Plain(0x0000));
    // 8 KB shows twice in its page
    let mut rom = vec![7; 0x2000];
    rom[..2].copy_from_slice(b"AB");
    let c = Cart::new(rom, Mapper::Plain(0x4000)).unwrap();
    assert_eq!(
        [
            c.read(0x4001),
            c.read(0x6001),
            c.read(0x8001),
            c.read(0x3FFF)
        ],
        [b'B', b'B', 0xFF, 0xFF]
    );
}

#[test]
fn the_bank_chips_switch_what_their_registers_say() {
    let at = [0x4000u16, 0x6000, 0x8000, 0xA000];
    let seen = |c: &Cart| at.map(|a| c.read(a));
    let mut c = Cart::new(banked(16), Mapper::Konami).unwrap();
    assert_eq!(seen(&c), [0, 1, 2, 3]);
    assert!(!c.write(0x4000, 9) && c.write(0x6000, 7) && c.write(0x8000, 8) && c.write(0xA000, 25));
    assert_eq!(seen(&c), [0, 7, 8, 9]);
    let mut c = Cart::new(banked(16), Mapper::KonamiScc).unwrap();
    assert!(
        !c.write(0x4000, 9)
            && c.write(0x5000, 4)
            && c.write(0x7000, 5)
            && c.write(0x9000, 6)
            && c.write(0xB000, 7)
    );
    assert_eq!(seen(&c), [4, 5, 6, 7]);
    let mut c = Cart::new(banked(16), Mapper::Ascii8).unwrap();
    assert!(
        !c.write(0x8000, 9)
            && c.write(0x6000, 4)
            && c.write(0x6800, 5)
            && c.write(0x7000, 6)
            && c.write(0x7800, 7)
    );
    assert_eq!(seen(&c), [4, 5, 6, 7]);
    let mut c = Cart::new(banked(16), Mapper::Ascii16).unwrap();
    assert!(!c.write(0x6800, 9) && c.write(0x6000, 2) && c.write(0x7000, 3));
    assert_eq!(seen(&c), [4, 5, 6, 7]);
}

#[test]
fn the_scc_shows_up_with_bank_63_and_is_heard() {
    let cart = Cart::new(banked(16), Mapper::KonamiScc).unwrap();
    let mut m = machine(&[0x18, 0xFE], [Some(cart), None]);
    m.sys.write_io(0xA8, 0b01_01_01_00);
    m.sys.write(0x9800, 0x7F);
    assert_eq!(m.sys.peek(0x9800), 2, "the ROM while the bank is another");
    m.sys.write(0x9000, 0x3F);
    m.sys.write(0x9800, 0x7F);
    assert_eq!(m.sys.peek(0x9800), 0x7F);
    for (r, v) in [(0x9880, 200u8), (0x988A, 15), (0x988F, 1)] {
        m.sys.write(r, v);
    }
    m.run_frame();
    let peak = m
        .sys
        .sound
        .take()
        .into_iter()
        .fold(0f32, |a, b| a.max(b.abs()));
    assert!(peak > 0.01, "{peak}");
}

#[test]
fn a_large_rom_tells_its_chip_by_what_it_writes() {
    for (stores, want) in [
        (&[0x6000u16, 0x8000, 0xA000][..], Mapper::Konami),
        (&[0x5000, 0x7000, 0x9000, 0xB000], Mapper::KonamiScc),
        (&[0x6000, 0x6800, 0x7000, 0x7800], Mapper::Ascii8),
        (&[0x6000, 0x7000, 0x77FF], Mapper::Ascii16),
    ] {
        let mut rom = vec![0; 0x20000];
        for (i, a) in stores.iter().enumerate() {
            rom[i * 4 + 16] = 0x32;
            rom[i * 4 + 17..i * 4 + 19].copy_from_slice(&a.to_le_bytes());
        }
        assert_eq!(Mapper::guess(&rom), want);
    }
}

#[test]
fn keys_joysticks_and_the_ppi_read_as_wired() {
    let mut m = machine(&[], [None, None]);
    assert!(
        m.key("KeyC", true)
            && m.key("Joy2Fire1", true)
            && !m.key("Joy1Start", true)
            && !m.key("Nothing", true)
    );
    // bit set and reset of port C: row 3
    for v in [0x01, 0x03, 0x04, 0x06] {
        m.sys.write_io(0xAB, v);
    }
    assert_eq!([m.sys.read_io(0xAA), m.sys.read_io(0xA9)], [0x03, 0xFE]);
    m.sys.write_io(0xAA, 0x0F);
    assert_eq!(m.sys.read_io(0xA9), 0xFF, "a row the keyboard has not");
    m.sys.write_io(0xA0, 15);
    m.sys.write_io(0xA1, 0x40);
    m.sys.write_io(0xA0, 14);
    assert_eq!(m.sys.read_io(0xA2), 0x6F);
    // every character has a place, once
    let all: Vec<char> = keyboard::typed().map(|t| t.0).collect();
    for c in ' '..='~' {
        assert_eq!(all.iter().filter(|x| **x == c).count(), 1, "{c:?}");
    }
    let of = |c: char| keyboard::typed().find(|t| t.0 == c).unwrap();
    assert_eq!(
        (of('z').1, of(' ').1, of('"').1, of('"').2),
        ((5, 7), (8, 0), (2, 0), true)
    );
}

#[test]
fn the_tape_runs_only_with_the_motor_on() {
    let mut m = machine(&[0x18, 0xFE], [None, None]);
    m.sys.tape = Some(Tape::new(&msx_cas::image(&[&[1, 2, 3]]), 1).unwrap());
    m.sys.write_io(0xAB, 0x09); // motor off
    m.run_frame();
    assert_eq!(m.sys.tape.as_ref().unwrap().at(), 0);
    m.sys.write_io(0xAB, 0x08);
    for _ in 0..180 {
        m.run_frame();
    }
    // two seconds of silence, then 2400 Hz: about 4800 half cycles a second
    let at = m.sys.tape.as_ref().unwrap().at();
    assert!((4600..5000).contains(&at), "{at}");
    let mut end = m.sys.tape.clone().unwrap();
    for _ in 0..100 {
        end.run(CLOCK_HZ, CLOCK_HZ);
    }
    assert!(end.finished());
}

#[test]
fn a_state_resumes_exactly_and_bad_ones_are_refused() {
    let cart = || Some(Cart::new(banked(16), Mapper::KonamiScc).unwrap());
    // ld a,$FC; out ($A8),a; loop: inc (hl); inc hl; jr loop
    let code = [
        0x3E, 0xF4, 0xD3, 0xA8, 0x21, 0, 0xC0, 0x34, 0x23, 0x18, 0xFC,
    ];
    let mut m = machine(&code, [cart(), None]);
    m.sys.tape = Some(Tape::new(&msx_cas::image(&[&[1, 2, 3]]), 1).unwrap());
    m.run_frame();
    let saved = m.save_state();
    m.run_frame();
    let later = m.save_state();
    m.load_state(&saved).unwrap();
    m.run_frame();
    assert!(m.save_state() == later);
    assert!(machine(&code, [None, cart()]).load_state(&saved).is_err());
    for n in (0..saved.len()).step_by(997) {
        assert!(m.load_state(&saved[..n]).is_err());
    }
}
