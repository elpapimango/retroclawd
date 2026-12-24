//! Keyboard, mouse and joystick through the bus (facts I1-I12), with a made-up ROM.
use amiga::keyboard::wire_byte;
use amiga::{Bus, Config, JoyBits};
use m68k::{Bus as M68kBus, FunctionCode, Size};

const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;
const DFF: u32 = 0xDFF000;
const CIAA: u32 = 0xBFE001;
const SDR: u32 = CIAA + 0xC00;
const ICR: u32 = CIAA + 0xD00;
const CRA: u32 = CIAA + 0xE00;

fn bus() -> Bus {
    let mut b = Bus::unchecked(&Config::a500(vec![0u8; 262_144]));
    // the system drops the overlay and enables the serial port interrupt
    b.write(CIAA + 0x200, Size::Byte, 0x03, FC).unwrap();
    b.write(CIAA, Size::Byte, 0x00, FC).unwrap();
    b.write(ICR, Size::Byte, 0x88, FC).unwrap();
    b
}

fn rd8(b: &mut Bus, a: u32) -> u8 {
    b.read(a, Size::Byte, FC).unwrap() as u8
}

fn rd16(b: &mut Bus, o: u32) -> u16 {
    b.read(DFF + o, Size::Word, FC).unwrap() as u16
}

/// The system's handshake: the serial port in output mode for a while, then input again.
fn handshake(b: &mut Bus) {
    b.write(CRA, Size::Byte, 0x40, FC).unwrap();
    b.run_colour_clocks(400);
    b.write(CRA, Size::Byte, 0x00, FC).unwrap();
}

#[test]
fn a_key_goes_to_sdr_and_raises_the_ports_interrupt() {
    let mut b = bus();
    b.key_event(0x20, true);
    // 8 bits of about 213 colour clocks
    b.run_colour_clocks(8 * 213 + 400);
    assert_eq!(rd8(&mut b, ICR) & 0x88, 0x88, "SP interrupt");
    assert_eq!(rd8(&mut b, SDR), wire_byte(0x20, true));
}

#[test]
fn ten_keys_at_once_arrive_in_order() {
    let mut b = bus();
    for k in 0..10u8 {
        b.key_event(0x10 + k, k % 2 == 0);
    }
    let mut got = Vec::new();
    for _ in 0..10 {
        b.run_colour_clocks(8 * 213 + 100);
        got.push(rd8(&mut b, SDR));
        handshake(&mut b);
    }
    let want: Vec<u8> = (0..10u8).map(|k| wire_byte(0x10 + k, k % 2 == 0)).collect();
    assert_eq!(got, want);
}

#[test]
fn an_eleventh_key_is_dropped() {
    let mut b = bus();
    for k in 0..11u8 {
        b.key_event(0x10 + k, true);
    }
    let mut got = Vec::new();
    for _ in 0..12 {
        b.run_colour_clocks(8 * 213 + 100);
        got.push(rd8(&mut b, ICR) & 8 != 0);
        handshake(&mut b);
    }
    assert_eq!(got.iter().filter(|x| **x).count(), 10);
}

#[test]
fn no_handshake_holds_the_next_code() {
    let mut b = bus();
    b.key_event(0x20, true);
    b.key_event(0x21, true);
    b.run_colour_clocks(8 * 213 + 100);
    assert_eq!(rd8(&mut b, SDR), wire_byte(0x20, true));
    rd8(&mut b, ICR);
    b.run_colour_clocks(20 * 213);
    assert_eq!(
        rd8(&mut b, ICR) & 8,
        0,
        "no second byte before the handshake"
    );
    assert_eq!(rd8(&mut b, SDR), wire_byte(0x20, true));
    handshake(&mut b);
    b.run_colour_clocks(8 * 213 + 100);
    assert_eq!(rd8(&mut b, SDR), wire_byte(0x21, true));
}

#[test]
fn mouse_motion_wraps_the_8_bit_counters_and_reads_like_the_probe() {
    let mut b = bus();
    assert_eq!(rd16(&mut b, 0x0A), 0);
    b.mouse_move(5, -3);
    assert_eq!(rd16(&mut b, 0x0A), 0xFD05);
    b.mouse_move(300, 0);
    assert_eq!(rd16(&mut b, 0x0A) & 0xFF, (5 + 300) & 0xFF);
    // port 1 is separate
    assert_eq!(rd16(&mut b, 0x0C), 0);
}

#[test]
fn a_joystick_direction_decodes_through_the_xor_rule() {
    let mut b = bus();
    for (dir, right, left, up, down) in [
        (JoyBits::RIGHT, true, false, false, false),
        (JoyBits::LEFT, false, true, false, false),
        (JoyBits::UP, false, false, true, false),
        (JoyBits::DOWN, false, false, false, true),
        (JoyBits::UP | JoyBits::RIGHT, true, false, true, false),
        (JoyBits::DOWN | JoyBits::LEFT, false, true, false, true),
    ] {
        b.joystick(1, JoyBits(dir));
        let v = rd16(&mut b, 0x0C);
        let (b9, b8, b1, b0) = (
            v >> 9 & 1 != 0,
            v >> 8 & 1 != 0,
            v >> 1 & 1 != 0,
            v & 1 != 0,
        );
        assert_eq!(b1, right, "right for {dir}");
        assert_eq!(b9, left, "left for {dir}");
        assert_eq!(b9 ^ b8, up, "up for {dir}");
        assert_eq!(b1 ^ b0, down, "down for {dir}");
    }
}

#[test]
fn the_fire_buttons_read_low_in_pra() {
    let mut b = bus();
    assert_eq!(rd8(&mut b, CIAA) & 0xC0, 0xC0);
    b.mouse_button(0, true);
    assert_eq!(rd8(&mut b, CIAA) & 0xC0, 0x80, "port 0 fire is PA6");
    b.joystick(1, JoyBits(JoyBits::FIRE));
    assert_eq!(rd8(&mut b, CIAA) & 0xC0, 0x00, "port 1 fire is PA7");
}

#[test]
fn the_right_button_reads_in_potgor_bit_10() {
    let mut b = bus();
    assert_eq!(rd16(&mut b, 0x16) & 0x0400, 0x0400);
    b.mouse_button(1, true);
    assert_eq!(rd16(&mut b, 0x16) & 0x0400, 0);
    b.mouse_button(2, true);
    assert_eq!(rd16(&mut b, 0x16) & 0x0100, 0, "middle is bit 8");
    // probe p86: the buttons win over pins the machine drives high
    b.write(DFF + 0x34, Size::Word, 0xFF00, FC).unwrap();
    assert_eq!(rd16(&mut b, 0x16), 0x5000);
    b.mouse_button(1, false);
    b.mouse_button(2, false);
    assert_eq!(rd16(&mut b, 0x16), 0x5500);
}
