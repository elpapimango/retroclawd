use agnus::sprite::{FIRST_LINE, SpriteDma, SpriteWrite, slot_hpos};

/// A sprite list: control pair for lines 40..43, three data pairs, an all-zero terminator.
fn list() -> Vec<u16> {
    vec![
        0x2800, 0x2B00, // VSTART 40, VSTOP 43
        0x1111, 0x2222, 0x3333, 0x4444, 0x5555, 0x6666, // three lines
        0x0000, 0x0000, // terminator
    ]
}

fn run_frame(d: &mut SpriteDma, mem: &[u16], enabled: bool, lines: u16) -> Vec<(u16, SpriteWrite)> {
    let mut out = Vec::new();
    for vpos in 0..lines {
        for hpos in 0..227 {
            let r = |a: u32| mem.get((a / 2) as usize).copied().unwrap_or(0);
            if let Some(w) = d.slot(vpos, hpos, enabled, r) {
                out.push((vpos, w));
            }
        }
    }
    out
}

#[test]
fn a_sprite_list_is_read_two_words_per_line_between_vstart_and_vstop() {
    let mem = list();
    let mut d = SpriteDma::new();
    d.write_pt(0, true, 0);
    d.write_pt(0, false, 0);
    d.start_frame();
    let got = run_frame(&mut d, &mem, true, 60);
    assert_eq!(
        got[0],
        (
            FIRST_LINE,
            SpriteWrite::Control {
                sprite: 0,
                pos: 0x2800,
                ctl: 0x2B00
            }
        )
    );
    let data: Vec<_> = got
        .iter()
        .filter(|(_, w)| matches!(w, SpriteWrite::Data { sprite: 0, .. }))
        .map(|(v, w)| (*v, *w))
        .collect();
    assert_eq!(
        data,
        vec![
            (
                40,
                SpriteWrite::Data {
                    sprite: 0,
                    a: 0x1111,
                    b: 0x2222
                }
            ),
            (
                41,
                SpriteWrite::Data {
                    sprite: 0,
                    a: 0x3333,
                    b: 0x4444
                }
            ),
            (
                42,
                SpriteWrite::Data {
                    sprite: 0,
                    a: 0x5555,
                    b: 0x6666
                }
            ),
        ]
    );
    // at VSTOP the terminator pair is read as the next control words
    assert!(got.contains(&(
        43,
        SpriteWrite::Control {
            sprite: 0,
            pos: 0,
            ctl: 0
        }
    )));
    assert_eq!(d.pointer(0), 20);
}

#[test]
fn the_pointers_are_not_reloaded_but_every_frame_starts_with_a_control_pair() {
    let mem = list();
    let mut d = SpriteDma::new();
    d.start_frame();
    run_frame(&mut d, &mem, true, 60);
    let p = d.pointer(0);
    d.write_pt(0, false, 0);
    d.start_frame();
    let got = run_frame(&mut d, &mem, true, 30);
    assert!(
        matches!(got[0].1, SpriteWrite::Control { .. }),
        "the copper rewrote the pointer: a control pair first"
    );
    assert_ne!(p, 0);
}

#[test]
fn a_disabled_dma_reads_nothing_and_keeps_the_pointer() {
    let mem = list();
    let mut d = SpriteDma::new();
    d.start_frame();
    assert!(run_frame(&mut d, &mem, false, 60).is_empty());
    assert_eq!(d.pointer(0), 0);
}

