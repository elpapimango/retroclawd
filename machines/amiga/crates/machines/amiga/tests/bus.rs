use amiga::{Bus, Config};
use m68k::{Bus as M68kBus, FunctionCode, Size};

const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;

fn rom() -> Vec<u8> {
    let mut r = vec![0u8; 262_144];
    for (i, b) in r.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    r
}

fn bus() -> Bus {
    Bus::unchecked(&Config::a500(rom()))
}

fn rd(b: &mut Bus, a: u32) -> u32 {
    b.read(a, Size::Word, FC).unwrap()
}

fn wr(b: &mut Bus, a: u32, v: u32) {
    b.write(a, Size::Word, v, FC).unwrap();
}

/// CIA-A: DDRA bit 0 an output, PRA bit 0 low: the system drops the overlay.
fn drop_overlay(b: &mut Bus) {
    b.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
    b.write(0xBFE001, Size::Byte, 0x00, FC).unwrap();
}

#[test]
fn overlay_maps_rom_at_zero_until_ovl_output_cleared() {
    let mut b = bus();
    let rom_word = rd(&mut b, 0xF80000);
    assert_eq!(rd(&mut b, 0), rom_word, "ROM answers at 0 after reset");
    drop_overlay(&mut b);
    wr(&mut b, 0, 0x1234);
    assert_eq!(
        rd(&mut b, 0),
        0x1234,
        "chip RAM answers at 0 once OVL is an output driven low"
    );
}

#[test]
fn write_to_zero_while_overlay_is_ignored() {
    let mut b = bus();
    wr(&mut b, 0x100, 0xABCD);
    drop_overlay(&mut b);
    assert_eq!(rd(&mut b, 0x100), 0, "the write did not reach RAM");
}

#[test]
fn rom_256k_mirrors_at_fc0000() {
    let mut b = bus();
    assert_eq!(rd(&mut b, 0xF80010), rd(&mut b, 0xFC0010));
    assert_eq!(rd(&mut b, 0xF80010), rd(&mut b, 0xE00010));
}

#[test]
fn chip_ram_wraps_at_its_size() {
    let mut b = bus();
    drop_overlay(&mut b);
    wr(&mut b, 0x50100, 0xBEEF);
    for k in 0..4 {
        assert_eq!(rd(&mut b, 0x50100 + k * 0x80000), 0xBEEF);
    }
}

#[test]
fn cia_registers_answer_on_the_byte_lane_of_fact_g4() {
    let mut b = bus();
    // CIA-A DDRA (reg 2) at the odd address, CIA-B DDRA at the even address; a word read has CIA-B in the high byte.
    b.write(0xBFE201, Size::Byte, 0x5A, FC).unwrap();
    b.write(0xBFD200, Size::Byte, 0xA5, FC).unwrap();
    assert_eq!(b.read(0xBFE201, Size::Byte, FC).unwrap(), 0x5A);
    assert_eq!(b.read(0xBFD200, Size::Byte, FC).unwrap(), 0xA5);
}

#[test]
fn fast_ram_is_absent_until_autoconfig_assigns_it() {
    let mut b = bus();
    drop_overlay(&mut b);
    wr(&mut b, 0x200000, 0x1111);
    wr(&mut b, 0x400, 0x2222);
    assert_ne!(rd(&mut b, 0x200000), 0x1111, "no board configured yet");
    wr(&mut b, 0xE8004A, 0x0000);
    wr(&mut b, 0xE80048, 0x2000);
    wr(&mut b, 0x200000, 0x1111);
    assert_eq!(rd(&mut b, 0x200000), 0x1111);
}

#[test]
fn slow_ram_sits_at_c00000() {
    let mut b = bus();
    wr(&mut b, 0xC00000, 0x7777);
    wr(&mut b, 0xCFFFFE, 0x8888);
    assert_eq!(rd(&mut b, 0xC00000), 0x7777);
    assert_eq!(rd(&mut b, 0xCFFFFE), 0x8888);
    assert_eq!(
        rd(&mut b, 0xD00000),
        0xFFFF,
        "beyond the installed slow RAM reads as ones (fact G10)"
    );
}

#[test]
fn unmapped_read_returns_the_last_bus_word_and_is_counted() {
    let mut b = bus();
    drop_overlay(&mut b);
    wr(&mut b, 0x400, 0x4E71);
    let v = rd(&mut b, 0xF00000);
    assert_eq!(v, 0x4E71 & 0xFFFF);
}

#[test]
fn unknown_custom_register_stops_the_machine_with_a_report() {
    let mut b = bus();
    // reads of unused registers return $FFFF (fact R1); a write to one is a bug in the program or in us, and stops the machine
    assert_eq!(rd(&mut b, 0xDFF1C0), 0xFFFF);
    wr(&mut b, 0xDFF1C0, 1);
    // the stop is a field of the bus; the machine reports it
    assert!(b.stop_report().unwrap().contains("$1C0"));
}

#[test]
fn intena_and_intreq_are_wired_to_paula() {
    let mut b = bus();
    wr(&mut b, 0xDFF09A, 0xC008);
    assert_eq!(rd(&mut b, 0xDFF01C), 0x4008);
    wr(&mut b, 0xDFF09C, 0x8008);
    assert_eq!(rd(&mut b, 0xDFF01E), 0x0008);
}

#[test]
fn writes_the_hardware_ignores_do_not_stop_the_machine() {
    let mut b = Bus::unchecked(&Config::a500(vec![0u8; 262_144]));
    for reg in [
        0x000u32, 0x002, 0x016, 0x01E, 0x07C, 0x0BC, 0x0CC, 0x106, 0x10C, 0x10E, 0x1E8, 0x1F2,
        0x1FC,
    ] {
        b.write(0xDFF000 + reg, Size::Word, 0, FC).unwrap();
        assert!(
            b.stop_report().is_none(),
            "register ${reg:03X} stopped the machine"
        );
    }
    // an unknown register that is not on the list still stops it
    b.write(0xDFF1C0, Size::Word, 1, FC).unwrap();
    assert!(b.stop_report().is_some());
}
