//! The A1200's 68EC020 timing: the instruction cache in `accurate` mode, the old flat estimate in `fast`.

use amiga::{Amiga, Config, Execution};

/// A made-up ROM: turns the instruction cache on and loops on `dbf d0,self`.
fn rom() -> Vec<u8> {
    let mut rom = vec![0u8; 512 * 1024];
    let words: &[u16] = &[
        0x7001, // moveq #1,d0
        0x4E7B, 0x0002, // movec d0,cacr
        0x303C, 0x7FFF, // move.w #$7fff,d0
        0x51C8, 0xFFFE, // dbf d0,self
        0x60FE, // bra.s self
    ];
    rom[0..4].copy_from_slice(&0x0004_0000u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x00F8_0008u32.to_be_bytes());
    for (i, w) in words.iter().enumerate() {
        rom[8 + 2 * i..10 + 2 * i].copy_from_slice(&w.to_be_bytes());
    }
    rom
}

/// The machine inside the loop.
fn looping(execution: Execution) -> Amiga {
    let mut cfg = Config::a1200(rom());
    cfg.execution = execution;
    let mut m = Amiga::new_unhashed(cfg).expect("machine");
    for _ in 0..10 {
        m.step();
    }
    m
}

#[test]
fn accurate_a1200_runs_a_cached_dbf_loop_at_four_clocks() {
    let mut m = looping(Execution::Accurate);
    // `step` counts 68000 clocks, half the 68EC020's
    assert_eq!([m.step(), m.step(), m.step()], [2, 2, 2]);
}

#[test]
fn fast_a1200_keeps_the_old_clocks() {
    let mut m = looping(Execution::Fast);
    assert_eq!([m.step(), m.step(), m.step()], [4, 4, 4]);
}

/// Clocks of 100 000 instructions of a `move.l (a0),d1` loop with the cache on, with or without eight lores bitplanes.
fn read_loop(a0: u32, planes: bool) -> u64 {
    let mut words: Vec<u16> = vec![
        0x7001, 0x4E7B, 0x0002, // cache on
        0x13FC, 0x0003, 0x00BF, 0xE201, // CIA-A DDRA
        0x13FC, 0x0000, 0x00BF, 0xE001, // overlay off
    ];
    if planes {
        // BPLCON0 (8 planes), DIWSTRT, DIWSTOP, DDFSTRT, DDFSTOP, DMACON
        for (reg, v) in [
            (0x100, 0x0210),
            (0x08E, 0x2C81),
            (0x090, 0x2CC1),
            (0x092, 0x38),
            (0x094, 0xD0),
            (0x096, 0x8300),
        ] {
            words.extend([0x33FC, v, 0x00DF, 0xF000 | reg]);
        }
    }
    words.extend([0x207C, (a0 >> 16) as u16, a0 as u16]); // movea.l #a0,a0
    words.extend([0x2210, 0x60FC]); // move.l (a0),d1 ; bra.s back
    let mut rom = vec![0u8; 512 * 1024];
    rom[0..4].copy_from_slice(&0x0004_0000u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x00F8_0008u32.to_be_bytes());
    for (i, w) in words.iter().enumerate() {
        rom[8 + 2 * i..10 + 2 * i].copy_from_slice(&w.to_be_bytes());
    }
    let mut cfg = Config::a1200(rom);
    cfg.execution = Execution::Accurate;
    let mut m = Amiga::new_unhashed(cfg).expect("machine");
    for _ in 0..20 {
        m.step();
    }
    let total = (0..100_000).map(|_| u64::from(m.step())).sum();
    assert_eq!(m.stopped(), None);
    total
}

#[test]
fn bitplane_dma_slows_chip_loops_and_not_rom_ones() {
    let (off, on) = (read_loop(0x1000, false), read_loop(0x1000, true));
    assert!(
        on * 10 > off * 12,
        "chip reads: {off} without DMA, {on} with"
    );
    assert_eq!(read_loop(0x00F8_0100, true), read_loop(0x00F8_0100, false));
}

/// The 68000 clocks of 3000 instructions of `words` looping in ROM with the cache on, after the first rounds.
fn looped(words: &[u16]) -> u64 {
    let mut all: Vec<u16> = vec![0x7001, 0x4E7B, 0x0002]; // cache on
    all.extend([0x207C, 0x00F8, 0x0100]); // movea.l #$f80100,a0
    all.extend(words);
    let mut rom = vec![0u8; 512 * 1024];
    rom[0..4].copy_from_slice(&0x0004_0000u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x00F8_0008u32.to_be_bytes());
    for (i, w) in all.iter().enumerate() {
        rom[8 + 2 * i..10 + 2 * i].copy_from_slice(&w.to_be_bytes());
    }
    let mut cfg = Config::a1200(rom);
    cfg.execution = Execution::Accurate;
    let mut m = Amiga::new_unhashed(cfg).expect("machine");
    for _ in 0..30 {
        m.step();
    }
    (0..3000).map(|_| u64::from(m.step())).sum()
}

#[test]
fn odd_and_empty_steps_are_not_counted_twice() {
    // move.l (a0),d1 ; add.l d1,d2 ; bra.s : 4 + 0 + 2 68EC020 clocks, 3 of the 68000's
    assert_eq!(looped(&[0x2210, 0xD481, 0x60FA]), 3000);
}

#[test]
fn a_cia_read_takes_two_e_clocks() {
    // tst.b $bfe001 ; bra.s : 40 68EC020 clocks a round, 20 of the 68000's
    let total = looped(&[0x4A39, 0x00BF, 0xE001, 0x60F8]);
    assert!((29_980..=30_020).contains(&total), "{total}");
}

#[test]
fn a_state_taken_in_a_cached_loop_resumes_with_the_same_clocks() {
    let mut m = looping(Execution::Accurate);
    let state = m.save_state().expect("save");
    let run = |m: &mut Amiga| (0..100).map(|_| u64::from(m.step())).sum::<u64>();
    let first = run(&mut m);
    m.load_state(&state).expect("load");
    assert_eq!(run(&mut m), first);
}
