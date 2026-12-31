//! How long the CIA's serial register shifts, against VICE's x64sc: `machines/commodore/scenarios/c64/sdr_probe.py DIR`,
//! then `RC_SDR_PROBE=DIR cargo test --release -p c64 --test sdr_probe -- --ignored`.

use c64::{C64, VicAccuracy};
use machine::Machine;

#[test]
#[ignore = "needs a folder made by scenarios/c64/sdr_probe.py"]
fn the_serial_register_shifts_as_in_vice() {
    let dir = std::path::PathBuf::from(std::env::var("RC_SDR_PROBE").expect("RC_SDR_PROBE"));
    let program = std::fs::read(dir.join("sdr.prg")).unwrap();
    let want = std::fs::read(dir.join("sdr.bin")).unwrap();
    let mut c64 = C64::new(vec![0; 8192], vec![0; 8192], vec![0; 4096]).unwrap();
    c64.set_vic_accuracy(VicAccuracy::Cycle);
    c64.load(0x1000, &program[2..]);
    c64.set_pc(0x1000);
    let end = 0x1000 + program.len() as u64 - 2 - 3;
    let mut steps = 0u64;
    while c64.pc() != end {
        c64.step();
        steps += 1;
        assert!(steps < 2_000_000, "the program did not finish");
    }
    let got: Vec<u8> = (0..81).map(|i| c64.read_memory(0x4000 + i)).collect();
    for (row, (ours, vice)) in got.chunks(9).zip(want.chunks(9)).enumerate() {
        println!("{row}: ours {ours:?}, VICE {vice:?}");
    }
    assert_eq!(got, want[..81]);
}
