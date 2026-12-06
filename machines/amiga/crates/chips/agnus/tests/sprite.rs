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
