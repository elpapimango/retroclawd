//! Disk DMA, DSKBYTR, the sync word, write protection and the change line (facts F4-F7, F11-F14), driven through the bus with a made-up ROM.
use amiga::adf::{ADF_SIZE, Adf, GAP_WORDS, SECTOR_WORDS, TRACK_WORDS};
use amiga::{Bus, Config};
use m68k::{Bus as M68kBus, FunctionCode, Size};

const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;
const DFF: u32 = 0xDFF000;

fn image(seed: u8) -> Vec<u8> {
    (0..ADF_SIZE)
        .map(|i| {
            (i as u32)
                .wrapping_mul(2_654_435_761)
                .rotate_left(u32::from(seed)) as u8
                ^ seed
        })
        .collect()
}

fn bus() -> Bus {
    let mut b = Bus::unchecked(&Config::a500(vec![0u8; 262_144]));
    // the system drops the overlay
    b.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
    b.write(0xBFE001, Size::Byte, 0x00, FC).unwrap();
    b.insert_disk_loaded(0, image(1)).unwrap();
    b
}

fn reg(b: &mut Bus, o: u32, v: u16) {
    b.write(DFF + o, Size::Word, u32::from(v), FC).unwrap();
}

fn rd(b: &mut Bus, o: u32) -> u16 {
    b.read(DFF + o, Size::Word, FC).unwrap() as u16
}

fn motor_on(b: &mut Bus) {
    // the pins are set before they are made outputs: an output of 0 would step the head
    b.write(0xBFD100, Size::Byte, 0xFF, FC).unwrap();
    b.write(0xBFD300, Size::Byte, 0xFF, FC).unwrap();
    b.write(0xBFD100, Size::Byte, 0x7F, FC).unwrap();
    b.write(0xBFD100, Size::Byte, 0x77, FC).unwrap();
}

fn start_dma(b: &mut Bus, at: u32, len_and_flags: u16) {
    reg(b, 0x20, (at >> 16) as u16);
    reg(b, 0x22, at as u16);
    reg(b, 0x96, 0x8210);
    reg(b, 0x24, len_and_flags);
    reg(b, 0x24, len_and_flags);
}

fn words(b: &Bus, at: u32, n: usize) -> Vec<u16> {
    (0..n)
        .map(|i| {
            u16::from(b.peek8(at + 2 * i as u32)) << 8 | u16::from(b.peek8(at + 2 * i as u32 + 1))
        })
        .collect()
}

#[test]
fn dskbytr_reports_sync_and_data_ready() {
    let mut b = bus();
    motor_on(&mut b);
    reg(&mut b, 0x7E, 0x4489);
    let mut seen_equal = false;
    let mut ready_then_clear = false;
    for _ in 0..800_000 {
        b.run_colour_clocks(1);
        let v = rd(&mut b, 0x1A);
        if v & 0x8000 != 0 && rd(&mut b, 0x1A) & 0x8000 == 0 {
            ready_then_clear = true;
        }
        if v & 0x1000 != 0 {
            seen_equal = true;
            break;
        }
    }
    assert!(
        ready_then_clear,
        "bit 15 is set by a new byte and cleared by the read"
    );
    assert!(seen_equal, "bit 12 shows the word equal to DSKSYNC");
}

#[test]
fn dma_with_one_dsklen_write_does_not_start() {
    let mut b = bus();
    motor_on(&mut b);
    reg(&mut b, 0x20, 0);
    reg(&mut b, 0x22, 0x8000);
    reg(&mut b, 0x96, 0x8210);
    reg(&mut b, 0x24, 0x8010);
    b.run_colour_clocks(5000);
    assert_eq!(words(&b, 0x8000, 4), [0, 0, 0, 0]);
    assert_eq!(rd(&mut b, 0x1E) & 2, 0, "no DSKBLK");
}

#[test]
fn two_dsklen_writes_move_the_words_that_pass_the_head() {
    let mut b = bus();
    motor_on(&mut b);
    let track = Adf::from_bytes(image(1)).unwrap().mfm_track(0, 0);
    start_dma(&mut b, 0x8000, 0x8000 | 64);
    b.run_colour_clocks(64 * 112 + 400);
    assert_ne!(rd(&mut b, 0x1E) & 2, 0, "DSKBLK after the last word");
    let got = words(&b, 0x8000, 64);
    let at = (0..TRACK_WORDS).find(|&p| (0..64).all(|k| track[(p + k) % TRACK_WORDS] == got[k]));
    assert!(
        at.is_some(),
        "the buffer holds 64 consecutive words of the track"
    );
    assert_eq!(words(&b, 0x8000 + 128, 2), [0, 0], "and no more");
}

