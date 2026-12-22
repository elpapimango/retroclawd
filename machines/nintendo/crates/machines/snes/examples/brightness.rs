//! Brightness probe: a 32 KB LoROM that sets backdrop colour 0 to the given value and steps INIDISP's brightness 0..15,
//! four frames each. Prints the centre pixel per frame from ours and (with RC_LIBRETRO_CORES set) from bsnes.
//! `cargo run --release -p snes --example brightness -- [COLOUR15 (hex, default 7FFF)]`

use refharness::InputScript;
use refharness::core::{Options, run};

fn rom(colour: u16) -> Vec<u8> {
    let mut r = vec![0xFFu8; 0x8000];
    let code: Vec<u8> = vec![
        0x78,
        0xA9,
        0x8F,
        0x8D,
        0x00,
        0x21,
        0x9C,
        0x21,
        0x21,
        0xA9,
        colour as u8,
        0x8D,
        0x22,
        0x21,
        0xA9,
        (colour >> 8) as u8,
        0x8D,
        0x22,
        0x21,
        0x9C,
        0x2C,
        0x21,
        0xA2,
        0x00, // 8000..: setup, X = 0
        0x8A,
        0x8D,
        0x00,
        0x21,
        0xA0,
        0x04, // 8018: TXA, STA $2100, LDY #4
        0xAD,
        0x12,
        0x42,
        0x10,
        0xFB,
        0xAD,
        0x12,
        0x42,
        0x30,
        0xFB,
        0x88,
        0xD0,
        0xF3, // frame wait
        0xE8,
        0xE0,
        0x10,
        0xD0,
        0xE8,
        0x80,
        0xFE,
    ];
    if std::env::var_os("BRIGHTNESS_NMI").is_some() {
        // the same fade, one step per NMI instead of polling $4212: reset enables NMI and idles, the handler at $8040 steps INIDISP
        let setup = [
            0x78,
            0xA9,
            0x8F,
            0x8D,
            0x00,
            0x21,
            0x9C,
            0x21,
            0x21,
            0xA9,
            colour as u8,
            0x8D,
            0x22,
            0x21,
            0xA9,
            (colour >> 8) as u8,
            0x8D,
            0x22,
            0x21,
            0x9C,
            0x2C,
            0x21,
            0xA2,
            0x00,
            0xA9,
            0x80,
            0x8D,
            0x00,
            0x42,
            0x80,
            0xFE,
        ];
        let mut setup = setup.to_vec();
        if std::env::var_os("BRIGHTNESS_POLL").is_some() {
            // the HelloWorld loop: wait for the vblank flag by polling $4210, then step INIDISP
            setup.truncate(22);
            setup.extend([
                0xA2, 0x00, 0x2C, 0x10, 0x42, 0x10, 0xFB, 0xE8, 0x8A, 0x8D, 0x00, 0x21, 0x80, 0xF4,
            ]);
        }
        r[..setup.len()].copy_from_slice(&setup);
        let nmi = [0xE8u8, 0x8A, 0x8D, 0x00, 0x21, 0x40];
        r[0x40..0x40 + nmi.len()].copy_from_slice(&nmi);
        r[0x7FFA] = 0x40;
        r[0x7FFB] = 0x80;
    } else {
        r[..code.len()].copy_from_slice(&code);
    }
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
    if std::env::var_os("BRIGHTNESS_NMI").is_some() {
        r[0x7FFA] = 0x40;
        r[0x7FFB] = 0x80;
        r[0x7FEA] = 0x40;
        r[0x7FEB] = 0x80;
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
    let colour = std::env::args()
        .nth(1)
        .map(|s| u16::from_str_radix(&s, 16).unwrap())
        .unwrap_or(0x7FFF);
    let rom = rom(colour);
    let frames = 90usize;
    let sfc = sfc::Sfc::parse(&rom).unwrap();
    let mut s = snes::Snes::from_sfc(&sfc);
    let mut mine = Vec::new();
    for _ in 0..frames {
        s.run_frame();
        let p = s.sys.ppu.picture().nth(100 * 256 + 128).unwrap();
        mine.push([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    let mut theirs: Vec<[u8; 3]> = Vec::new();
    if let (Some(cores), Some(sys)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
    ) {
        let path = std::env::temp_dir().join("brightness.sfc");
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
            options: std::env::var("BSNES_OPTS")
                .unwrap_or_else(|_| {
                    "bsnes_video_gamma=100,bsnes_video_luminance=100,bsnes_video_saturation=100"
                        .into()
                })
                .split(',')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            keep: vec![],
            keep_all: true,
            probe: None,
        })
        .unwrap();
        for f in &o.frames {
            let rgb = f.rgb.as_ref().unwrap();
            let w = rgb.len() / 3 / 224.min(rgb.len() / 3 / 256).max(1);
            let _ = w;
            let i = (100 * 256 + 128) * 3;
            theirs.push([rgb[i], rgb[i + 1], rgb[i + 2]]);
        }
    }
    for (i, m) in mine.iter().enumerate().take(frames) {
        let t = theirs
            .get(i)
            .map(|t| format!("{:02x}{:02x}{:02x}", t[0], t[1], t[2]))
            .unwrap_or_default();
        println!(
            "frame {:2}: ours {:02x}{:02x}{:02x}  bsnes {t}",
            i + 1,
            m[0],
            m[1],
            m[2]
        );
    }
}
