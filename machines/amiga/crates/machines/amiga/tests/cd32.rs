//! The CD32 without its ROM: the memory map, what a reset and a save state keep, and the pads (facts AK1, AK12, AK9, CP1-CP4); and how a
//! 68EC020 reads a custom register (fact CT8). The tests with the real ROM need `RC_CD32_ROMS` (a folder with `kick40060.CD32` and
//! `kick40060.CD32.ext`) and pass with a note without it.
use amiga::cd32::pad;
use amiga::{Amiga, Config, JoyBits};

/// A 512 KiB Kickstart that switches its overlay off and then waits, and an extended ROM of longwords that hold their own offset.
fn roms() -> (Vec<u8>, Vec<u8>) {
    let mut k = vec![0u8; 524_288];
    k[0..4].copy_from_slice(&0x0008_0000u32.to_be_bytes());
    k[4..8].copy_from_slice(&0x00F8_0008u32.to_be_bytes());
    k[8..26].copy_from_slice(&words(&[
        0x13FC, 0x0003, 0x00BF, 0xE201, // move.b #3,$bfe201
        0x13FC, 0x0000, 0x00BF,
        0xE001, // move.b #0,$bfe001: the overlay goes, RAM answers at 0
        0x60FE,
    ]));
    let ext = (0..131_072u32)
        .flat_map(|i| (4 * i).to_be_bytes())
        .collect();
    (k, ext)
}

fn cd32() -> Amiga {
    let (k, e) = roms();
    Amiga::new_unhashed(Config::cd32(k, e)).unwrap()
}

fn long(m: &Amiga, at: u32) -> u32 {
    (0..4).fold(0, |v, i| v << 8 | u32::from(m.peek8(at + i)))
}

fn words(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_be_bytes()).collect()
}

fn run(m: &mut Amiga, n: usize) {
    for _ in 0..n {
        m.run_frame();
    }
    assert_eq!(m.stopped(), None);
}

/// Puts a program in chip RAM and starts it (the reset left the processor in supervisor mode with a stack).
fn start(m: &mut Amiga, at: u32, code: &[u8]) {
    for (i, b) in code.iter().enumerate() {
        m.poke8(at + i as u32, *b);
    }
    m.set_pc(at);
}

#[test]
fn akiko_and_the_extended_rom_are_where_the_reference_has_them() {
    let m = cd32();
    for at in [0xB8_0000, 0xB8_0040, 0xB8_7FC0] {
        assert_eq!(long(&m, at), 0xC0CA_CAFE, "{at:06x}");
    }
    for (at, offset) in [
        (0xE0_0000, 0),
        (0xE7_FFFC, 0x7_FFFC),
        (0xA8_1234, 0x1234),
        (0xB0_0100, 0x100),
    ] {
        assert_eq!(long(&m, at), offset, "{at:06x}");
    }
}

#[test]
fn a_reset_and_a_state_keep_the_save_memory() {
    let mut m = cd32();
    let saved: Vec<u8> = (0..1024u32).map(|i| (i * 7) as u8).collect();
    m.load_nvram(&saved).unwrap();
    assert!(!m.nvram_changed());
    assert!(
        m.load_nvram(&[0; 100]).is_err(),
        "a file of another size is refused"
    );
    m.reset().unwrap();
    assert_eq!(m.nvram(), Some(&saved[..]));
    run(&mut m, 2);
    let state = m.save_state().unwrap();
    let mut other = cd32();
    other.load_state(&state).unwrap();
    assert_eq!(other.nvram(), Some(&saved[..]));
    run(&mut m, 2);
    run(&mut other, 2);
    assert_eq!(m.registers(), other.registers());
}

#[test]
fn a_state_of_another_extended_rom_or_machine_is_refused() {
    let state = cd32().save_state().unwrap();
    let (k, mut e) = roms();
    e[5] ^= 1;
    let mut other = Amiga::new_unhashed(Config::cd32(k.clone(), e)).unwrap();
    let error = other.load_state(&state).unwrap_err().to_string();
    assert!(error.contains("extended ROM"), "{error}");
    let mut a1200 = Amiga::new_unhashed(Config::a1200(k)).unwrap();
    assert!(a1200.load_state(&state).is_err());
}

#[test]
fn an_a1200_has_no_save_memory_and_no_pads() {
    let mut m = Amiga::new_unhashed(Config::a1200(roms().0)).unwrap();
    assert_eq!(m.nvram(), None);
    assert!(m.load_nvram(&[0; 1024]).is_err());
    m.pad(1, JoyBits(0), pad::RED);
    assert_eq!(m.pad_buttons(1), 0);
}

