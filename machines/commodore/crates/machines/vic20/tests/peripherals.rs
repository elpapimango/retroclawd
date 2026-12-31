//! What is plugged into the VIC-20, driven by its real KERNAL.

use machine::Machine;
use vic_i::Standard;
use vic20::{Expansion, Mouse, Roms, Timing, Vic20};

fn rom(name: &str) -> Option<Vec<u8>> {
    std::fs::read(format!(
        "{}/../../../roms/vic20/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .ok()
}

/// A machine at its prompt, or nothing without the ROMs.
fn vic20(standard: Standard, timing: Timing, prepare: impl FnOnce(&mut Vic20)) -> Option<Vic20> {
    let kernal = match standard {
        Standard::Pal => "kernal-901486-07.bin",
        Standard::Ntsc => "kernal-901486-06.bin",
    };
    let roms = Roms {
        basic: rom("basic-901486-01.bin")?,
        kernal: rom(kernal)?,
        characters: rom("chargen-901460-03.bin")?,
    };
    let mut m = Vic20::new(roms, standard, Expansion::None, timing).unwrap();
    prepare(&mut m);
    run(&mut m, 3_000_000);
    Some(m)
}

fn run(m: &mut Vic20, cycles: u32) {
    let mut left = i64::from(cycles);
    while left > 0 {
        left -= i64::from(m.step());
    }
}

/// `OPEN 1,4,7: PRINT#1,"HI": CLOSE 1`, the status at $0301.
fn print(m: &mut Vic20) {
    let mut code = vec![
        0xA9, 0x00, 0xA2, 0x00, 0xA0, 0x00, 0x20, 0xBD, 0xFF, // SETNAM
        0xA9, 0x01, 0xA2, 0x04, 0xA0, 0x07, 0x20, 0xBA, 0xFF, // SETLFS 1,4,7
        0x20, 0xC0, 0xFF, 0xA2, 0x01, 0x20, 0xC9, 0xFF, // OPEN, CHKOUT
    ];
    for ch in [b'H', b'I', 0x0D] {
        code.extend([0xA9, ch, 0x20, 0xD2, 0xFF]); // CHROUT
    }
    code.extend([0x20, 0xCC, 0xFF, 0xA9, 0x01, 0x20, 0xC3, 0xFF]); // CLRCHN, CLOSE
    code.extend([0xA5, 0x90, 0x8D, 0x01, 0x03]);
    let spin = 0x1200 + code.len() as u16;
    code.extend([0x4C, spin as u8, (spin >> 8) as u8]);
    m.load(0x1200, &code);
    m.set_pc(0x1200);
    run(m, 1_000_000);
}

#[test]
fn a_printer_on_the_serial_bus_prints_and_without_one_the_device_is_missing() {
    for timing in [Timing::Fast, Timing::Accurate] {
        let Some(mut m) = vic20(Standard::Pal, timing, Vic20::attach_printer) else {
            return;
        };
        print(&mut m);
        assert_eq!(m.printed(false).as_deref(), Some(&b"hi\n"[..]));
        assert_eq!(m.read_memory(0x0301), 0);
        let mut m = vic20(Standard::Pal, timing, |_| {}).unwrap();
        print(&mut m);
        assert_eq!(m.read_memory(0x0301), 0x80, "DEVICE NOT PRESENT");
    }
}

/// As the C64's test of the same name: `OPEN 2,2,0,CHR$(8)`, two bytes each way.
#[test]
fn the_kernal_talks_rs232_through_the_user_port() {
    for standard in [Standard::Pal, Standard::Ntsc] {
        for rate in [300, 1200] {
            let prepare = |m: &mut Vic20| m.attach_serial(rate, false);
            let Some(mut m) = vic20(standard, Timing::Accurate, prepare) else {
                return;
            };
            let mut code = vec![
                0xA9, 0x01, 0xA2, 0xF0, 0xA0, 0x12, 0x20, 0xBD,
                0xFF, // SETNAM CHR$(8) at $12F0
                0xA9, 0x02, 0xA2, 0x02, 0xA0, 0x00, 0x20, 0xBA, 0xFF, // SETLFS 2,2,0
                0x20, 0xC0, 0xFF, 0xA2, 0x02, 0x20, 0xC9, 0xFF, // OPEN, CHKOUT
                0xA9, 0x55, 0x20, 0xD2, 0xFF, 0xA9, 0xC1, 0x20, 0xD2, 0xFF, // CHROUT twice
                0x20, 0xCC, 0xFF, 0xA2, 0x02, 0x20, 0xC6, 0xFF, // CLRCHN, CHKIN
                0xA0, 0x00, 0x84, 0xFB,
            ];
            let wait = 0x1200 + code.len() as u16;
            code.extend([0x20, 0xE4, 0xFF, 0xC9, 0x00, 0xF0, 0xF9]); // GETIN until a byte
            code.extend([0xA4, 0xFB, 0x99, 0x00, 0x13, 0xE6, 0xFB]);
            code.extend([0x4C, wait as u8, (wait >> 8) as u8]);
            code.resize(0xF0, 0);
            code.push(8);
            m.load(0x1200, &code);
            m.set_pc(0x1200);
            run(&mut m, 200_000);
            let line = m.serial_mut().unwrap();
            let sent = line.take_sent();
            // The first byte after power-on is misread: see the C64's test.
            for byte in [0x42, 0x99, 0x42] {
                line.push(byte);
            }
            run(&mut m, 200_000);
            let received = [m.read_memory(0x1301), m.read_memory(0x1302)];
            assert_eq!(sent == [0x55, 0xC1], rate == 1200, "{sent:02x?}");
            assert_eq!(received == [0x99, 0x42], rate == 1200, "{received:02x?}");
        }
    }
}

#[test]
fn paddles_and_the_pen_reach_the_registers_and_the_joystick_lines() {
    let Some(mut m) = vic20(Standard::Pal, Timing::Accurate, |_| {}) else {
        return;
    };
    assert_eq!([m.read_memory(0x9008), m.read_memory(0x9009)], [255, 255]);
    m.set_mouse(Mouse::Paddles);
    m.mouse_motion(56, -20);
    m.mouse_button(false, true);
    m.mouse_button(true, true);
    run(&mut m, 600);
    assert_eq!([m.read_memory(0x9008), m.read_memory(0x9009)], [100, 138]);
    assert_eq!(m.read_memory(0x9111) & 0x3C, 0x2C);
    m.mouse_button(false, false);
    m.key("PaddleAInc", true).unwrap();
    run(&mut m, 2048 * 10);
    m.key("PaddleAInc", false).unwrap();
    run(&mut m, 600);
    assert!((109..=111).contains(&m.read_memory(0x9008)));

    m.set_mouse(Mouse::LightPen);
    m.mouse_motion(-300, -400);
    m.mouse_motion(100, 120);
    run(&mut m, 2 * 22_152);
    // Dot 100 leaves the chip in cycle 32.
    assert_eq!(m.read_memory(0x9007), 60);
    assert!(
        (65..=71).contains(&m.read_memory(0x9006)),
        "{}",
        m.read_memory(0x9006)
    );
    assert_eq!(m.read_memory(0x9111) & 4, 4);
    m.mouse_button(false, true);
    assert_eq!(m.read_memory(0x9111) & 4, 0);
    let saved = m.save_state();
    run(&mut m, 30_000);
    let later = m.save_state();
    m.load_state(&saved).unwrap();
    run(&mut m, 30_000);
    assert_eq!(m.save_state(), later);
}

/// The KERNAL saves a program to the empty tape; the recording loads into another machine.
#[test]
fn a_recorded_save_loads_again() {
    for standard in [Standard::Pal, Standard::Ntsc] {
        let record = |m: &mut Vic20| m.record_tape(true).unwrap();
        let Some(mut m) = vic20(standard, Timing::Accurate, record) else {
            return;
        };
        let program: Vec<u8> = (0..300).map(|at| (at * 7) as u8).collect();
        m.load(0x1400, &program);
        let name = [
            0xA9, 0x02, 0xA2, 0xF0, 0xA0, 0x12, 0x20, 0xBD, 0xFF, // SETNAM "HI" at $12F0
            0xA9, 0x01, 0xA2, 0x01, 0xA0, 0x01, 0x20, 0xBA, 0xFF, // SETLFS 1,1,1
        ];
        let save = [
            0xA9, 0x00, 0x85, 0xFB, 0xA9, 0x14, 0x85, 0xFC, // from $1400
            0xA9, 0xFB, 0xA2, 0x2C, 0xA0, 0x15, 0x20, 0xD8, 0xFF, // SAVE to $152C
        ];
        let load = [0xA9, 0x00, 0x20, 0xD5, 0xFF]; // LOAD
        let start = |m: &mut Vic20, call: &[u8]| {
            let mut code = name.to_vec();
            code.extend(call);
            code.extend([0xA9, 0x5A, 0x8D, 0x02, 0x13]);
            let end = 0x1200 + code.len() as u16;
            code.extend([0x4C, end as u8, (end >> 8) as u8]);
            code.resize(0xF0, 0);
            code.extend(b"HI");
            m.load(0x1200, &code);
            m.set_pc(0x1200);
            for _ in 0..90 {
                run(m, 1_000_000);
                if m.read_memory(0x1302) == 0x5A {
                    return;
                }
            }
            panic!("the tape routine never came back");
        };
        start(&mut m, &save);
        let tape = m.recorded_tape().unwrap().unwrap();
        assert!(m.load_tape(&tape, 1).is_err(), "RECORD is still down");
        let insert = |m: &mut Vic20| m.load_tape(&tape, 1).unwrap();
        let mut other = vic20(standard, Timing::Accurate, insert).unwrap();
        start(&mut other, &load);
        let loaded: Vec<u8> = (0..300).map(|at| other.read_memory(0x1400 + at)).collect();
        assert!(loaded == program, "{standard:?}: {:02x?}", &loaded[..16]);
    }
}
