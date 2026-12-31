use super::*;

fn disk() -> d64::D64 {
    d64::D64::blank_formatted(d64::Variant::Track35, *b"AB")
}

fn assert_clean<I: Image>(image: &I) {
    let found = cbm_dos::validate(image);
    assert!(found.is_clean(), "{:?}", found.problems);
}

/// `OPEN n,8,channel,"name"`.
fn open<I: Image>(drive: &mut VirtualDrive, image: &mut I, channel: u8, name: &[u8]) {
    send(drive, image, 0xF0 | channel, name);
}

/// `PRINT#` to a channel (without the carriage return BASIC adds).
fn print<I: Image>(drive: &mut VirtualDrive, image: &mut I, channel: u8, bytes: &[u8]) {
    send(drive, image, 0x60 | channel, bytes);
}

fn send<I: Image>(drive: &mut VirtualDrive, image: &mut I, second: u8, bytes: &[u8]) {
    drive.listen();
    drive.second(image, second);
    bytes.iter().for_each(|&b| drive.receive(b));
    drive.unlisten(image);
}

fn close<I: Image>(drive: &mut VirtualDrive, image: &mut I, channel: u8) {
    send(drive, image, 0xE0 | channel, &[]);
}

/// Reads a channel to its end of file.
fn input(drive: &mut VirtualDrive, channel: u8) -> Vec<u8> {
    drive.talk();
    drive.talk_second(0x60 | channel);
    let mut out = Vec::new();
    loop {
        let (byte, status) = drive.send();
        if status & STATUS_READ_TIMEOUT != 0 {
            break;
        }
        out.push(byte);
        if status & STATUS_EOI != 0 {
            break;
        }
    }
    drive.untalk();
    out
}

fn status(drive: &mut VirtualDrive) -> String {
    String::from_utf8(input(drive, 15)).unwrap()
}

#[test]
fn a_seq_file_is_written_read_and_appended() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    assert_eq!(status(&mut drive), "73,CBM DOS V2.6 1541,00,00\r");
    assert_eq!(status(&mut drive), "00, OK,00,00\r");
    open(&mut drive, &mut image, 2, b"0:DATA,S,W");
    print(&mut drive, &mut image, 2, b"ONE\r");
    print(&mut drive, &mut image, 2, b"TWO\r");
    close(&mut drive, &mut image, 2);
    open(&mut drive, &mut image, 3, b"DATA,S,A");
    print(&mut drive, &mut image, 3, b"THREE\r");
    close(&mut drive, &mut image, 3);
    assert_eq!(status(&mut drive), "00, OK,00,00\r");
    open(&mut drive, &mut image, 4, b"DA*");
    assert_eq!(input(&mut drive, 4), b"ONE\rTWO\rTHREE\r");
    assert_clean(&image);
}

#[test]
fn failures_are_told_on_the_error_channel() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    open(&mut drive, &mut image, 2, b"NONE,S,R");
    assert_eq!(status(&mut drive), "62,FILE NOT FOUND,00,00\r");
    assert_eq!(input(&mut drive, 2), b"");
    cbm_dos::save_program(&mut image, b"GAME", b"\x01\x08X", false).unwrap();
    open(&mut drive, &mut image, 1, b"GAME");
    assert_eq!(status(&mut drive), "63,FILE EXISTS,00,00\r");
    open(&mut drive, &mut image, 2, b"GAME,S,R");
    assert_eq!(status(&mut drive), "64,FILE TYPE MISMATCH,00,00\r");
    open(&mut drive, &mut image, 1, b"A*");
    assert_eq!(status(&mut drive), "33,SYNTAX ERROR,00,00\r");
    open(&mut drive, &mut image, 15, b"XYZ");
    assert_eq!(status(&mut drive), "31,SYNTAX ERROR,00,00\r");
    // 664 blocks do not take 170 000 bytes.
    open(&mut drive, &mut image, 1, b"BIG");
    print(&mut drive, &mut image, 1, &vec![7; 170_000]);
    close(&mut drive, &mut image, 1);
    assert_eq!(status(&mut drive), "72,DISK FULL,00,00\r");
    assert!(cbm_dos::find(&image, b"BIG").is_none());
}