#[test]
fn wordsync_starts_after_the_sync_word() {
    let mut b = bus();
    motor_on(&mut b);
    reg(&mut b, 0x7E, 0x4489);
    reg(&mut b, 0x9E, 0x8400);
    start_dma(&mut b, 0x8000, 0x8000 | 8);
    b.run_colour_clocks(TRACK_WORDS as u64 * 112 + 2000);
    assert_ne!(rd(&mut b, 0x1E) & 2, 0, "DSKBLK");
    assert_ne!(rd(&mut b, 0x1E) & 0x1000, 0, "DSKSYN");
    let got = words(&b, 0x8000, 3);
    // the pair of sync words: the first one matched and was not transferred, the second one is the first word of the buffer
    assert_eq!(got[0], 0x4489);
    assert_ne!(got[1], 0x4489);
}

#[test]
fn length_zero_does_not_hang_or_write() {
    let mut b = bus();
    motor_on(&mut b);
    start_dma(&mut b, 0x8000, 0x8000);
    b.run_colour_clocks(1000);
    assert_ne!(
        rd(&mut b, 0x1E) & 2,
        0,
        "DSKBLK comes after about a word time"
    );
    assert_eq!(words(&b, 0x8000, 4), [0, 0, 0, 0]);
}

/// Writes the track of another disk through the write DMA.
fn write_other_track(b: &mut Bus, other: &Adf) {
    let track = other.mfm_track(0, 0);
    for (i, w) in track.iter().enumerate() {
        b.poke8(0x10000 + 2 * i as u32, (w >> 8) as u8);
        b.poke8(0x10000 + 2 * i as u32 + 1, *w as u8);
    }
    motor_on(b);
    // the drive must be at track 0 on side 0: it is at power-on, and /SIDE high selects side 0 (the 0x77 value)
    start_dma(b, 0x10000, 0xC000 | TRACK_WORDS as u16);
    b.run_colour_clocks(TRACK_WORDS as u64 * 112 + 2000);
}

#[test]
fn a_write_goes_into_the_image() {
    let mut b = bus();
    let other = Adf::from_bytes(image(2)).unwrap();
    write_other_track(&mut b, &other);
    assert_ne!(rd(&mut b, 0x1E) & 2, 0, "DSKBLK at the end of the write");
    let now = b.disk_image(0).unwrap();
    assert_eq!(
        &now[..11 * 512],
        &other.bytes()[..11 * 512],
        "track 0 now holds the other disk's sectors"
    );
    assert_eq!(
        &now[11 * 512..],
        &image(1)[11 * 512..],
        "the other tracks are untouched"
    );
}

#[test]
fn a_write_to_a_write_protected_disk_changes_nothing() {
    let mut b = bus();
    b.protect_disk(0, true);
    let other = Adf::from_bytes(image(2)).unwrap();
    write_other_track(&mut b, &other);
    assert_eq!(b.disk_image(0).unwrap(), image(1));
}

#[test]
fn a_disk_change_shows_on_cia_a_until_a_step() {
    // /CHNG is bit 2 of CIA-A port A, valid while DF0 is selected
    let mut b = bus();
    b.write(0xBFD300, Size::Byte, 0xFF, FC).unwrap();
    b.write(0xBFD100, Size::Byte, 0xF7 | 2, FC).unwrap();
    let pra = |b: &mut Bus| b.read(0xBFE001, Size::Byte, FC).unwrap() as u8;
    assert_ne!(
        pra(&mut b) & 4,
        0,
        "no change flag with the disk there since power-on"
    );
    let mut other = Bus::unchecked(&Config::a500(vec![0u8; 262_144]));
    other.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
    other.write(0xBFD300, Size::Byte, 0xFF, FC).unwrap();
    other.write(0xBFD100, Size::Byte, 0xF7 | 2, FC).unwrap();
    assert_eq!(pra(&mut other) & 4, 0, "an empty drive asserts /CHNG");
}

#[test]
fn the_gap_and_sector_layout_constants_add_up_to_a_track() {
    assert_eq!(GAP_WORDS + 11 * SECTOR_WORDS, TRACK_WORDS);
}
