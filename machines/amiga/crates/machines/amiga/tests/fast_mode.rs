//! Fast mode (fact Z1): the Kickstart 1.3 screen is the accurate mode's; a state refuses the other mode. Needs `KS` (Kickstart 1.3).
use amiga::{Amiga, Config, Execution};

fn crc(m: &Amiga) -> u32 {
    let frame: Vec<u8> = m.frame().iter().flat_map(|p| p.to_le_bytes()).collect();
    crc32fast::hash(&frame)
}

fn boot(k: &[u8], mode: Execution, frames: u64) -> Amiga {
    let mut c = Config::a500(k.to_vec());
    c.execution = mode;
    let mut m = Amiga::new(c).unwrap();
    while m.frames() < frames {
        m.run_frame();
    }
    m
}

#[test]
fn both_modes_boot_kickstart_13_to_the_same_screen() {
    let Some(k) = std::env::var("KS").ok().and_then(|p| std::fs::read(p).ok()) else {
        eprintln!("skipped: no KS");
        return;
    };
    let a = boot(&k, Execution::Accurate, 300);
    let f = boot(&k, Execution::Fast, 300);
    assert!(f.stopped().is_none());
    assert_eq!(crc(&a), crc(&f));
}

#[test]
fn a_state_of_the_other_mode_is_refused_by_name() {
    let mut c = Config::a500(vec![0; 262_144]);
    let a = Amiga::new_unhashed(c.clone()).unwrap();
    let s = a.save_state().unwrap();
    c.execution = Execution::Fast;
    let mut f = Amiga::new_unhashed(c).unwrap();
    let e = f.load_state(&s).unwrap_err().to_string();
    assert!(e.contains("execution mode"), "{e}");
}

mod disk {
    use amiga::adf::{ADF_SIZE, Adf, TRACK_WORDS};
    use amiga::{Bus, Config, Execution};
    use m68k::{Bus as M68kBus, FunctionCode, Size};

    const FC: FunctionCode = FunctionCode::SUPERVISOR_DATA;

    fn image() -> Vec<u8> {
        (0..ADF_SIZE)
            .map(|i| (i as u32).wrapping_mul(2_654_435_761).rotate_left(3) as u8)
            .collect()
    }

    fn bus(mode: Execution) -> Bus {
        let mut c = Config::a500(vec![0u8; 262_144]);
        c.execution = mode;
        let mut b = Bus::unchecked(&c);
        b.write(0xBFE201, Size::Byte, 0x03, FC).unwrap();
        b.write(0xBFE001, Size::Byte, 0x00, FC).unwrap();
        b.insert_disk_loaded(0, image()).unwrap();
        for (a, v) in [
            (0xBFD100, 0xFF),
            (0xBFD300, 0xFF),
            (0xBFD100, 0x7F),
            (0xBFD100, 0x77),
        ] {
            b.write(a, Size::Byte, v, FC).unwrap();
        }
        b
    }

    fn reg(b: &mut Bus, o: u32, v: u16) {
        b.write(0xDFF000 + o, Size::Word, u32::from(v), FC).unwrap();
    }

    fn words(b: &Bus, at: u32, n: usize) -> Vec<u16> {
        (0..n)
            .map(|i| {
                u16::from(b.peek8(at + 2 * i as u32)) << 8
                    | u16::from(b.peek8(at + 2 * i as u32 + 1))
            })
            .collect()
    }

    #[test]
    fn a_fast_disk_read_finishes_within_a_word_time_with_the_same_words() {
        let mut b = bus(Execution::Fast);
        let track = Adf::from_bytes(image()).unwrap().mfm_track(0, 0);
        reg(&mut b, 0x20, 0);
        reg(&mut b, 0x22, 0x8000);
        reg(&mut b, 0x96, 0x8210);
        reg(&mut b, 0x24, 0x8000 | 64);
        reg(&mut b, 0x24, 0x8000 | 64);
        b.run_colour_clocks(2 * 112 + 8);
        assert_ne!(
            b.read(0xDFF01E, Size::Word, FC).unwrap() & 2,
            0,
            "DSKBLK at once"
        );
        let got = words(&b, 0x8000, 64);
        let at =
            (0..TRACK_WORDS).find(|&p| (0..64).all(|k| track[(p + k) % TRACK_WORDS] == got[k]));
        assert!(at.is_some());
    }

    #[test]
    fn a_fast_wordsync_read_starts_after_the_sync_word() {
        let mut b = bus(Execution::Fast);
        reg(&mut b, 0x7E, 0x4489);
        reg(&mut b, 0x9E, 0x8400);
        reg(&mut b, 0x20, 0);
        reg(&mut b, 0x22, 0x8000);
        reg(&mut b, 0x96, 0x8210);
        reg(&mut b, 0x24, 0x8000 | 8);
        reg(&mut b, 0x24, 0x8000 | 8);
        b.run_colour_clocks(2 * 112 + 8);
        assert_ne!(b.read(0xDFF01E, Size::Word, FC).unwrap() & 2, 0, "DSKBLK");
        let got = words(&b, 0x8000, 2);
        assert_eq!(
            got[0], 0x4489,
            "the second of the sync pair is the first word"
        );
        assert_ne!(got[1], 0x4489);
    }
}
