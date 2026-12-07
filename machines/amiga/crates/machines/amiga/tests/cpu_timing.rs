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

#[test]
fn a_state_taken_in_a_cached_loop_resumes_with_the_same_clocks() {
    let mut m = looping(Execution::Accurate);
    let state = m.save_state().expect("save");
    let run = |m: &mut Amiga| (0..100).map(|_| u64::from(m.step())).sum::<u64>();
    let first = run(&mut m);
    m.load_state(&state).expect("load");
    assert_eq!(run(&mut m), first);
}