/// The buttons as a program reads them: pin 5 driven low, then a clock on pin 6 for each bit (the order of `lowlevel.library`).
#[test]
fn a_program_reads_every_button_of_both_pads() {
    for port in 0..2u8 {
        for button in 0..7u32 {
            let mut m = cd32();
            run(&mut m, 1);
            m.pad(port, JoyBits(0), 1 << button);
            let (fire, dat9) = if port == 0 {
                (0x40u16, 10u16)
            } else {
                (0x80, 14)
            };
            // pin 5 driven low and pin 9 driven high, as the ROM does: the pad still pulls pin 9 low (fact I11)
            let potgo = if port == 0 { 0xFE00u16 } else { 0xEF00 };
            let mut code = vec![
                0x7200, // moveq #0,d1
                0x0039, fire, 0x00BF, 0xE201, // or.b #fire,$bfe201: pin 6 is an output
                0x0039, fire, 0x00BF, 0xE001, // or.b #fire,$bfe001: high
                0x33FC, potgo, 0x00DF, 0xF034, // move.w #potgo,$dff034
            ];
            for bit in 0..7u16 {
                code.extend([
                    0x3039,
                    0x00DF,
                    0xF016, // move.w $dff016,d0
                    0x0800,
                    dat9,   // btst #dat9,d0
                    0x6604, // bne.s +4: high, not pressed
                    0x08C1,
                    bit, // bset #bit,d1
                    0x0239,
                    !fire & 0xFF,
                    0x00BF,
                    0xE001, // and.b #~fire,$bfe001
                    0x0039,
                    fire,
                    0x00BF,
                    0xE001, // or.b #fire,$bfe001: the rising edge
                ]);
            }
            code.extend([0x23C1, 0x0004, 0x0000, 0x60FE]); // move.l d1,$40000
            start(&mut m, 0x3_0000, &words(&code));
            run(&mut m, 2);
            assert_eq!(
                long(&m, 0x4_0000),
                1 << button,
                "port {port} button {button}"
            );
        }
    }
}

/// Alien Breed 3D polls INTREQR for the vertical blank with that interrupt enabled: the read is late enough in the instruction to see a
/// request that arrives while it runs, before the handler clears it (fact CT8, probe p62).
#[test]
fn a_poll_of_intreqr_sees_a_request_whose_interrupt_is_enabled() {
    let mut m = cd32();
    run(&mut m, 1);
    let handler = words(&[
        0x33FC, 0x0020, 0x00DF, 0xF09C, // move.w #$20,$dff09c
        0x52B9, 0x0004, 0x0004, // addq.l #1,$40004
        0x4E73, // rte
    ]);
    for (i, b) in handler.iter().enumerate() {
        m.poke8(0x3_1000 + i as u32, *b);
    }
    let code = words(&[
        0x46FC, 0x2000, // move.w #$2000,sr
        0x23FC, 0x0003, 0x1000, 0x0000, 0x006C, // move.l #$31000,$6c
        0x33FC, 0x7FFF, 0x00DF, 0xF09C, // INTREQ clear
        0x33FC, 0xC020, 0x00DF, 0xF09A, // master enable and VERTB
        0x3039, 0x00DF, 0xF01E, // loop: move.w $dff01e,d0
        0x0800, 0x0005, // btst #5,d0
        0x67F4, // beq.s loop
        0x52B9, 0x0004, 0x0000, // addq.l #1,$40000
        0x60EC, // bra.s loop
    ]);
    start(&mut m, 0x3_0000, &code);
    run(&mut m, 150);
    let (seen, taken) = (long(&m, 0x4_0000), long(&m, 0x4_0004));
    assert!(taken >= 148, "every blank is handled: {taken}");
    assert!(seen > 0, "the poll never saw one of {taken}");
}

fn real() -> Option<Amiga> {
    let dir = std::path::PathBuf::from(std::env::var_os("RC_CD32_ROMS")?);
    let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
    Some(
        Amiga::new(Config::cd32(
            read("kick40060.CD32"),
            read("kick40060.CD32.ext"),
        ))
        .unwrap(),
    )
}

#[test]
fn the_cd_player_goes_on_from_a_state_as_it_was() {
    let Some(mut a) = real() else {
        eprintln!("skipped: no RC_CD32_ROMS");
        return;
    };
    run(&mut a, 300);
    let state = a.save_state().unwrap();
    let mut b = real().unwrap();
    b.load_state(&state).unwrap();
    for m in [&mut a, &mut b] {
        m.drain_audio();
        run(m, 200);
    }
    assert_eq!(a.registers(), b.registers());
    assert!(a.chip_ram() == b.chip_ram(), "memory");
    assert!(a.frame() == b.frame(), "picture");
    assert!(a.drain_audio() == b.drain_audio(), "sound");
}
