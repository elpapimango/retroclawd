//! Save states (Task 6): the round trip, the refusals and hostile bytes. The Kickstart tests need `KS` (Kickstart 1.3) and pass with a note without it.
use amiga::state::{self, StateError};
use amiga::{Amiga, Config};

fn rom(fill: u8) -> Vec<u8> {
    vec![fill; 262_144]
}

fn ks() -> Option<Vec<u8>> {
    std::env::var("KS").ok().and_then(|p| std::fs::read(p).ok())
}

fn crc(m: &Amiga) -> (u32, u32) {
    let frame: Vec<u8> = m.frame().iter().flat_map(|p| p.to_le_bytes()).collect();
    (crc32fast::hash(m.chip_ram()), crc32fast::hash(&frame))
}

fn run(m: &mut Amiga, n: u64) {
    let to = m.frames() + n;
    while m.frames() < to && m.stopped().is_none() {
        m.run_frame();
    }
}

/// A blank ADF that Kickstart reads at start-up (so a disk transfer is under way at some frames).
fn blank_adf() -> Vec<u8> {
    vec![0u8; amiga::adf::ADF_SIZE]
}

#[test]
fn a_state_round_trip_continues_identically() {
    let Some(k) = ks() else {
        eprintln!("skipped: no KS");
        return;
    };
    let mut a = Amiga::new(Config::a500(k.clone())).unwrap();
    run(&mut a, 120);
    let s = a.save_state().unwrap();
    run(&mut a, 60);
    let want = crc(&a);
    let mut b = Amiga::new(Config::a500(k)).unwrap();
    b.load_state(&s).unwrap();
    assert_eq!(b.frames(), 120);
    run(&mut b, 60);
    assert_eq!(crc(&b), want);
    assert_eq!(b.registers(), a.registers());
}

#[test]
fn a_state_taken_in_the_middle_of_a_disk_dma_and_a_blit_resumes() {
    let Some(k) = ks() else {
        eprintln!("skipped: no KS");
        return;
    };
    let mut a = Amiga::new(Config::a500(k.clone())).unwrap();
    a.insert_disk_loaded(0, blank_adf()).unwrap();
    // Kickstart's start-up reads the disk and the Workbench screen blits: states at many frames, each resumed 20 frames
    let mut points = Vec::new();
    for _ in 0..30 {
        run(&mut a, 9);
        points.push((a.save_state().unwrap(), a.frames()));
    }
    for (s, at) in points.iter().step_by(3) {
        let mut x = Amiga::new(Config::a500(k.clone())).unwrap();
        x.insert_disk_loaded(0, blank_adf()).unwrap();
        x.load_state(s).unwrap();
        let mut y = Amiga::new(Config::a500(k.clone())).unwrap();
        y.insert_disk_loaded(0, blank_adf()).unwrap();
        y.load_state(s).unwrap();
        run(&mut x, 20);
        run(&mut y, 20);
        assert_eq!(
            crc(&x),
            crc(&y),
            "two resumes of the state at frame {at} differ"
        );
    }
    // and the original run from the last point equals a resume of it
    let (s, _) = points.last().unwrap();
    run(&mut a, 20);
    let mut x = Amiga::new(Config::a500(k)).unwrap();
    x.load_state(s).unwrap();
    run(&mut x, 20);
    assert_eq!(crc(&x), crc(&a));
}

#[test]
fn a_state_of_another_kickstart_is_refused_by_name() {
    let mut a = Amiga::new_unhashed(Config::a500(rom(0))).unwrap();
    let s = a.save_state().unwrap();
    let mut b = Amiga::new_unhashed(Config::a500(rom(1))).unwrap();
    let e = b.load_state(&s).unwrap_err();
    assert!(matches!(e, StateError::FirmwareMismatch { .. }), "{e:?}");
    assert!(e.to_string().contains("Kickstart image SHA-1"), "{e}");
    // another model, region or chip size is named too
    let mut c = Config::a500_plus(rom(0));
    c.chip_kib = 1024;
    let mut p = Amiga::new_unhashed(c).unwrap();
    assert!(p.load_state(&s).unwrap_err().to_string().contains("model"));
    let mut n = Config::a500(rom(0));
    n.region = amiga::Region::Ntsc;
    let mut n = Amiga::new_unhashed(n).unwrap();
    assert!(n.load_state(&s).unwrap_err().to_string().contains("region"));
    let _ = &mut a;
}

