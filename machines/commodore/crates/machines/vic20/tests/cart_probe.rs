//! Runs the cartridges `scenarios/vic20/cart_probe.py` has made and compares what they read with VICE.

use machine::Machine;
use vic_i::Standard;
use vic20::{Expansion, Roms, Timing, Vic20};

#[test]
#[ignore = "needs RC_VIC20_CARTS, a folder cart_probe.py has filled"]
fn cartridges_answer_as_in_vice() {
    let dir = std::path::PathBuf::from(std::env::var_os("RC_VIC20_CARTS").expect("RC_VIC20_CARTS"));
    let rom = |name: &str| {
        std::fs::read(format!(
            "{}/../../../roms/vic20/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let (mut compared, mut different) = (0, 0);
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension() != Some("bin".as_ref()) {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let dump = std::fs::read(&path).unwrap();
        // The monitor writes a load address first.
        let expected = &dump[dump.len() - 512..];
        let crt = std::fs::read(path.with_extension("crt")).unwrap();
        // Where two fills of the RAM give two answers, the program read what nobody had written.
        let [ours, other] = [0x5a, 0xa5].map(|fill| {
            let roms = Roms {
                basic: rom("basic-901486-01.bin"),
                kernal: rom("kernal-901486-07.bin"),
                characters: rom("chargen-901460-03.bin"),
            };
            let mut m = Vic20::new(roms, Standard::Pal, Expansion::None, Timing::Accurate).unwrap();
            m.load_cartridge("crt", &crt).unwrap();
            m.fill_board_ram(fill);
            let mut last = u64::MAX;
            for _ in 0..400_000 {
                m.step();
                if m.pc() == last {
                    break;
                }
                last = m.pc();
            }
            assert_eq!(m.pc(), last, "{name} never ended");
            (0..512)
                .map(|at| m.read_memory(0x1200 + at))
                .collect::<Vec<_>>()
        });
        // The table in bank 0, after two headers.
        let table = &crt[0x40 + 0x10 + 0x800..][..0x800];
        let mut history = Vec::new();
        let mut reads = 0;
        for access in table.chunks(4).take_while(|access| access[0] != 0) {
            let address = u16::from_le_bytes([access[1], access[2]]);
            if access[0] == 2 {
                history.push(format!("{address:04x}={:02x}", access[3]));
                continue;
            }
            history.push(format!("{address:04x}?{:02x}", expected[reads]));
            if ours[reads] != other[reads] {
                reads += 1;
                continue;
            }
            let ours = ours[reads];
            compared += 1;
            // The toggle bit of a chip that failed to program: VICE takes it from its clock.
            let toggle = ours & 0x20 != 0 && ours ^ expected[reads] == 0x40;
            if ours != expected[reads] && !toggle {
                different += 1;
                if different <= 40 {
                    let from = history.len().saturating_sub(10);
                    let before = history[from..].join(" ");
                    println!("{name} read {reads}: ours {ours:02x}: {before}");
                }
            }
            reads += 1;
        }
    }
    println!("{compared} reads compared, {different} different");
    assert!(compared > 0 && different == 0);
}
