//! Cartridges with registers, driven through the CPU's bus by the real KERNAL and by programs.

use machine::Machine;
use vic_i::Standard;
use vic20::{BoardKind, Expansion, Roms, Timing, Vic20};

fn vic20() -> Option<Vic20> {
    let rom = |name: &str| {
        std::fs::read(format!(
            "{}/../../../roms/vic20/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .ok()
    };
    let roms = Roms {
        basic: rom("basic-901486-01.bin")?,
        kernal: rom("kernal-901486-07.bin")?,
        characters: rom("chargen-901460-03.bin")?,
    };
    Some(Vic20::new(roms, Standard::Pal, Expansion::None, Timing::Accurate).unwrap())
}

fn run(m: &mut Vic20, cycles: u32) {
    let mut left = i64::from(cycles);
    while left > 0 {
        left -= i64::from(m.step());
    }
}

/// Runs `LDA`/`STA` pairs from the cassette buffer; what each read gave.
fn access(m: &mut Vic20, accesses: &[(u16, Option<u8>)]) -> Vec<u8> {
    m.load(0x02a1, &[0]);
    let mut results = Vec::new();
    for &(address, value) in accesses {
        let [low, high] = address.to_le_bytes();
        match value {
            Some(value) => {
                m.load(0x033c, &[0xa9, value, 0x8d, low, high]);
                m.set_pc(0x033c);
                m.cpu.p |= 4;
                m.step();
                m.step();
            }
            None => {
                m.load(0x033c, &[0xad, low, high]);
                m.set_pc(0x033c);
                m.cpu.p |= 4;
                m.step();
                results.push(m.cpu.a);
            }
        }
    }
    results
}

/// Every 8K bank starts with its number, and carries the KERNAL's autostart mark; its program stores the number and stops.
fn image(size: usize) -> Vec<u8> {
    let mut image = vec![0xff; size];
    for (bank, data) in image.chunks_mut(0x2000).enumerate() {
        data[..9].copy_from_slice(&[0x09, 0xa0, 0x09, 0xa0, b'A', b'0', 0xc3, 0xc2, 0xcd]);
        data[9..17].copy_from_slice(&[0xad, 0x00, 0xb0, 0x85, 0xfb, 0x4c, 0x0e, 0xa0]);
        data[0x1000] = bank as u8;
        data[0x1001] = (bank >> 8) as u8;
    }
    image
}

const R: Option<u8> = None;
const fn w(value: u8) -> Option<u8> {
    Some(value)
}

fn with(kind: BoardKind, size: usize) -> Option<Vic20> {
    let mut m = vic20()?;
    m.load_board(kind, &image(size)).unwrap();
    run(&mut m, 200_000);
    Some(m)
}

#[test]
fn every_board_starts_the_bank_its_reset_shows() {
    for (kind, size, bank) in [
        (BoardKind::MegaCart, 0x20_0000, 255),
        (BoardKind::BehrBonz, 0x20_0000, 0),
        (BoardKind::FlashPlugin, 0x40_0000, 0),
        (BoardKind::UltiMem, 0x80_0000, 0),
        (BoardKind::FinalExpansion, 0x8_0000, 3),
    ] {
        let Some(mut m) = with(kind, size) else {
            return;
        };
        assert_eq!(m.read_memory(0xfb), bank, "{kind:?}");
        // The same from a .crt file.
        let crt = vic20_cartridge::crt::write(kind, &image(size));
        m.load_cartridge("crt", &crt).unwrap();
        run(&mut m, 200_000);
        assert_eq!(m.read_memory(0xfb), bank, "{kind:?} .crt");
        let saved = m.save_state();
        run(&mut m, 10_000);
        let later = m.save_state();
        m.load_state(&saved).unwrap();
        run(&mut m, 10_000);
        assert_eq!(m.save_state(), later, "{kind:?}");
        m.eject_cartridge();
        assert!(m.load_state(&saved).is_err());
    }
}

#[test]
fn mega_cart_banks_ram_and_battery() {
    let Some(mut m) = with(BoardKind::MegaCart, 0x20_0000) else {
        return;
    };
    // The bank registers count only after the board's own reset.
    let bank = access(&mut m, &[(0x9d80, w(5)), (0xb000, R), (0x3000, R)]);
    assert_eq!(bank, [255, 127]);
    access(&mut m, &[(0x9e00, w(0))]);
    run(&mut m, 200_000);
    assert_eq!(m.read_memory(0xfb), 128 + 5);
    let ram = [
        (0x9c80, w(0xc0)),
        (0x9d00, w(0x80)),
        (0x2000, w(0x11)),
        (0xa000, w(0x22)),
        (0x2000, R),
        (0xa000, R),
        (0x9c80, w(0x80)),
        (0x2000, w(0x33)),
        (0x2000, R),
        (0x9d80, w(0)),
        (0x0400, w(0x44)),
        (0x9800, w(0x55)),
        (0x0400, R),
        (0x9800, R),
    ];
    assert_eq!(access(&mut m, &ram), [0x11, 0x22, 0x11, 0x44, 0x55]);
    let battery = m.changed_nvram().unwrap().to_vec();
    assert_eq!((battery[0x400], battery[0x1800]), (0x44, 0x55));
    m.set_nvram(&vec![7; 0x2000]).unwrap();
    assert_eq!(access(&mut m, &[(0x0800, R)]), [7]);
    assert!(m.set_nvram(&[0; 5]).is_err());
}

#[test]
fn behr_bonz_takes_one_bank_until_the_button() {
    let Some(mut m) = with(BoardKind::BehrBonz, 0x20_0000) else {
        return;
    };
    access(&mut m, &[(0x9c00, w(9))]);
    run(&mut m, 200_000);
    assert_eq!(m.read_memory(0xfb), 18);
    let banks = access(
        &mut m,
        &[(0x9c00, w(3)), (0x3000, R), (0x5000, R), (0x7000, R)],
    );
    assert_eq!(banks, [19, 18, 19]);
    m.reset();
    run(&mut m, 200_000);
    assert_eq!(m.read_memory(0xfb), 0);
}

#[test]
fn flash_plugin_banks_protects_and_programs() {
    let Some(mut m) = with(BoardKind::FlashPlugin, 0x40_0000) else {
        return;
    };
    let program = |bank, config, value| {
        [
            (0x9800, w(bank)),
            (0x9801, w(config)),
            (0xa556, w(0xaa)),
            (0xa2a9, w(0x55)),
            (0xa556, w(0xa0)),
            (0xb800, w(value)),
            (0xb800, R),
            (0xb000, R),
            (0xb001, R),
        ]
    };
    assert_eq!(
        access(&mut m, &program(0x34, 0x41, 0x5a)),
        [0xff, 0x34, 1],
        "protected"
    );
    assert!(m.changed_cartridge().is_none());
    let saved = m.save_state();
    assert_eq!(access(&mut m, &program(0x34, 0x01, 0x5a)), [0x5a, 0x34, 1]);
    let crt = m.changed_cartridge().unwrap();
    let programmed = m.save_state();
    m.load_state(&saved).unwrap();
    assert!(m.changed_cartridge().is_none());
    assert_eq!(
        access(&mut m, &[(0xb800, R)]),
        [0xff],
        "the state brings the old contents back"
    );
    m.load_state(&programmed).unwrap();
    assert_eq!(access(&mut m, &[(0xb800, R)]), [0x5a]);
    m.load_cartridge("crt", &crt).unwrap();
    let banks = [(0x9800, w(0x34)), (0x9801, w(0x41)), (0xb800, R)];
    assert_eq!(access(&mut m, &banks), [0x5a], "the file holds it");
    // RAM123 and BLK1 share their RAM.
    let ram = [
        (0x9801, w(0x48)),
        (0x0400, w(0x77)),
        (0x9801, w(0x58)),
        (0x2400, R),
        (0x9801, w(0xc0)),
        (0x9800, w(9)),
        (0xb000, R),
    ];
    assert_eq!(access(&mut m, &ram), [0x77, 0x34]);
}

#[test]
fn final_expansion_unlocks_banks_and_switches_blocks_off() {
    let Some(mut m) = with(BoardKind::FinalExpansion, 0x8_0000) else {
        return;
    };
    let locked = access(&mut m, &[(0xb000, R), (0x9c02, w(0x45)), (0xb000, R)]);
    assert_eq!(locked, [3, 3]);
    let open = [
        (0xa000, w(0)),
        (0x9c02, w(0x45)),
        (0x3000, R),
        (0xb000, R),
        (0x2000, w(0x66)),
        (0x9c02, w(0x80)),
        (0x2000, R),
        (0x9c02, w(0x82)),
        (0x2000, w(0x67)),
        (0x2000, R),
        (0x9c02, w(0xc2)),
        (0x2000, R),
        (0x9c02, R),
    ];
    assert_eq!(access(&mut m, &open), [20, 23, 0x66, 0x66, 0x67, 0xc2]);
    // Address lines 13 and 14 turned: BLK1 shows BLK5's part.
    let turned = access(&mut m, &[(0x9c02, w(0x41)), (0x9c03, w(0x60)), (0x3000, R)]);
    assert_eq!(turned, [7]);
    let program = [
        (0x9c03, w(0)),
        (0x9c02, w(0x2f)),
        (0x2555, w(0xaa)),
        (0x22aa, w(0x55)),
        (0x2555, w(0xa0)),
        (0x3800, w(0x12)),
        (0x3800, R),
    ];
    assert_eq!(access(&mut m, &program), [0x12]);
    assert!(m.changed_cartridge().is_some());
}

#[test]
fn ultimem_maps_flash_and_ram_and_hides_its_registers() {
    let Some(mut m) = with(BoardKind::UltiMem, 0x100_0000) else {
        return;
    };
    let accesses = [
        (0x9ff3, R),
        (0x9ff8, w(0x23)),
        (0x9ff9, w(0x04)),
        (0x9ff2, w(0x41)),
        (0x3000, R),
        (0x3001, R),
        (0x9ff2, w(0x43)),
        (0x2000, w(0x99)),
        (0x9ff2, w(0x42)),
        (0x2000, w(0x11)),
        (0x2000, R),
        (0x9ff0, w(0x80)),
        (0x9ff2, w(0x40)),
        (0x2000, R),
        (0x9f55, R),
        (0x9faa, R),
        (0x9f01, R),
        (0x9ff2, R),
    ];
    let read = access(&mut m, &accesses);
    assert_eq!(read[..5], [0x11, 0x23, 0x04, 0x99, 0x99]);
    assert_eq!(read[8], 0x42, "the registers are back as they were");
    // The upper of the two chips erases its own sector.
    let erase = [
        (0x9ff2, w(0x41)),
        (0x2aaa, w(0xaa)),
        (0x2555, w(0x55)),
        (0x2aaa, w(0x80)),
        (0x2aaa, w(0xaa)),
        (0x2555, w(0x55)),
        (0x2000, w(0x30)),
    ];
    access(&mut m, &erase);
    m.load(0x033c, &[0x4c, 0x3c, 0x03]);
    m.set_pc(0x033c);
    run(&mut m, 600_000);
    let after = [(0x3000, R), (0x9ff9, w(0)), (0x3000, R)];
    assert_eq!(access(&mut m, &after), [0xff, 0x23]);
}
