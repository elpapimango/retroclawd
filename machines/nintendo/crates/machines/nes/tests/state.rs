//! Save states: a state resumes bit for bit, a bad one is refused and leaves the machine alone, and a state whose payload was
//! altered (with a matching checksum) never panics. The cartridge is built here (no ROM is needed).

use nes::Nes;

/// An NROM cartridge whose program turns rendering and the sound channels on and then counts forever, writing the counter to
/// the work RAM, the palette and the sprite memory, so every part of the state keeps changing.
fn cartridge(salt: u8) -> Vec<u8> {
    let mut rom = vec![b'N', b'E', b'S', 0x1A, 1, 1, 0, 0];
    rom.resize(16, 0);
    let mut prg = vec![0xEAu8; 16384];
    let code: &[u8] = &[
        0xA9, 0x80, 0x8D, 0x00, 0x20, // LDA #$80; STA $2000 (NMI on)
        0xA9, 0x1E, 0x8D, 0x01, 0x20, // LDA #$1E; STA $2001 (rendering on)
        0xA9, 0x1F, 0x8D, 0x15, 0x40, // LDA #$1F; STA $4015 (channels on)
        0xA9, 0xBF, 0x8D, 0x00, 0x40, // pulse 1 volume
        0xA9, 0x40, 0x8D, 0x02, 0x40, 0xA9, 0x08, 0x8D, 0x03, 0x40, // pulse 1 period
        // loop: INC $00; LDA $00; STA $4002; STA $2003; STA $2004; JMP loop
        0xE6, 0x00, 0xA5, 0x00, 0x8D, 0x02, 0x40, 0x8D, 0x03, 0x20, 0x8D, 0x04, 0x20, 0x4C, 0x1E,
        0x80,
    ];
    prg[..code.len()].copy_from_slice(code);
    prg[0x2000] = 0x40; // the NMI handler (at $A000): RTI
    prg[0x3FFA..0x3FFC].copy_from_slice(&0xA000u16.to_le_bytes()); // NMI
    prg[0x3FFC..0x3FFE].copy_from_slice(&0x8000u16.to_le_bytes()); // reset
    prg[0x3FFE..0x4000].copy_from_slice(&0xA000u16.to_le_bytes()); // IRQ
    prg[0x1000] = salt; // never executed: tells two cartridges apart
    rom.extend_from_slice(&prg);
    let mut chr = vec![0u8; 8192];
    for (i, b) in chr.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(37) ^ salt;
    }
    rom.extend_from_slice(&chr);
    rom
}

fn machine(salt: u8) -> Nes {
    Nes::from_ines(&cartridge(salt)).expect("the test cartridge parses")
}

fn frames(m: &mut Nes, n: usize) -> Vec<Vec<u32>> {
    (0..n)
        .map(|_| {
            m.run_frame();
            m.frame_argb()
        })
        .collect()
}

#[test]
fn a_state_resumes_bit_for_bit() {
    let mut a = machine(1);
    frames(&mut a, 20);
    let state = a.save_state();
    let want = frames(&mut a, 20);
    let want_audio = a.take_audio();
    let want_end = a.save_state();
    // into the same machine, and into a fresh one of the same cartridge
    let mut b = machine(1);
    b.load_state(&state).unwrap();
    assert_eq!(frames(&mut b, 20), want);
    assert_eq!(b.take_audio(), want_audio);
    assert_eq!(b.save_state(), want_end);
    a.load_state(&state).unwrap();
    assert_eq!(frames(&mut a, 20), want);
    assert_eq!(a.take_audio(), want_audio);
    assert_eq!(a.save_state(), want_end);
}

#[test]
fn a_state_taken_again_without_running_is_identical() {
    let mut a = machine(1);
    frames(&mut a, 5);
    let state = a.save_state();
    let mut b = machine(1);
    b.load_state(&state).unwrap();
    assert_eq!(b.save_state(), state);
}

#[test]
fn a_bad_state_is_refused_and_changes_nothing() {
    let mut a = machine(1);
    frames(&mut a, 10);
    let good = a.save_state();
    let before = a.save_state();
    let mut damaged = good.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 0x55;
    let mut wrong_magic = good.clone();
    wrong_magic[0] = b'X';
    let mut wrong_layout = good.clone();
    wrong_layout[4 + 1 + 3] ^= 1; // the schema's low byte (after the magic, the id length and "nes")
    let mut trailing = good.clone();
    trailing.push(0);
    for (name, bytes, text) in [
        ("empty", Vec::new(), "cut short"),
        ("truncated", good[..good.len() / 2].to_vec(), "cut short"),
        ("magic", wrong_magic, "not a retroclawd"),
        ("layout", wrong_layout, "layout"),
        ("checksum", damaged, "checksum"),
        ("trailing bytes", trailing, ""),
    ] {
        let mut m = machine(1);
        frames(&mut m, 10);
        let kept = m.save_state();
        let error = m.load_state(&bytes).err();
        if name == "trailing bytes" {
            // bytes after the envelope are not part of it: the state still loads
            assert!(error.is_none(), "{name}: {error:?}");
            continue;
        }
        let error = error.unwrap_or_else(|| panic!("{name}: loaded"));
        assert!(error.contains(text), "{name}: {error}");
        assert_eq!(m.save_state(), kept, "{name}: the machine changed");
    }
    assert_eq!(a.save_state(), before);
}

#[test]
fn a_state_of_another_cartridge_is_refused() {
    let mut a = machine(1);
    frames(&mut a, 3);
    let state = a.save_state();
    let mut other = machine(2);
    let kept = other.save_state();
    let error = other.load_state(&state).unwrap_err();
    assert!(error.contains("another cartridge"), "{error}");
    assert_eq!(other.save_state(), kept);
}

/// Alters the payload at many places, recomputes the checksum (so the envelope accepts it) and runs what loads: the state may
/// be refused, or run with odd values, but must never panic.
#[test]
fn an_altered_payload_never_panics() {
    let mut a = machine(1);
    frames(&mut a, 8);
    let good = a.save_state();
    let header = 4 + 1 + 3 + 2 + 4 + 8 + 4;
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let (mut loaded, mut refused) = (0, 0);
    for _ in 0..400 {
        let mut bytes = good.clone();
        for _ in 0..1 + next() % 4 {
            let at = header + (next() as usize) % (bytes.len() - header);
            bytes[at] = next() as u8;
        }
        let crc = crc32(&bytes[header..]);
        bytes[header - 4..header].copy_from_slice(&crc.to_le_bytes());
        let mut m = machine(1);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if m.load_state(&bytes).is_ok() {
                for _ in 0..3 {
                    m.run_frame();
                }
                true
            } else {
                false
            }
        }));
        match outcome {
            Ok(true) => loaded += 1,
            Ok(false) => refused += 1,
            Err(_) => panic!(
                "a payload altered at {:?} made the machine panic",
                bytes.iter().zip(&good).position(|(x, y)| x != y)
            ),
        }
    }
    assert!(loaded + refused == 400);
    assert!(
        loaded > 0 && refused > 0,
        "both outcomes should occur (loaded {loaded}, refused {refused})"
    );
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn a_picture_position_or_size_out_of_range_is_refused() {
    let mut ppu = nes::ppu::Ppu::new();
    assert!(ppu.check_state().is_ok());
    ppu.scanline = 262;
    assert!(ppu.check_state().is_err());
    ppu.scanline = 261;
    ppu.dot = 341;
    assert!(ppu.check_state().is_err());
    ppu.dot = 340;
    ppu.frame.pop();
    assert!(ppu.check_state().is_err());
}
