//! How far ahead of a reference this machine is while a game works through a long job (loading, unpacking): for each dump of
//! the reference's work RAM it finds the clocks at which ours is most like it.
//!
//! `cargo run --release -p sms --example phase -- ROM DUMP_DIR FIRST LAST STEP`, the dumps being `DUMP_DIR/r<frame>` (`refharness
//! --ram-at`). Printed: the frame, how many bytes still differ at the best moment, and that moment's first and last clock counted
//! from the end of the same frame here, and up to eight of those bytes (address:ours/reference). A steady number is the two emulators' different place of the frame's end; one that grows
//! is time that one of them does not count.

use sms::{Config, Model, Region, Sms, Tv, cart};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [rom, dir, first, last, step] = &args[..] else {
        eprintln!("usage: phase ROM DUMP_DIR FIRST LAST STEP");
        std::process::exit(2);
    };
    let number = |s: &String| s.parse::<u64>().expect("a frame number");
    let rom = std::fs::read(rom).expect("ROM");
    let region = cart::header_region(&rom).map_or(Region::Japan, |(_, r)| r);
    let tv = if cart::cart_needs_pal(&rom) {
        Tv::Pal
    } else {
        Tv::Ntsc
    };
    let mut machine = Sms::new(Config {
        model: Model::MasterSystem,
        region,
        tv,
        rom,
        bios: None,
    })
    .expect("machine");
    // clocks since power-on, and where each of our frames ended
    let (mut clock, mut frame) = (0i64, 0u64);
    let mut ends: Vec<i64> = Vec::new();
    let mut wanted: Vec<(u64, Vec<u8>, usize, i64, i64, String)> = (number(first)..=number(last))
        .step_by(number(step) as usize)
        .map(|f| {
            let dump = std::fs::read(format!("{dir}/r{f}")).expect("dump");
            (f, dump, usize::MAX, 0, 0, String::new())
        })
        .collect();
    while frame < number(last) + 3 {
        let (cycles, ended) = machine.step_frame();
        clock += i64::from(cycles);
        for (f, dump, best, from, to, which) in &mut wanted {
            if frame + 1 < *f || frame > *f + 2 {
                continue;
            }
            let n = dump
                .iter()
                .take(0x2000)
                .enumerate()
                .filter(|(i, v)| machine.sys.peek(0xC000 + *i as u16) != **v)
                .count();
            if n < *best {
                (*best, *from, *to) = (n, clock, clock);
                *which = (0..0x2000u16)
                    .map(|i| (i, machine.sys.peek(0xC000 + i), dump[usize::from(i)]))
                    .filter(|(_, ours, theirs)| ours != theirs)
                    .take(8)
                    .map(|(i, ours, theirs)| format!(" {:04X}:{ours:02X}/{theirs:02X}", 0xC000 + i))
                    .collect();
            } else if n == *best {
                *to = clock;
            }
        }
        if ended {
            ends.push(clock);
            frame += 1;
        }
    }
    for (f, _, n, from, to, which) in wanted {
        let end = ends[f as usize];
        println!(
            "frame {f}: {n} bytes differ, {} to {} clocks{which}",
            from - end,
            to - end
        );
    }
}
