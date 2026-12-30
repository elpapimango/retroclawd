//! The C128's kernal talking to the real 1571/1541/1581 DOS over the IEC bus
//! (`drive-link`). ROM-gated (`roms/c128`, `roms/c64/VC15xx`); run with
//! `--release -- --ignored`.

use c128::{C128, C128Key, Roms};
use drive_link::{Disk, DriveKind, DriveLink, IecHost};
use machine::Machine;

fn read(path: &str) -> Option<Vec<u8>> {
    std::fs::read(format!("{}/../../../{path}", env!("CARGO_MANIFEST_DIR"))).ok()
}

fn machine() -> Option<C128> {
    let mut basic = read("roms/c128/basiclo-318018-04.bin")?;
    basic.extend(read("roms/c128/basichi-318019-04.bin")?);
    Some(
        C128::new(Roms {
            basic,
            kernal: read("roms/c128/kernal-318020-05.bin")?,
            chargen: read("roms/c128/chargen-390059-01.bin")?,
            c64_basic: read("roms/c128/basic64-901226-01.bin")?,
            c64_kernal: read("roms/c128/kernal64-901227-03.bin")?,
        })
        .unwrap(),
    )
}

struct Host<'a>(&'a mut C128);

impl IecHost for Host<'_> {
    fn iec_output(&self) -> (bool, bool, bool) {
        self.0.iec_output()
    }
    fn set_iec_input(&mut self, clock: bool, data: bool) {
        self.0.set_iec_input(clock, data);
    }
    fn take_fast_byte(&mut self) -> Option<u8> {
        self.0.take_fast_byte()
    }
    fn receive_fast_byte(&mut self, byte: u8) {
        self.0.receive_fast_byte(byte);
    }
    fn clock_hz(&self) -> u64 {
        self.0.clock_hz()
    }
}

fn run(m: &mut C128, link: &mut DriveLink, cycles: u64) {
    let mut total = 0u64;
    while total < cycles {
        let used = m.step();
        link.after_host_step(&mut Host(m), used);
        total += u64::from(used);
    }
}

fn tap(m: &mut C128, link: &mut DriveLink, key: C128Key) {
    m.press_key(key);
    run(m, link, 60_000);
    m.release_key(key);
    run(m, link, 60_000);
}

fn type_text(m: &mut C128, link: &mut DriveLink, text: &str) {
    use C128Key::*;
    for ch in text.chars() {
        let key = match ch.to_ascii_uppercase() {
            'A' => A,
            'B' => B,
            'C' => C,
            'D' => D,
            'E' => E,
            'F' => F,
            'G' => G,
            'H' => H,
            'I' => I,
            'J' => J,
            'K' => K,
            'L' => L,
            'M' => M,
            'N' => N,
            'O' => O,
            'P' => P,
            'Q' => Q,
            'R' => R,
            'S' => S,
            'T' => T,
            'U' => U,
            'V' => V,
            'W' => W,
            'X' => X,
            'Y' => Y,
            'Z' => Z,
            '0' => Digit0,
            '1' => Digit1,
            '2' => Digit2,
            '3' => Digit3,
            '4' => Digit4,
            '5' => Digit5,
            '6' => Digit6,
            '7' => Digit7,
            '8' => Digit8,
            '9' => Digit9,
            ' ' => Space,
            '*' => Asterisk,
            ',' => Comma,
            '\n' => Return,
            '"' | '$' => {
                m.press_key(LeftShift);
                tap(m, link, if ch == '"' { Digit2 } else { Digit4 });
                m.release_key(LeftShift);
                run(m, link, 60_000);
                continue;
            }
            other => panic!("no key for {other:?}"),
        };
        tap(m, link, key);
    }
}

