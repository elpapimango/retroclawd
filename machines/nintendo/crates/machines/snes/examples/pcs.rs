//! `pcs ROM FRAMES`: after FRAMES frames, the most frequent program counters of both processors over the next 20 frames (dev aid
//! for finding the loop a game is stuck in).
use std::collections::BTreeMap;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        n.run_frame();
    }
    let (mut main, mut spc) = (BTreeMap::new(), BTreeMap::new());
    let mut ended = 0;
    while ended < 20 {
        let (_, e) = n.step();
        ended += e as u32;
        *main.entry(n.cpu.pc24()).or_insert(0u32) += 1;
        *spc.entry(n.spc.pc).or_insert(0u32) += 1;
    }
    let top = |m: BTreeMap<u32, u32>| {
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by_key(|&(_, c)| std::cmp::Reverse(c));
        v.truncate(6);
        v
    };
    println!("main {:06X?}", top(main));
    println!(
        "spc  {:04X?}",
        top(spc.into_iter().map(|(k, v)| (k as u32, v)).collect())
    );
}
