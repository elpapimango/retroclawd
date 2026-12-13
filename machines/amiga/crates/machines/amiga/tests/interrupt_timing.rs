//! When the processor takes an interrupt that its own write to INTREQ raised (fact P7, probe p63): the sample for the instruction that
//! made the request cannot see it, so exactly one more instruction runs first. PUAE runs the same program the same way (`scenarios/run_probe.py
//! probes/p63_ipl_latency.s`). The program here is hand-assembled and needs no Kickstart.
use amiga::{Amiga, Config};

const NOP: u16 = 0x4E71;

/// A ROM whose reset vectors start `bra.s *` at $FC0008 with the stack at $80000.
fn rom() -> Vec<u8> {
    let mut r = vec![0u8; 262_144];
    r[0..4].copy_from_slice(&0x0008_0000u32.to_be_bytes());
    r[4..8].copy_from_slice(&0x00FC_0008u32.to_be_bytes());
    r[8..10].copy_from_slice(&0x60FEu16.to_be_bytes());
    r
}

fn words(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// Runs the program of probe p63 for one variant (`nops` `lsl.w #1,d0` before the request write) and returns the number of 16-bit
/// words between the request write's address and the return address the level 3 handler found on its stack.
fn words_run_before_the_interrupt(lsls: usize) -> u32 {
    let mut m = Amiga::new_unhashed(Config::a500(rom())).unwrap();
    for _ in 0..3 {
        m.run_frame();
    }
    // stage 1: drop the ROM overlay so that RAM answers at 0, and point the level 3 vector at the handler
    let stage1 = words(&[
        0x13FC, 0x0003, 0x00BF, 0xE201, // move.b #3,$bfe201
        0x13FC, 0x0000, 0x00BF, 0xE001, // move.b #0,$bfe001
        0x21FC, 0x0003, 0x1000, 0x006C, // move.l #$31000,$6c
        0x60FE,
    ]);
    m.inject_program(0xC0_0000, &stage1, 0x7_F000); // slow RAM: the overlay hides all chip RAM below $80000
    for _ in 0..2 {
        m.run_frame();
    }
    // the handler at $31000: clear VERTB, keep the return address at $40000, switch interrupts off, return
    let handler = words(&[
        0x33FC, 0x0020, 0x00DF, 0xF09C, // move.w #$20,$dff09c
        0x23EF, 0x0002, 0x0004, 0x0000, // move.l 2(sp),$40000
        0x33FC, 0x7FFF, 0x00DF, 0xF09A, // move.w #$7fff,$dff09a: once only
        0x4E73, // rte
    ]);
    for (i, b) in handler.iter().enumerate() {
        m.poke8(0x31000 + i as u32, *b);
    }
    let mut code = vec![
        0x41FA, 0x000A, // lea sup(pc),a0
        0x23C8, 0x0000, 0x0080, // move.l a0,$80
        0x4E40, // trap #0
        0x46FC, 0x2000, // sup: move.w #$2000,sr
        0x33FC, 0x7FFF, 0x00DF, 0xF09A, // INTENA off
        0x33FC, 0x7FFF, 0x00DF, 0xF09C, // INTREQ clear
        0x33FC, 0xC020, 0x00DF, 0xF09A, // master enable and VERTB
        0x7000, // moveq #0,d0
    ];
    code.extend(std::iter::repeat_n(0xE348, lsls)); // lsl.w #1,d0
    let write_at = 0x30000 + 2 * code.len() as u32;
    code.extend([0x33FC, 0x8020, 0x00DF, 0xF09C]); // the request
    code.extend(std::iter::repeat_n(NOP, 24));
    code.push(0x60FE);
    m.inject_program(0x30000, &words(&code), 0x7_F000);
    for _ in 0..3 {
        m.run_frame();
    }
    let ret = (0..4).fold(0u32, |v, i| v << 8 | u32::from(m.peek8(0x40000 + i)));
    assert!(ret > write_at, "the handler ran");
    (ret - write_at) / 2
}

#[test]
fn a_request_the_processor_raises_is_taken_after_one_more_instruction() {
    // 4 words of the write itself and one nop
    for lsls in 0..3 {
        assert_eq!(words_run_before_the_interrupt(lsls), 5, "variant {lsls}");
    }
}