fn screen(m: &C128) -> String {
    (0..25)
        .map(|row| {
            (0..40)
                .map(|col| match m.read_memory(0x0400 + row * 40 + col) & 0x7F {
                    c @ 0x01..=0x1A => (b'A' + c - 1) as char,
                    c @ 0x20..=0x3F => c as char,
                    _ => ' ',
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn with_drive(kind: DriveKind, rom: &str, disk: Disk) -> Option<(C128, DriveLink)> {
    let mut m = machine()?;
    let mut link = DriveLink::new(kind, read(rom)?, 8).unwrap();
    link.attach_disk(disk).unwrap();
    run(&mut m, &mut link, 8_000_000);
    Some((m, link))
}

#[test]
#[ignore = "runs the real ROMs; use --release"]
fn a_1571_lists_a_d64_directory_for_the_c128_kernal() {
    let Some(image) = read("software/c64/Donkey Kong (Ocean) (Europe).D64") else {
        return;
    };
    let disk = Disk::Gcr(c1541::Medium::D64(d64::D64::parse(&image).unwrap()));
    let Some((mut m, mut link)) = with_drive(DriveKind::C1571, "roms/c64/VC1571", disk) else {
        return;
    };
    type_text(&mut m, &mut link, "DIRECTORY\n");
    run(&mut m, &mut link, 12_000_000);
    let text = screen(&m);
    assert!(text.contains("BLOCKS FREE"), "{text}");
}

#[test]
#[ignore = "runs the real ROMs; use --release"]
fn a_1581_lists_a_blank_d81_for_the_c128_kernal() {
    let disk = Disk::D81(d81::D81::blank_formatted(*b"81"));
    let Some((mut m, mut link)) = with_drive(DriveKind::C1581, "roms/c64/VC1581", disk) else {
        return;
    };
    type_text(&mut m, &mut link, "DIRECTORY\n");
    run(&mut m, &mut link, 12_000_000);
    let text = screen(&m);
    assert!(text.contains("3160 BLOCKS FREE"), "{text}");
}

#[test]
#[ignore = "runs the real ROMs; use --release"]
fn the_c64_mode_kernal_loads_a_directory_from_a_1541() {
    let Some(image) = read("software/c64/Donkey Kong (Ocean) (Europe).D64") else {
        return;
    };
    let disk = Disk::Gcr(c1541::Medium::D64(d64::D64::parse(&image).unwrap()));
    let Some((mut m, mut link)) = with_drive(
        DriveKind::C1541,
        "roms/1541/dos1541-325302-01+901229-05.bin",
        disk,
    ) else {
        return;
    };
    type_text(&mut m, &mut link, "GO64\nY\n");
    run(&mut m, &mut link, 6_000_000);
    assert!(m.mmu().c64_mode());
    type_text(&mut m, &mut link, "LOAD\"$\",8\n");
    run(&mut m, &mut link, 12_000_000);
    type_text(&mut m, &mut link, "LIST\n");
    run(&mut m, &mut link, 4_000_000);
    let text = screen(&m);
    assert!(text.contains("BLOCKS FREE"), "{text}");
}

/// The VDC text screen; `ascii` shows codes `0x20..=0x7E` as plain ASCII
/// (CP/M writes them that way) instead of screen codes.
fn screen80_as(m: &C128, ascii: bool) -> String {
    let ram = m.vdc_ram();
    let start = usize::from(m.vdc_register(12)) << 8 | usize::from(m.vdc_register(13));
    (0..25)
        .map(|row| {
            (0..80)
                .map(|col| match ram[(start + row * 80 + col) & 0xFFFF] & 0x7F {
                    c @ 0x01..=0x1A if !ascii => (b'A' + c - 1) as char,
                    c @ 0x20..=0x7E if ascii || c < 0x40 => c as char,
                    _ => ' ',
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The CP/M Plus system disk (a CBM-format `.d64` with a boot sector) boots on
/// the Z80 through the real 1571 DOS: `BOOT` hands the machine to the Z80, whose
/// BIOS calls the 8502 for every disk read and gets the machine back where it
/// stopped, until CP/M prints its banner and `A>` prompt on the VDC.
#[test]
#[ignore = "runs the real ROMs for two emulated minutes; use --release"]
fn the_cpm_plus_system_disk_boots_to_the_a_prompt() {
    let Some(image) = read("software/c128/c128-cpm.system.622-3282252-1.d64") else {
        return;
    };
    let disk = Disk::Gcr(c1541::Medium::D64(d64::D64::parse(&image).unwrap()));
    let (Some(mut m), Some(rom)) = (machine(), read("roms/c64/VC1571")) else {
        return;
    };
    // The kernal reads the 40/80 key at reset, so set it before running.
    m.set_80_columns(true);
    let mut link = DriveLink::new(DriveKind::C1571, rom, 8).unwrap();
    link.attach_disk(disk).unwrap();
    run(&mut m, &mut link, 8_000_000);
    type_text(&mut m, &mut link, "BOOT\n");
    run(&mut m, &mut link, 120 * 985_248);
    assert_eq!(m.cpu_name(), "Z80", "CP/M runs on the Z80");
    let text = screen80_as(&m, true);
    assert!(text.contains("CP/M 3.0"), "{text}");
    assert!(text.contains("Commodore 128"), "{text}");
    assert!(text.contains("A>"), "{text}");
}

/// Types a line and runs until BASIC says `READY.` below it; the cycles that took.
fn command(m: &mut C128, link: &mut DriveLink, line: &str) -> u64 {
    type_text(m, link, line);
    let mut cycles = 0;
    while !screen(m).trim_end().ends_with("\nREADY.") {
        run(m, link, 1000);
        cycles += 1000;
        assert!(cycles < 200_000_000, "{}", screen(m));
    }
    cycles
}

/// LOAD and SAVE over the fast serial bus: the kernal's burst load from all three drives.
#[test]
#[ignore = "runs the real ROMs; use --release"]
fn the_kernal_bursts_a_program_in() {
    let mut program = vec![0x00, 0x20];
    program.extend((0..20_000).map(|at| (at * 13 / 5) as u8));
    for (kind, rom) in [
        (DriveKind::C1571, "roms/c64/VC1571"),
        (DriveKind::C1570, "roms/c64/VC1570"),
        (DriveKind::C1581, "roms/c64/VC1581"),
    ] {
        let mut d71 = d71::D71::blank_formatted(*b"01");
        d71.save_program(b"X", &program, false).unwrap();
        let disk = match kind {
            DriveKind::C1581 => {
                let mut d81 = d81::D81::blank_formatted(*b"01");
                d81.save_program(b"X", &program, false).unwrap();
                Disk::D81(d81)
            }
            _ => Disk::Gcr(c1541::Medium::D71(d71)),
        };
        let Some((mut m, mut link)) = with_drive(kind, rom, disk) else {
            return;
        };
        let cycles = command(&mut m, &mut link, "BLOAD\"X\"\n");
        m.load(0xFF00, &[0x3F]); // all RAM
        let got: Vec<u8> = (0..20_000).map(|at| m.read_memory(0x2000 + at)).collect();
        m.load(0xFF00, &[0]);
        println!("{}: {cycles} cycles", kind.name());
        assert!(got == program[2..], "{}", screen(&m));
        // The ordinary protocol takes 50 million.
        assert!(cycles < 12_000_000);
        if kind != DriveKind::C1570 {
            command(&mut m, &mut link, "BSAVE\"Y\",B0,P8192 TO P28192\n");
            run(&mut m, &mut link, 5_000_000);
            let image = link.take_modified_disk_image().unwrap();
            let saved = match kind {
                DriveKind::C1581 => {
                    let disk = d81::D81::parse(&image).unwrap();
                    {
                        let entries = disk.directory_entries();
                        let entry = d81::D81::find_program(&entries, b"Y");
                        disk.read_file(entry.unwrap()).unwrap()
                    }
                }
                _ => {
                    let disk = d71::D71::parse(&image).unwrap();
                    {
                        let entries = disk.directory_entries();
                        let entry = d71::D71::find_program(&entries, b"Y");
                        disk.read_file(entry.unwrap()).unwrap()
                    }
                }
            };
            assert!(
                saved == program,
                "{} bytes, {:02x?}\n{}",
                saved.len(),
                &saved[..8],
                screen(&m)
            );
        }
    }
}

/// scenarios/c128/burst_time.asm
const BURST_TIME: &[u8] = &[
    0xA2, 0x00, 0x8E, 0x06, 0x13, 0xA2, 0x00, 0x8E, 0x4E, 0x13, 0xA9, 0x00, 0x8D, 0x00, 0xFF, 0xA2,
    0x00, 0x20, 0x68, 0xFF, 0xA9, 0x01, 0xA2, 0x68, 0xA0, 0x13, 0x20, 0xBD, 0xFF, 0xA9, 0x01, 0xA2,
    0x08, 0xA0, 0x01, 0x20, 0xBA, 0xFF, 0xA9, 0xFF, 0x8D, 0x04, 0xDD, 0x8D, 0x05, 0xDD, 0x8D, 0x06,
    0xDD, 0x8D, 0x07, 0xDD, 0xA9, 0x51, 0x8D, 0x0F, 0xDD, 0xA9, 0x11, 0x8D, 0x0E, 0xDD, 0xA9, 0x00,
    0x20, 0xD5, 0xFF, 0xA9, 0x00, 0x8D, 0x0E, 0xDD, 0xA2, 0x03, 0xBD, 0x04, 0xDD, 0x9D, 0x00, 0x14,
    0xCA, 0x10, 0xF7, 0xAD, 0x06, 0x13, 0xD0, 0x08, 0xA9, 0x04, 0x8D, 0x06, 0x13, 0x4C, 0x05, 0x13,
    0xA9, 0x01, 0x8D, 0x08, 0x14, 0x4C, 0x65, 0x13, 0x58,
];

/// Prints how long a LOAD takes; `RC_BURST_OUT=DIR` also gets the disks, for the same program in VICE.
#[test]
#[ignore = "runs the real ROMs; use --release"]
fn how_long_a_burst_load_takes() {
    let mut program = vec![0x00, 0x20];
    program.extend((0..20_000).map(|at| (at * 13 / 5) as u8));
    let mut d71 = d71::D71::blank_formatted(*b"01");
    d71.save_program(b"X", &program, false).unwrap();
    let mut d81 = d81::D81::blank_formatted(*b"01");
    d81.save_program(b"X", &program, false).unwrap();
    if let Ok(dir) = std::env::var("RC_BURST_OUT") {
        std::fs::write(format!("{dir}/x.d71"), d71.to_bytes()).unwrap();
        std::fs::write(format!("{dir}/x.d81"), d81.to_bytes()).unwrap();
    }
    let gcr = Disk::Gcr(c1541::Medium::D71(d71));
    for (kind, rom, disk) in [
        (DriveKind::C1571, "roms/c64/VC1571", gcr),
        (DriveKind::C1581, "roms/c64/VC1581", Disk::D81(d81)),
    ] {
        let Some((mut m, mut link)) = with_drive(kind, rom, disk) else {
            return;
        };
        m.load(0x1300, BURST_TIME);
        m.set_pc(0x1300);
        while m.read_memory(0x1408) != 1 {
            run(&mut m, &mut link, 10_000);
        }
        for turn in [0x1400, 0x1404] {
            let left = [0, 1, 2, 3].map(|at| m.read_memory(turn + at));
            println!("{}: {} cycles", kind.name(), !u32::from_le_bytes(left));
        }
    }
}

/// scenarios/c128/burst.asm
const BURST: &[u8] = &[
    0xA9, 0x00, 0x8D, 0x30, 0x14, 0x8D, 0x00, 0xFF, 0xAA, 0x20, 0x68, 0xFF, 0xA9, 0x0F, 0xA2, 0x08,
    0xA0, 0x0F, 0x20, 0xBA, 0xFF, 0xA9, 0x00, 0x20, 0xBD, 0xFF, 0x20, 0xC0, 0xFF, 0xA2, 0x0F, 0x20,
    0xC9, 0xFF, 0xA0, 0x00, 0xB9, 0x01, 0x14, 0x20, 0xD2, 0xFF, 0xC8, 0xCC, 0x00, 0x14, 0xD0, 0xF4,
    0x20, 0xCC, 0xFF, 0xAD, 0x20, 0x14, 0x0D, 0x21, 0x14, 0xF0, 0x44, 0xA9, 0x00, 0x85, 0xFB, 0xA9,
    0x20, 0x85, 0xFC, 0x78, 0x2C, 0x0D, 0xDC, 0xA0, 0x00, 0xAD, 0x00, 0xDD, 0x49, 0x10, 0x8D, 0x00,
    0xDD, 0xA9, 0x08, 0x2C, 0x0D, 0xDC, 0xF0, 0xFB, 0xAD, 0x0C, 0xDC, 0x91, 0xFB, 0xE6, 0xFB, 0xD0,
    0x02, 0xE6, 0xFC, 0xAD, 0x20, 0x14, 0xD0, 0x03, 0xCE, 0x21, 0x14, 0xCE, 0x20, 0x14, 0xAD, 0x20,
    0x14, 0x0D, 0x21, 0x14, 0xD0, 0xD3, 0xAD, 0x00, 0xDD, 0x29, 0xEF, 0x8D, 0x00, 0xDD, 0x58, 0xA9,
    0x0F, 0x20, 0xC3, 0xFF, 0xA9, 0x01, 0x8D, 0x30, 0x14, 0x4C, 0x89, 0x13,
];

/// Runs one burst command and returns what the drive answered.
fn burst(m: &mut C128, link: &mut DriveLink, command: &[u8], answer: u16) -> Vec<u8> {
    m.load(0x1300, BURST);
    m.load(0x1400, &[command.len() as u8]);
    m.load(0x1401, command);
    m.load(0x1420, &answer.to_le_bytes());
    m.load(0x1430, &[0]);
    m.set_pc(0x1300);
    for _ in 0..200 {
        run(m, link, 100_000);
        if m.read_memory(0x1430) == 1 {
            return (0..u64::from(answer))
                .map(|at| m.read_memory(0x2000 + at))
                .collect();
        }
    }
    let got = u16::from_le_bytes([m.read_memory(0x1420), m.read_memory(0x1421)]);
    panic!(
        "{command:02x?} never came back, {got} of {answer} bytes missing, PC {:04x}",
        m.pc()
    );
}

/// A double-sided MFM disk in a 1571: the real DOS tells its format, reads both sides, writes and formats.
#[test]
#[ignore = "runs the real ROMs; use --release"]
fn a_1571_reads_and_writes_mfm_disks() {
    let mut disk = dsk::Disk::new(2);
    for (cylinder, head) in (0..40).flat_map(|c| [(c, 0), (c, 1)]) {
        let ids: Vec<[u8; 4]> = (1..=9).map(|r| [cylinder, head, r, 2]).collect();
        disk.format_track(cylinder, head, &ids, 0x4E, 0xE5);
        for index in 0..9 {
            let fill = cylinder * 18 + head * 9 + index as u8;
            disk.write_sector_at(cylinder, head, index, &[fill; 512], false);
        }
    }
    let Some((mut m, mut link)) = with_drive(DriveKind::C1571, "roms/c64/VC1571", Disk::Mfm(disk))
    else {
        return;
    };
    let inquire = burst(&mut m, &mut link, b"U0\x04", 1);
    println!("inquire {:02x}", inquire[0]);
    assert_eq!(inquire[0] & 0xBE, 0xA0, "MFM, 512-byte sectors, no error");
    for (side, track, sector) in [(0, 0, 1), (0, 39, 9), (0x10, 17, 5)] {
        let read = burst(
            &mut m,
            &mut link,
            &[b'U', b'0', side, track, sector, 1],
            513,
        );
        let fill = track * 18 + side / 16 * 9 + sector - 1;
        assert_eq!(
            read[0] & 0x0E,
            0,
            "side {side} track {track}: {:02x}",
            read[0]
        );
        assert!(
            read[1..].iter().all(|&byte| byte == fill),
            "{:02x?}",
            &read[1..17]
        );
    }
    // FORMAT MFM: both sides, no interleave, 1024-byte sectors, up to track 39, five of them, filled with $E5.
    let format = [b'U', b'0', 0x26, 0x80, 0, 3, 39, 5, 0, 0, 0xE5];
    let status = burst(&mut m, &mut link, &format, 0);
    assert!(status.is_empty());
    run(&mut m, &mut link, 60_000_000);
    let image = link
        .take_modified_disk_image()
        .expect("formatting changes the disk");
    let disk = dsk::parse(&image).unwrap();
    for (cylinder, head) in (0..40).flat_map(|c| [(c, 0), (c, 1)]) {
        let sectors: Vec<_> = (0..disk.sector_count(cylinder, head))
            .map(|index| disk.sector_at(cylinder, head, index).unwrap())
            .collect();
        let numbers: Vec<u8> = sectors.iter().map(|s| s.sector).collect();
        assert_eq!(numbers, [0, 1, 2, 3, 4], "{cylinder}/{head}");
        assert!(sectors.iter().all(|s| {
            (s.cylinder, s.head, s.size_code) == (cylinder, head, 3)
                && s.data.iter().all(|&byte| byte == 0xE5)
        }));
    }
}
