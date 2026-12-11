//! Save states: a state resumes bit for bit, a bad one is refused and leaves the machine alone, and a state whose payload was
//! altered (with a matching checksum) never panics. The cartridge is built here (no ROM is needed).

use sfc::{BuildOptions, Sfc, Vectors};
use snes::Snes;

/// A LoROM cartridge whose program turns the picture on, enables the NMI and then counts forever, writing the counter to the
/// palette, the video RAM and the sound unit's port, so the picture, the main CPU and the sound CPU keep changing.
fn cartridge(salt: u8) -> Sfc {
    let mut rom = vec![0u8; 0x8000];
    let code: &[u8] = &[
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // LDA #$0F; STA $2100 (screen on)
        0xA9, 0x01, 0x8D, 0x2C, 0x21, // LDA #$01; STA $212C (BG1 on)
        0xA9, 0x81, 0x8D, 0x00, 0x42, // LDA #$81; STA $4200 (NMI on)
        0xE6, 0x00, 0xA5, 0x00, // loop: INC $00; LDA $00
        0x8D, 0x22, 0x21, 0x8D, 0x18, 0x21, 0x8D, 0x40, 0x21, // STA $2122 / $2118 / $2140
        0x4C, 0x0F, 0x80, // JMP loop
    ];
    rom[..code.len()].copy_from_slice(code);
    rom[0x100] = 0x40; // the NMI handler (at $8100): RTI
    rom[0x1000] = salt; // never executed: tells two cartridges apart
    let options = BuildOptions {
        title: "STATE TEST".to_string(),
        vectors: Vectors {
            nmi: 0x8100,
            reset: 0x8000,
            irq: 0x8100,
            ..Vectors::default()
        },
        ..BuildOptions::default()
    };
    Sfc::build(rom, &options).expect("the test cartridge builds")
}

fn machine(salt: u8) -> Snes {
    Snes::from_sfc(&cartridge(salt))
}

fn frames(m: &mut Snes, n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|_| {
            m.run_frame();
            m.render_rgb()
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
    assert_ne!(want_end, state, "the machine should have moved on");
    // into a fresh machine of the same cartridge, and into the running one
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
    let mut damaged = good.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 0x55;
    let mut wrong_magic = good.clone();
    wrong_magic[0] = b'X';
    let mut wrong_layout = good.clone();
    wrong_layout[4 + 1 + 4] ^= 1; // the schema's low byte (after the magic, the id length and "snes")
    for (name, bytes, text) in [
        ("empty", Vec::new(), "cut short"),
        ("truncated", good[..good.len() / 2].to_vec(), "cut short"),
        ("magic", wrong_magic, "not a retroclawd"),
        ("layout", wrong_layout, "layout"),
        ("checksum", damaged, "checksum"),
    ] {
        let mut m = machine(1);
        frames(&mut m, 10);
        let kept = m.save_state();
        let error = m
            .load_state(&bytes)
            .err()
            .unwrap_or_else(|| panic!("{name}: loaded"));
        assert!(error.contains(text), "{name}: {error}");
        assert_eq!(m.save_state(), kept, "{name}: the machine changed");
    }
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

/// The host's buttons are not part of a state: the machine that loads one keeps its own.
#[test]
fn the_pads_stay_the_hosts() {
    let mut a = machine(1);
    a.set_pad(0, 0x00F0);
    frames(&mut a, 3);
    let state = a.save_state();
    let mut b = machine(1);
    b.set_pad(0, 0x1234);
    b.load_state(&state).unwrap();
    assert_ne!(b.save_state(), state);
    a.set_pad(0, 0x1234);
    assert_eq!(b.save_state(), a.save_state());
}

/// Alters the payload at many places, recomputes the checksum (so the envelope accepts it) and runs what loads: the state may
/// be refused, or run with odd values, but must never panic.
#[test]
fn an_altered_payload_never_panics() {
    let mut a = machine(1);
    frames(&mut a, 8);
    let good = a.save_state();
    let header = 4 + 1 + 4 + 2 + 4 + 8 + 4;
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let (mut loaded, mut refused) = (0, 0);
    for _ in 0..300 {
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
    assert!(loaded + refused == 300);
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
