//! The RP5C01 clock through the bus (facts I13-I17).
use amiga::{Bus, Config};
use m68k::{Bus as M68kBus, FunctionCode, Size};

const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;

fn bus_at(unix: i64) -> Bus {
    let mut cfg = Config::a500(vec![0u8; 262_144]);
    cfg.rtc_time = unix;
    let mut b = Bus::unchecked(&cfg);
    b.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
    b.write(0xBFE001, Size::Byte, 0x00, FC).unwrap();
    b
}

fn reg(b: &mut Bus, n: u32) -> u8 {
    b.read(0xDC0003 + 4 * n, Size::Byte, FC).unwrap() as u8
}

#[test]
fn the_clock_reads_back_the_set_time() {
    // 1992-02-29 23:59:58 UTC, a Saturday
    let mut b = bus_at(699_407_998);
    let t: Vec<u8> = (0..13).map(|n| reg(&mut b, n)).collect();
    assert_eq!(t, [8, 5, 9, 5, 3, 2, 6, 9, 2, 2, 0, 2, 9]);
    // the odd byte two above answers the same (fact I13)
    assert_eq!(
        b.read(0xDC0001, Size::Byte, FC).unwrap() as u8,
        reg(&mut b, 0)
    );
    // two seconds of colour clocks later it is the first of March
    b.run_colour_clocks(2 * 3_546_895);
    let t: Vec<u8> = (0..13).map(|n| reg(&mut b, n)).collect();
    assert_eq!(t, [0, 0, 0, 0, 0, 0, 0, 1, 0, 3, 0, 2, 9]);
}

#[test]
fn a_written_digit_sticks_and_the_ram_banks_hold_nibbles() {
    let mut b = bus_at(0);
    b.write(0xDC0003 + 4 * 2, Size::Byte, 7, FC).unwrap();
    assert_eq!(reg(&mut b, 2), 7);
    b.write(0xDC0003 + 4 * 13, Size::Byte, 0x0A, FC).unwrap(); // bank 2
    b.write(0xDC0003 + 4 * 5, Size::Byte, 0x0B, FC).unwrap();
    assert_eq!(reg(&mut b, 5), 0x0B);
    b.write(0xDC0003 + 4 * 13, Size::Byte, 0x08, FC).unwrap(); // back to bank 0
    assert_ne!(reg(&mut b, 5), 0x0B);
}

#[test]
fn the_clock_stops_when_the_timer_enable_bit_is_clear() {
    let mut b = bus_at(0);
    b.write(0xDC0003 + 4 * 13, Size::Byte, 0x00, FC).unwrap();
    b.run_colour_clocks(3 * 3_546_895);
    assert_eq!(reg(&mut b, 0), 0);
}
