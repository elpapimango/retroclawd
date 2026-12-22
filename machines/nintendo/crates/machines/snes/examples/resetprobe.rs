//! Reset probe: the first instructions of a 32 KB LoROM latch the H/V counters and read RDNMI and HVBJOY, storing them in WRAM
//! ($700000.., the cartridge SRAM, which the reference exposes): H low, H high, V low, V high, RDNMI, HVBJOY. Prints ours and (with RC_LIBRETRO_CORES set) bsnes's.
//! `cargo run --release -p snes --example resetprobe`

use refharness::InputScript;
use refharness::core::{Options, run};

fn rom() -> Vec<u8> {
    let mut r = vec![0xFFu8; 0x8000];
    let mut code: Vec<u8> = vec![0xAD, 0x37, 0x21]; // LDA $2137: latch H/V
    for (slot, reg) in [0x213Cu16, 0x213C, 0x213D, 0x213D, 0x4210, 0x4212]
        .into_iter()
        .enumerate()
    {
        code.extend([0xAD, reg as u8, (reg >> 8) as u8, 0x85, slot as u8]); // LDA reg; STA $slot
    }
    code.extend([0x9C, 0x2C, 0x21]); // STZ $212C: no layers, the backdrop shows
    code.extend([0xA9, 0x0F, 0x8D, 0x00, 0x21]); // brightness 15, display on
    code.extend([0xA2, 0x00]); // LDX #0
    let top = code.len();
    code.extend([
        0xB5, 0x00, 0x9C, 0x21, 0x21, 0x8D, 0x22, 0x21, 0x9C, 0x22, 0x21,
    ]); // LDA $00,X; colour 0 = A
    code.extend([0xA0, 0x03]); // LDY #3
    let wait = code.len();
    code.extend([
        0xAD, 0x12, 0x42, 0x10, 0xFB, 0xAD, 0x12, 0x42, 0x30, 0xFB, 0x88,
    ]);
    let off = (wait as i32 - (code.len() as i32 + 2)) as i8 as u8;
    code.extend([0xD0, off]);
    code.extend([0xE8, 0xE0, 0x06]);
    let off = (top as i32 - (code.len() as i32 + 2)) as i8 as u8;
    code.extend([0xD0, off]);
    code.extend([0x80, 0xFE]);
    r[..code.len()].copy_from_slice(&code);
    for b in &mut r[0x7FC0..0x7FE0] {
        *b = 0;
    }
    r[0x7FC0..0x7FC0 + 10].copy_from_slice(b"BRIGHTNESS");
    for i in 10..21 {
        r[0x7FC0 + i] = b' ';
    }
    r[0x7FD5] = 0x20; // LoROM, slow
    r[0x7FD6] = 0x00;
    r[0x7FD7] = 0x05; // 32 KB
    r[0x7FD8] = 0x00;
    r[0x7FD9] = 0x01;
    r[0x7FDA] = 0x00;
    // vectors: everything to $8000 (emulation RESET at $FFFC)
    for v in [
        0x7FE4usize,
        0x7FE6,
        0x7FE8,
        0x7FEA,
        0x7FEE,
        0x7FF4,
        0x7FF6,
        0x7FF8,
        0x7FFA,
        0x7FFC,
        0x7FFE,
    ] {
        r[v] = 0x00;
        r[v + 1] = 0x80;
    }
    r[0x7FDC..0x7FE0].fill(0);
    let sum: u32 = r.iter().map(|&b| b as u32).sum::<u32>() & 0xFFFF;
    let (s, c) = (sum as u16, !(sum as u16));
    r[0x7FDC] = c as u8;
    r[0x7FDD] = (c >> 8) as u8;
    r[0x7FDE] = s as u8;
    r[0x7FDF] = (s >> 8) as u8;
    r
}

fn main() {
    let rom = rom();
    let frames = 30usize;
    let sfc = sfc::Sfc::parse(&rom).unwrap();
    let mut s = snes::Snes::from_sfc(&sfc);
    let mut ours = Vec::new();
    for _ in 0..frames {
        s.run_frame();
        let p = s.sys.ppu.picture().nth(100 * 256 + 128).unwrap();
        ours.push(decode([(p >> 16) as u8, (p >> 8) as u8, p as u8]));
    }
    println!("ours : {ours:02x?}");
    if let (Some(cores), Some(sys)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
    ) {
        let path = std::env::temp_dir().join("resetprobe.sfc");
        std::fs::write(&path, &rom).unwrap();
        let o = run(&Options {
            core: std::path::PathBuf::from(cores)
                .join("bsnes_libretro.dll")
                .to_str()
                .unwrap()
                .into(),
            rom: path.to_str().unwrap().into(),
            frames: frames as u64,
            system_dir: std::path::PathBuf::from(sys).to_str().unwrap().into(),
            script: InputScript::default(),
            options: vec![("bsnes_video_gamma".into(), "100".into())],
            keep: vec![],
            keep_all: true,
            probe: None,
        })
        .unwrap();
        let theirs: Vec<u16> = o
            .frames
            .iter()
            .map(|f| {
                let rgb = f.rgb.as_ref().unwrap();
                let i = (100 * 256 + 128) * 3;
                decode([rgb[i], rgb[i + 1], rgb[i + 2]])
            })
            .collect();
        println!("bsnes: {theirs:02x?}");
    }
}

/// 8-bit channel back to the 5-bit colour component, then the 15-bit colour back to the byte the ROM stored.
fn decode(p: [u8; 3]) -> u16 {
    let c5 = |v: u8| (u16::from(v) * 31 + 127) / 255;
    c5(p[0]) | c5(p[1]) << 5 | c5(p[2]) << 10
}
