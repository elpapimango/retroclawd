//! The SP0256-AL2's allophones against their published lengths ("Actual" column of the allophone list in Martin Korth's ZX
//! documentation, calculated from the ROM at 3.12 MHz). Needs the 2 KB ROM: `RC_SP0256_AL2=path/to/sp0256a-al2.bin`.

use sp0256::Sp0256;

/// Lengths in samples (0.1 ms).
const LENGTHS: [u32; 64] = [
    64, 256, 448, 960, 1984, 2912, 1729, 546, 768, 1472, 984, 1729, 455, 960, 1274, 546, 1820, 768,
    1365, 1729, 2002, 455, 637, 728, 637, 1274, 819, 896, 364, 1280, 728, 1729, 2548, 721, 1105,
    1274, 721, 1984, 1341, 819, 1088, 1344, 1152, 1486, 2002, 819, 1456, 2457, 1452, 910, 1472,
    1092, 2093, 1729, 1820, 640, 1365, 1260, 2366, 2002, 2457, 694, 1365, 502,
];

#[test]
fn every_allophone_lasts_as_long_as_published() {
    let Some(path) = std::env::var_os("RC_SP0256_AL2") else {
        eprintln!("skipped: RC_SP0256_AL2 is not set");
        return;
    };
    let rom = std::fs::read(path).expect("the AL2 ROM");
    let mut wrong = Vec::new();
    for (allophone, &expected) in LENGTHS.iter().enumerate() {
        let mut chip = Sp0256::new(rom.clone());
        chip.write(allophone as u8);
        let mut samples = 0;
        loop {
            chip.sample();
            if chip.halted() || samples > 10_000 {
                break;
            }
            samples += 1;
        }
        if samples != expected {
            wrong.push((allophone, samples, expected));
        }
    }
    assert!(
        wrong.is_empty(),
        "(allophone, samples, published): {wrong:?}"
    );
}
