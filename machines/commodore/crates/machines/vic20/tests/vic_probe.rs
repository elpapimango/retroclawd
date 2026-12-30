//! The VIC-I's display and bus against VICE: `scenarios/vic20/vic_probe.py DIR` runs the probes there, this runs them
//! here (`RC_VIC20_PROBE=DIR cargo test --release -p vic20 --test vic_probe -- --ignored --nocapture`).

use machine::Machine;
use std::collections::HashMap;
use std::path::Path;
use vic_i::Standard;
use vic20::{Expansion, Roms, Timing, Vic20};

fn rom(name: &str) -> Vec<u8> {
    let path = format!("{}/../../../roms/vic20/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn run(m: &mut Vic20, cycles: u32) {
    let mut left = i64::from(cycles);
    while left > 0 {
        left -= i64::from(m.step());
    }
}

fn machine(standard: Standard, program: &[u8]) -> Vic20 {
    let kernal = match standard {
        Standard::Pal => "kernal-901486-07.bin",
        Standard::Ntsc => "kernal-901486-06.bin",
    };
    let roms = Roms {
        basic: rom("basic-901486-01.bin"),
        kernal: rom(kernal),
        characters: rom("chargen-901460-03.bin"),
    };
    let mut m = Vic20::new(roms, standard, Expansion::None, Timing::Accurate).unwrap();
    run(&mut m, 3_000_000);
    m.load(
        u16::from_le_bytes([program[0], program[1]]).into(),
        &program[2..],
    );
    m.set_pc(0x1200);
    m
}

type Rgb = [u8; 3];

/// Dots that differ. A colour of VICE's stands for the one of ours it was seen with most when it was first met: in
/// the `still` picture, which has them all. The dots that leave the chip after the line has ended are left out: VICE
/// draws them with the line, so a write that comes in time for them shows in ours only.
fn picture(m: &Vic20, reference: &[u8], name: &str, colors: &mut HashMap<Rgb, Rgb>) -> usize {
    let word = |at: usize| usize::from(u16::from_le_bytes([reference[at], reference[at + 1]]));
    let (width, height) = (word(0), word(2));
    let (own_width, own_height, own) = m.render_frame().unwrap();
    let (own_width, own_height) = (own_width as usize, own_height as usize);
    let mut pairs: HashMap<[u8; 3], HashMap<[u8; 3], usize>> = HashMap::new();
    let mut dots = Vec::new();
    for y in 0..height.min(own_height - 28) {
        for x in 0..width.min(own_width - 24) {
            let theirs = &reference[4 + (y * width + x) * 3..][..3];
            let ours = &own[((y + 28) * own_width + x) * 3..][..3];
            let (theirs, ours): ([u8; 3], [u8; 3]) =
                (theirs.try_into().unwrap(), ours.try_into().unwrap());
            *pairs.entry(theirs).or_default().entry(ours).or_default() += 1;
            dots.push((x, y + 28, theirs, ours));
        }
    }
    for (theirs, ours) in pairs {
        colors
            .entry(theirs)
            .or_insert(*ours.iter().max_by_key(|(_, n)| **n).unwrap().0);
    }
    let stands = &*colors;
    let wrong: Vec<_> = dots.iter().filter(|(_, _, t, o)| stands[t] != *o).collect();
    if let (Some(first), Some(last)) = (wrong.first(), wrong.last()) {
        eprintln!(
            "{name}: {} dots, from ({}, {}) to ({}, {})",
            wrong.len(),
            first.0,
            first.1,
            last.0,
            last.1
        );
        if std::env::var("RC_ROWS").is_ok() {
            for line in [first.1, first.1 + 1, first.1 + 2, first.1 + 3] {
                for side in 0..2 {
                    let row: String = dots
                        .iter()
                        .filter(|d| d.1 == line)
                        .map(|d| {
                            let c = if side == 0 { stands[&d.2] } else { d.3 };
                            char::from(b'a' + (c[0] / 40 * 3 + c[1] / 60 * 5 + c[2] / 90) % 26)
                        })
                        .collect();
                    eprintln!("{line} {} {row}", ["VICE", "ours"][side]);
                }
            }
        }
        let mut lines: Vec<_> = wrong.iter().map(|d| d.1).collect();
        lines.dedup();
        for line in lines.iter().take(6) {
            let xs: Vec<_> = wrong.iter().filter(|d| d.1 == *line).map(|d| d.0).collect();
            eprintln!("  line {line}: {xs:?}");
        }
    }
    wrong.len()
}

#[test]
#[ignore = "needs RC_VIC20_PROBE, a folder vic_probe.py has filled"]
fn the_vic_i_draws_and_reads_as_in_vice() {
    let dir = std::env::var("RC_VIC20_PROBE").expect("RC_VIC20_PROBE");
    let only = std::env::var("RC_ONLY").unwrap_or_default();
    let mut failed = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(Path::new(&dir))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "prg"))
        .collect();
    names.sort_by_key(|p| !p.to_str().unwrap().contains("still"));
    assert!(!names.is_empty());
    let mut colors = HashMap::new();
    for path in names {
        let name = path.file_stem().unwrap().to_str().unwrap().to_string();
        if !name.starts_with(&only) && !name.starts_with("still") {
            continue;
        }
        let standard = if name.ends_with("pal") {
            Standard::Pal
        } else {
            Standard::Ntsc
        };
        let mut m = machine(standard, &std::fs::read(&path).unwrap());
        run(&mut m, 5_000_000);
        if let Ok(reference) = std::fs::read(path.with_extension("rgb")) {
            if picture(&m, &reference, &name, &mut colors) != 0 {
                failed.push(name);
            }
        } else {
            let reference = std::fs::read(path.with_extension("bin")).unwrap();
            let reference = &reference[reference.len() - 0x400..];
            let own: Vec<u8> = (0..0x400).map(|i| m.read_memory(0x1800 + i)).collect();
            let _ = std::fs::write(path.with_extension("own"), own);
            for (part, title) in ["$9004", "$9003", "$9400", "$9800", "pen x", "pen y"]
                .iter()
                .enumerate()
            {
                let at = part * 128;
                let ours: Vec<u8> = (at..at + 128)
                    .map(|i| m.read_memory(0x1800 + i as u64))
                    .collect();
                if ours != reference[at..at + 128] {
                    eprintln!(
                        "{name} {title}\n  ours {ours:02x?}\n  VICE {:02x?}",
                        &reference[at..at + 128]
                    );
                    failed.push(format!("{name} {title}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
