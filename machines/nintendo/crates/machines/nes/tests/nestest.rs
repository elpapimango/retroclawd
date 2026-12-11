//! nestest (kevtris): the CPU, started at $C000 in its automatic mode, must follow the reference log (registers, cycle
//! count and PPU position) for all 8991 instructions. Needs `RC_ROMS_DIR` with `nes/other__nestest.nes` and the `.log`
//! beside it (fetched by the test-ROM script; never committed); skipped when unset.

use std::path::PathBuf;

fn rom_dir() -> Option<PathBuf> {
    std::env::var_os("RC_ROMS_DIR").map(|d| PathBuf::from(d).join("nes"))
}

fn field(line: &str, key: &str) -> u32 {
    let i = line
        .find(key)
        .unwrap_or_else(|| panic!("no {key} in {line}"))
        + key.len();
    let rest = line[i..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(rest.len());
    let radix = if matches!(key, "A:" | "X:" | "Y:" | "P:" | "SP:") {
        16
    } else {
        10
    };
    u32::from_str_radix(&rest[..end], radix).unwrap()
}

#[test]
fn nestest_follows_the_reference_log() {
    let Some(dir) = rom_dir() else {
        eprintln!("RC_ROMS_DIR unset: skipped");
        return;
    };
    let rom = std::fs::read(dir.join("other__nestest.nes")).expect("nestest.nes");
    let log = std::fs::read_to_string(dir.join("other__nestest.log")).expect("nestest.log");
    let mut nes = nes::Nes::from_ines(&rom).unwrap();
    // Automatic mode: start at $C000 with the state the log begins with (seven cycles after reset, PPU at 0,21).
    nes.cpu.pc = 0xC000;
    nes.cpu.p = 0x24;
    assert_eq!(nes.sys.cycles, 7);
    nes.sys.ppu.scanline = 0;
    nes.sys.ppu.dot = 21;
    for (n, line) in log.lines().enumerate() {
        let want_pc = u16::from_str_radix(&line[..4], 16).unwrap();
        let ctx = format!("line {}: {line}", n + 1);
        assert_eq!(nes.cpu.pc, want_pc, "{ctx}");
        assert_eq!(nes.cpu.a as u32, field(line, "A:"), "A {ctx}");
        assert_eq!(nes.cpu.x as u32, field(line, "X:"), "X {ctx}");
        assert_eq!(nes.cpu.y as u32, field(line, "Y:"), "Y {ctx}");
        assert_eq!(nes.cpu.p as u32, field(line, "P:"), "P {ctx}");
        assert_eq!(nes.cpu.sp as u32, field(line, "SP:"), "SP {ctx}");
        assert_eq!(nes.sys.cycles as u32, field(line, "CYC:"), "CYC {ctx}");
        let ppu = &line[line.find("PPU:").unwrap() + 4..];
        let (sl, dot) = ppu.split_once(',').unwrap();
        assert_eq!(
            nes.sys.ppu.scanline as u32,
            sl.trim().parse::<u32>().unwrap(),
            "scanline {ctx}"
        );
        assert_eq!(
            nes.sys.ppu.dot as u32,
            dot.split_whitespace()
                .next()
                .unwrap()
                .parse::<u32>()
                .unwrap(),
            "dot {ctx}"
        );
        nes.step();
    }
    // nestest leaves its result in $0002 and $0003: zero means every test passed.
    assert_eq!((nes.sys.ram[2], nes.sys.ram[3]), (0, 0));
}