#[test]
fn a_vstop_before_vstart_reads_the_next_control_pair_at_vstop_and_a_vstart_in_the_past_never_starts()
 {
    // VSTART 50, VSTOP 45: the data are never read; VSTART 10 is already past (the lines before 25 do not run DMA)
    let mem = vec![0x3200, 0x2D00, 1, 2, 0, 0, 0x0A00, 0x1E00, 1, 2, 0, 0];
    let mut d = SpriteDma::new();
    d.start_frame();
    let got = run_frame(&mut d, &mem, true, 80);
    let data = got
        .iter()
        .filter(|(_, w)| matches!(w, SpriteWrite::Data { sprite: 0, .. }))
        .count();
    // the channel reads its next control pair when the beam reaches VSTOP (45), before VSTART (50) was reached: the first sprite is never
    // drawn (fact S6, observed in the reference with probe p29)
    assert_eq!(data, 0);
    assert!(
        got.iter()
            .any(|(v, w)| *v == 45 && matches!(w, SpriteWrite::Control { sprite: 0, .. }))
    );
    let mut d = SpriteDma::new();
    d.write_pt(1, false, 12);
    d.start_frame();
    let got = run_frame(&mut d, &mem, true, 80);
    assert!(
        got.iter()
            .all(|(_, w)| !matches!(w, SpriteWrite::Data { sprite: 1, .. }))
    );
}

#[test]
fn each_channel_has_its_own_slot() {
    let slots: Vec<u16> = (0..8).map(slot_hpos).collect();
    let mut s = slots.clone();
    s.dedup();
    assert_eq!(s.len(), 8);
}

/// AGA sprite widths (fact A10): FMODE bits 3-2 (SPAGEM, SPR32) of 01 or 10 make a line's data two words an array, 11 four; the control block is as wide
/// as the data (POS, CTL, then padding), and a line is the A words followed by the B words.
#[test]
fn a_wide_sprite_list_is_read_in_blocks_as_wide_as_the_fetch() {
    for (fmode, n) in [(0x4u16, 2usize), (0x8, 2), (0xC, 4)] {
        let mut mem = vec![0x2800, 0x2A00]; // VSTART 40, VSTOP 42
        mem.extend([0xEEEE].repeat(2 * n - 2)); // padding of the control block
        for line in 0..2u16 {
            for w in 0..n as u16 {
                mem.push(0x1000 + line * 0x100 + w); // A words
            }
            for w in 0..n as u16 {
                mem.push(0x2000 + line * 0x100 + w); // B words
            }
        }
        mem.extend([0, 0, 0, 0]);
        let mut d = SpriteDma::new();
        d.write_fmode(fmode);
        d.write_pt(0, true, 0);
        d.write_pt(0, false, 0);
        d.start_frame();
        let got = run_frame(&mut d, &mem, true, 60);
        assert!(matches!(
            got[0].1,
            SpriteWrite::Control {
                pos: 0x2800,
                ctl: 0x2A00,
                ..
            }
        ));
        let lines: Vec<_> = got
            .iter()
            .filter_map(|(v, w)| match w {
                SpriteWrite::WideData {
                    sprite: 0,
                    a,
                    b,
                    n: k,
                } => Some((*v, *a, *b, *k)),
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 2, "fmode {fmode:#x}");
        let (v, a, b, k) = lines[1];
        assert_eq!((v, usize::from(k)), (41, n));
        for w in 0..n {
            assert_eq!(a[w], 0x1100 + w as u16, "A word {w}");
            assert_eq!(b[w], 0x2100 + w as u16, "B word {w}");
        }
    }
}

#[test]
fn a_doubled_sprite_fetches_a_row_every_second_line() {
    let mut d = agnus::sprite::SpriteDma::new();
    d.write_fmode(0x8000);
    d.write_pt(0, false, 0x1000);
    // VSTART $40, VSTOP $44, SPRxPOS bit 7 set
    let read = |a: u32| match a {
        0x1000 => 0x4080,
        0x1002 => 0x4400,
        _ => a as u16,
    };
    let hpos = agnus::sprite::slot_hpos(0);
    d.slot(0x19, hpos, true, read);
    let fetched: Vec<bool> = (0x40..0x44)
        .map(|v| d.slot(v, hpos, true, read).is_some())
        .collect();
    assert_eq!(fetched, [true, false, true, false]);
    assert_eq!(d.pointer(0), 0x100C, "a header and two rows");
}
