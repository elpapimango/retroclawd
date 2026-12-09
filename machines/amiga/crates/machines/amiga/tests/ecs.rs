//! The A500 Plus: the ECS chip set's identification and 1 MiB of chip RAM (facts V11, V12, with a made-up ROM).
use amiga::{Bus, Config, Model};
use m68k::{Bus as M68kBus, FunctionCode, Size};

const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;

fn bus(cfg: &Config) -> Bus {
    let mut b = Bus::unchecked(cfg);
    // drop the overlay as the system does
    b.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
    b.write(0xBFE001, Size::Byte, 0x00, FC).unwrap();
    b
}

fn rd16(b: &mut Bus, a: u32) -> u16 {
    b.read(a, Size::Word, FC).unwrap() as u16
}

#[test]
fn the_ecs_chips_identify_themselves() {
    let mut b = bus(&Config::a500_plus(vec![0; 262_144]));
    assert_eq!(
        rd16(&mut b, 0xDFF004) >> 8 & 0x7F,
        0x20,
        "the 8372A Agnus, PAL"
    );
    assert_eq!(rd16(&mut b, 0xDFF07C), 0xFFFC, "the ECS Denise");
}

#[test]
fn the_plain_a500_keeps_the_ocs_identification() {
    let mut b = bus(&Config::a500(vec![0; 262_144]));
    assert_eq!(rd16(&mut b, 0xDFF004) >> 8 & 0x7F, 0x00);
}

#[test]
fn a_megabyte_of_chip_ram_mirrors_at_the_next_megabyte() {
    let mut b = bus(&Config::a500_plus(vec![0; 262_144]));
    b.write(0x80000, Size::Word, 0x1234, FC).unwrap();
    assert_eq!(rd16(&mut b, 0x80000), 0x1234);
    b.write(0x100000, Size::Word, 0x5678, FC).unwrap();
    assert_eq!(rd16(&mut b, 0x0), 0x5678, "$100000 is $0 again");
}

#[test]
fn the_plus_takes_512_or_1024_chip_and_the_plain_a500_only_512() {
    let mut c = Config::a500_plus(vec![0; 262_144]);
    c.chip_kib = 2048;
    assert!(
        c.validate_with(false)
            .unwrap_err()
            .contains("chip_kib 2048")
    );
    let mut c = Config::a500(vec![0; 262_144]);
    c.chip_kib = 1024;
    assert!(c.validate_with(false).is_err());
    assert_eq!(Config::a500_plus(vec![]).model, Model::A500Plus);
}

#[test]
fn diwhigh_and_beamcon0_are_accepted_on_the_plus_and_diwhigh_stops_the_plain_a500() {
    let mut b = bus(&Config::a500_plus(vec![0; 262_144]));
    b.write(0xDFF1E4, Size::Word, 0x2100, FC).unwrap();
    b.write(0xDFF1DC, Size::Word, 0x0020, FC).unwrap();
    assert!(b.stop_report().is_none());
    let mut b = bus(&Config::a500(vec![0; 262_144]));
    b.write(0xDFF1E4, Size::Word, 0x2100, FC).unwrap();
    assert!(
        b.stop_report().is_some(),
        "no ECS register on the OCS chips"
    );
}

/// BLTCON0L ($05A, fact B3): on the ECS and AGA chips a write sets the minterm byte of BLTCON0 and leaves the channel enables and the shift. Kickstart 3.1's
/// text drawing writes the minterm of each plane this way ($DFF05B), so without it every plane got the first plane's minterm and the text was drawn
/// in the background colour.
#[test]
fn bltcon0l_sets_the_minterm_byte_of_bltcon0_on_the_ecs_chips() {
    for cfg in [
        Config::a500_plus(vec![0; 262_144]),
        Config::a1200(vec![0; 262_144]),
    ] {
        let mut b = bus(&cfg);
        b.write(0xDFF096, Size::Word, 0x8240, FC).unwrap(); // SET | DMAEN | BLTEN
        b.write(0xDFF040, Size::Word, 0x0100, FC).unwrap(); // D only, minterm 0
        b.write(0xDFF042, Size::Word, 0x0000, FC).unwrap();
        b.write(0xDFF044, Size::Word, 0xFFFF, FC).unwrap();
        b.write(0xDFF046, Size::Word, 0xFFFF, FC).unwrap();
        b.write(0xDFF054, Size::Word, 0x0000, FC).unwrap();
        b.write(0xDFF056, Size::Word, 0x1000, FC).unwrap();
        b.write(0xDFF05A, Size::Word, 0x00FF, FC).unwrap(); // minterm 1 everywhere
        b.write(0xDFF058, Size::Word, 0x0041, FC).unwrap(); // one line, one word
        assert_eq!(rd16(&mut b, 0x1000), 0xFFFF);
    }
}