#[test]
fn commands_work_on_files() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    for name in [&b"A1"[..], b"A2", b"B"] {
        cbm_dos::save_file(&mut image, name, FileKind::Seq, name, false).unwrap();
    }
    let free = cbm_dos::free_blocks(&image);
    print(&mut drive, &mut image, 15, b"C0:BOTH=0:A1,0:A2\r");
    open(&mut drive, &mut image, 2, b"BOTH");
    assert_eq!(input(&mut drive, 2), b"A1A2");
    print(&mut drive, &mut image, 15, b"S0:A*");
    assert_eq!(status(&mut drive), "01,FILES SCRATCHED,02,00\r");
    print(&mut drive, &mut image, 15, b"R0:C=B");
    assert_eq!(status(&mut drive), "00, OK,00,00\r");
    print(&mut drive, &mut image, 15, b"V");
    assert_eq!(cbm_dos::free_blocks(&image), free + 1);
    assert_clean(&image);
    print(&mut drive, &mut image, 15, b"N0:NEW DISK,XY");
    assert!(cbm_dos::directory(&image).is_empty());
    assert_eq!(cbm_dos::free_blocks(&image), 664);
    assert_clean(&image);
}

#[test]
fn the_directory_reads_as_a_basic_program() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    print(&mut drive, &mut image, 15, b"N0:TEST,ID");
    cbm_dos::save_program(&mut image, b"HELLO", &[0; 600], false).unwrap();
    cbm_dos::save_file(&mut image, b"NOTES", FileKind::Seq, b"X", false).unwrap();
    open(&mut drive, &mut image, 0, b"$");
    let listing = input(&mut drive, 0);
    assert_eq!(&listing[..2], &[1, 4]);
    let mut at = 2;
    let mut lines = Vec::new();
    while listing[at..at + 2] != [0, 0] {
        let end = at + 4 + listing[at + 4..].iter().position(|&b| b == 0).unwrap();
        let number = u16::from_le_bytes([listing[at + 2], listing[at + 3]]);
        lines.push((
            number,
            String::from_utf8_lossy(&listing[at + 4..end]).into_owned(),
        ));
        at = end + 1;
    }
    assert_eq!(lines[0], (0, "\x12\"TEST            \" ID 2A".to_string()));
    assert_eq!(lines[1], (3, "   \"HELLO\"            PRG  ".to_string()));
    assert_eq!(lines[2], (1, "   \"NOTES\"            SEQ  ".to_string()));
    assert_eq!(lines[3].0, 660);
    assert_eq!(lines.len(), 4);
    open(&mut drive, &mut image, 0, b"$0:*=S");
    let listing = input(&mut drive, 0);
    assert!(!listing.windows(5).any(|w| w == b"HELLO"));
    assert!(listing.windows(5).any(|w| w == b"NOTES"));
}