#[test]
fn a_corrupt_state_is_refused_not_a_panic() {
    let a = Amiga::new_unhashed(Config::a500(rom(0))).unwrap();
    let s = a.save_state().unwrap();
    let mut b = Amiga::new_unhashed(Config::a500(rom(0))).unwrap();
    // every byte of the envelope and a spread of the payload
    let mut seed = 0x1234_5678u32;
    let mut positions: Vec<usize> = (0..80).collect();
    for _ in 0..50 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        positions.push(80 + seed as usize % (s.len() - 80));
    }
    for p in positions {
        let mut bad = s.clone();
        bad[p] ^= 0x5A;
        assert!(
            b.load_state(&bad).is_err(),
            "a flipped byte {p} was accepted"
        );
    }
    // cut short, empty, and a huge declared length
    assert!(b.load_state(&s[..s.len() - 1]).is_err());
    assert!(b.load_state(&[]).is_err());
    assert!(b.load_state(&s[..10]).is_err());
}

#[test]
fn a_state_with_a_valid_crc_and_a_hostile_payload_is_refused_without_a_panic() {
    let a = Amiga::new_unhashed(Config::a500(rom(0))).unwrap();
    let s = a.save_state().unwrap();
    // take the real envelope's identity by decoding it, then wrap hostile payloads in a fresh, valid envelope
    let id = state::Identity {
        model: 0,
        region: 0,
        fast_mode: 0,
        chip_kib: 512,
        kickstart_sha1: state::sha1_of(&rom(0)),
    };
    state::decode(&s, &id).unwrap();
    let mut b = Amiga::new_unhashed(Config::a500(rom(0))).unwrap();
    let mut seed = 99u32;
    for len in [0usize, 1, 7, 100, 4096, 70_000] {
        let junk: Vec<u8> = (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        assert!(
            b.load_state(&state::encode(&id, &junk)).is_err(),
            "junk of {len} bytes"
        );
    }
    // the real payload truncated or with trailing bytes, with a valid CRC
    let payload = state::decode(&s, &id).unwrap();
    assert!(
        b.load_state(&state::encode(&id, &payload[..payload.len() - 3]))
            .is_err()
    );
    let mut longer = payload.to_vec();
    longer.extend([1, 2, 3]);
    assert!(b.load_state(&state::encode(&id, &longer)).is_err());
    // the machine is unchanged by every refusal: it still loads the real state
    b.load_state(&s).unwrap();
}

#[test]
fn reset_returns_to_the_power_on_state() {
    let Some(k) = ks() else {
        eprintln!("skipped: no KS");
        return;
    };
    let mut fresh = Amiga::new(Config::a500(k.clone())).unwrap();
    run(&mut fresh, 40);
    let mut m = Amiga::new(Config::a500(k)).unwrap();
    run(&mut m, 90);
    m.reset().unwrap();
    assert_eq!(m.frames(), 0);
    run(&mut m, 40);
    assert_eq!(crc(&m), crc(&fresh));
}

#[test]
fn a_stopped_machine_has_no_state_to_save() {
    // vectors (SSP $7F000, PC $F80008), then move.w #1,$dff1c0 (an ECS register the OCS chips do not have: the machine stops); bra.s *
    let mut r = rom(0);
    r[..18].copy_from_slice(&[
        0, 7, 0xF0, 0, 0, 0xF8, 0, 8, 0x33, 0xFC, 0, 1, 0, 0xDF, 0xF1, 0xC0, 0x60, 0xFE,
    ]);
    let mut m = Amiga::new_unhashed(Config::a500(r)).unwrap();
    run(&mut m, 2);
    assert!(m.stopped().is_some());
    assert_eq!(m.save_state().unwrap_err(), StateError::Stopped);
}
