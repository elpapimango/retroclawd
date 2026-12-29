//! The cycles the VIC-II's sprites steal, the last cycle of its sprite DMA check and the length of its frame, compared
//! with VICE's x64sc for the 6569, the 6567R8 and the 6567R56A. `machines/commodore/scenarios/c64/vic_timing.py DIR`
//! builds the programs and runs them in VICE; then
//! `RC_VIC_TIMING=DIR cargo test -p c64 --test vic_timing -- --ignored`.

use c64::{C64, VicAccuracy};
use machine::{Machine, Region};

#[test]
#[ignore = "needs a folder made by scenarios/c64/vic_timing.py"]
fn the_vic_steals_the_same_cycles_as_vice() {
    let dir = std::path::PathBuf::from(std::env::var("RC_VIC_TIMING").expect("RC_VIC_TIMING"));
    let mut wrong = Vec::new();
    for (line, name) in [(63, "6569"), (65, "6567R8"), (64, "6567R56A")] {
        let program = std::fs::read(dir.join(format!("p{line}.prg"))).unwrap();
        let want = std::fs::read(dir.join(format!("ref{line}.bin"))).unwrap();
        let mut c64 = C64::new(vec![0; 8192], vec![0; 8192], vec![0; 4096]).unwrap();
        c64.set_vic_accuracy(VicAccuracy::Cycle);
        match line {
            63 => c64.set_region(Region::Pal),
            65 => c64.set_region(Region::Ntsc),
            _ => c64.set_ntsc_r56a(),
        }
        c64.load(0x0801, &program[2..]);
        c64.set_pc(0x080D);
        // `done` is the only place that writes the border colour
        let mut steps = 0u64;
        while c64.read_memory(0xD020) & 0x0F != 7 {
            c64.step();
            steps += 1;
            assert!(steps < 50_000_000, "{name}: the program did not finish");
        }
        let got: Vec<u8> = (0..want.len())
            .map(|i| c64.read_memory(0x4000 + i as machine::Addr))
            .collect();
        // $5202-$52FF is not written
        let bad: Vec<usize> = (0..0x1202)
            .chain(0x1300..0x1388)
            .filter(|&i| got[i] != want[i])
            .collect();
        if let Some(&first) = bad.first() {
            wrong.push(format!(
                "{name}: {} of {} bytes differ, the first at {first:#x}: {:?}, VICE {:?}",
                bad.len(),
                want.len(),
                &got[first..(first + 8).min(got.len())],
                &want[first..(first + 8).min(want.len())]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