fn records_survive<I: Image>(mut image: I) {
    let mut drive = VirtualDrive::default();
    let free = cbm_dos::free_blocks(&image);
    open(&mut drive, &mut image, 2, b"ADDRESSES,L,\x50");
    assert_eq!(status(&mut drive), "00, OK,00,00\r");
    // Record 1000 makes the file 315 sectors long, with three side sectors.
    for (number, text) in [(1u16, &b"FIRST"[..]), (1000, b"LAST"), (7, b"SEVENTH")] {
        let [lo, hi] = number.to_le_bytes();
        print(&mut drive, &mut image, 15, &[b'P', 0x62, lo, hi, 1]);
        print(&mut drive, &mut image, 2, text);
        // As the DOS does, for a record the file did not have yet (the first record comes with its 254-byte block).
        let expected = if number == 1000 {
            "50,RECORD NOT PRESENT,00,00\r"
        } else {
            "00, OK,00,00\r"
        };
        assert_eq!(status(&mut drive), expected, "record {number}");
    }
    close(&mut drive, &mut image, 2);
    let mut drive = VirtualDrive::default();
    open(&mut drive, &mut image, 3, b"ADDRESSES");
    print(&mut drive, &mut image, 15, &[b'P', 3, 0xE8, 3, 1]);
    assert_eq!(input(&mut drive, 3), b"LAST");
    print(&mut drive, &mut image, 15, &[b'P', 3, 7, 0, 3]);
    assert_eq!(input(&mut drive, 3), b"VENTH");
    assert_eq!(input(&mut drive, 3), [0xFF]);
    print(&mut drive, &mut image, 15, &[b'P', 3, 0, 8, 1]);
    assert_eq!(status(&mut drive), "50,RECORD NOT PRESENT,00,00\r");
    print(&mut drive, &mut image, 15, &[b'P', 3, 1, 0, 1]);
    print(&mut drive, &mut image, 3, &[b'X'; 81]);
    assert_eq!(status(&mut drive), "51,OVERFLOW IN RECORD,00,00\r");
    // (The validator only warns about side sectors: it does not know them.)
    assert_eq!(cbm_dos::validate(&image).errors(), 0);
    let used = cbm_dos::free_blocks(&image);
    print(&mut drive, &mut image, 15, b"V");
    assert_eq!(cbm_dos::free_blocks(&image), used);
    print(&mut drive, &mut image, 15, b"S:ADDRESSES");
    assert_eq!(cbm_dos::free_blocks(&image), free);
}

#[test]
fn relative_files_keep_their_records() {
    records_survive(disk());
    records_survive(d81::D81::blank_formatted(*b"AB"));
}

#[test]
fn sectors_are_read_and_written_through_a_buffer() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    open(&mut drive, &mut image, 5, b"#");
    print(&mut drive, &mut image, 15, b"B-P:5,0");
    print(&mut drive, &mut image, 5, b"SECTOR DATA");
    print(&mut drive, &mut image, 15, b"U2:5 0 17 3");
    assert_eq!(&image.read(17, 3).unwrap()[..11], b"SECTOR DATA");
    print(&mut drive, &mut image, 15, b"U1:5,0,17,3");
    assert_eq!(input(&mut drive, 5).len(), 256);
    print(&mut drive, &mut image, 15, b"U1:5 0 36 0");
    assert_eq!(status(&mut drive), "66,ILLEGAL TRACK OR SECTOR,36,00\r");
    print(&mut drive, &mut image, 15, b"B-A:0 17 3");
    assert!(!image.is_free(17, 3));
    print(&mut drive, &mut image, 15, b"B-A:0 17 3");
    assert_eq!(status(&mut drive), "65,NO BLOCK,17,04\r");
}

#[test]
fn a_damaged_relative_file_does_not_open() {
    let (mut drive, mut image) = (VirtualDrive::default(), disk());
    open(&mut drive, &mut image, 2, b"ADDRESSES,L,\x50");
    print(&mut drive, &mut image, 15, &[b'P', 2, 0xE8, 3, 1]);
    print(&mut drive, &mut image, 2, b"LAST");
    close(&mut drive, &mut image, 2);
    let entry = cbm_dos::find(&image, b"ADDRESSES").unwrap();
    assert!(RelFile::open(&image, &entry).is_some_and(|f| f.is_valid()));
    // The first side sector is now also the last: the others are missing.
    let (track, sector) = rel::side_sectors_start(&image, &entry);
    let mut side = image.read(track, sector).unwrap();
    side[0] = 0;
    image.write(track, sector, &side);
    assert!(RelFile::open(&image, &entry).is_none());
}

#[test]
fn a_state_that_does_not_hold_together_is_noticed() {
    let drive = VirtualDrive::default();
    assert!(drive.is_valid());
    let damage: [fn(&mut VirtualDrive); 5] = [
        |d| d.channels.truncate(3),
        |d| d.message_at = d.message.len(),
        |d| d.talking = Some(16),
        |d| d.listening = Listening::Data(200),
        |d| {
            d.channels[2] = Some(Channel::Buffer {
                data: vec![0; 10],
                at: 0,
                length: 256,
            });
        },
    ];
    for (n, damage) in damage.iter().enumerate() {
        let mut drive = drive.clone();
        damage(&mut drive);
        assert!(!drive.is_valid(), "damage {n}");
    }
}
