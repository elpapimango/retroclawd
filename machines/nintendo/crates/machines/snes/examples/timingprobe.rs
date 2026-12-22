//! Timing probe: a LoROM runs short snippets, each bracketed by two H/V counter latches ($2137), and shows the eight bytes read
//! back (H and V of the first and the second latch) as backdrop colours, three frames per byte. The elapsed time of a snippet is
//! the difference of the two latches, so ours and the reference can be compared operation by operation.
//! `cargo run --release -p snes --example timingprobe` (the reference runs when RC_LIBRETRO_CORES is set)

use refharness::InputScript;
use refharness::core::{Options, run};

const SHOW: u16 = 0x8F00;

fn latch_read(zp: u8) -> Vec<u8> {
    // PROBE_READS=n limits the read-backs to the first n of H low, H high, V low, V high (the rest store 0)
    let n: usize = std::env::var("PROBE_READS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    let mut code = vec![0xAD, 0x37, 0x21]; // LDA $2137
    for (i, reg) in [0x3Cu8, 0x3C, 0x3D, 0x3D].into_iter().enumerate() {
        if i < n {
            code.extend([0xAD, reg, 0x21, 0x85, zp + i as u8]);
        } else {
            code.extend([0xA9, 0x00, 0x85, zp + i as u8]); // keep the bytes defined
        }
    }
    code
}

fn rep(code: &[u8], n: usize) -> Vec<u8> {
    code.iter().copied().cycle().take(code.len() * n).collect()
}

fn snippets() -> Vec<(&'static str, Vec<u8>)> {
    let dma = |len: u16, mode: u8| -> Vec<u8> {
        vec![
            0xA9,
            mode,
            0x8D,
            0x00,
            0x43, // $4300 = mode
            0xA9,
            0x18,
            0x8D,
            0x01,
            0x43, // $4301 = $18 (VMDATAL)
            0xA9,
            0x00,
            0x8D,
            0x02,
            0x43,
            0xA9,
            0x80,
            0x8D,
            0x03,
            0x43,
            0x9C,
            0x04,
            0x43, // source $008000
            0xA9,
            len as u8,
            0x8D,
            0x05,
            0x43,
            0xA9,
            (len >> 8) as u8,
            0x8D,
            0x06,
            0x43,
            0xA9,
            0x01,
            0x8D,
            0x0B,
            0x42, // start channel 0
        ]
    };
    vec![
        ("empty", vec![]),
        ("nop x8", rep(&[0xEA], 8)),
        ("lda #1 x8", rep(&[0xA9, 0x01], 8)),
        ("lda $8000 (ROM) x8", rep(&[0xAD, 0x00, 0x80], 8)),
        ("lda $10 (dp) x8", rep(&[0xA5, 0x10], 8)),
        ("lda $0010 (abs WRAM) x8", rep(&[0xAD, 0x10, 0x00], 8)),
        ("lda $7e0010 (long) x8", rep(&[0xAF, 0x10, 0x00, 0x7E], 8)),
        ("lda $2134 (PPU) x8", rep(&[0xAD, 0x34, 0x21], 8)),
        ("lda $4210 x8", rep(&[0xAD, 0x10, 0x42], 8)),
        ("lda $4016 (joy) x8", rep(&[0xAD, 0x16, 0x40], 8)),
        ("lda $4300 x8", rep(&[0xAD, 0x00, 0x43], 8)),
        ("sta $10 x8", rep(&[0x85, 0x10], 8)),
        ("sta $0010 x8", rep(&[0x8D, 0x10, 0x00], 8)),
        ("sta $2101 x8", rep(&[0x8D, 0x01, 0x21], 8)),
        ("lda $213c x8", rep(&[0xAD, 0x3C, 0x21], 8)),
        ("lda $213d x8", rep(&[0xAD, 0x3D, 0x21], 8)),
        ("lda $213e x8", rep(&[0xAD, 0x3E, 0x21], 8)),
        ("lda $213f x8", rep(&[0xAD, 0x3F, 0x21], 8)),
        ("lda $2137 x8", rep(&[0xAD, 0x37, 0x21], 8)),
        ("lda $2180 x8", rep(&[0xAD, 0x80, 0x21], 8)),
        ("asl $10 x8", rep(&[0x06, 0x10], 8)),
        ("inc $0010 x8", rep(&[0xEE, 0x10, 0x00], 8)),
        ("adc #1 x8", rep(&[0x18, 0x69, 0x01], 8)),
        ("pha pla x8", rep(&[0x48, 0x68], 8)),
        ("jsr rts x4", rep(&[0x20, 0x00, 0x8E], 4)),
        ("lda ($10),y x8", rep(&[0xB1, 0x10], 8)),
        ("lda $8000,x x8", rep(&[0xBD, 0x00, 0x80], 8)),
        ("bne taken x8", rep(&[0xA9, 0x01, 0xD0, 0x00], 8)),
        ("rep/sep x8", rep(&[0xE2, 0x30], 8)),
        ("dma 1 byte mode 1", dma(1, 1)),
        ("dma 16 bytes mode 1", dma(16, 1)),
        ("dma 64 bytes mode 1", dma(64, 1)),
        ("dma 256 bytes mode 1", dma(256, 1)),
        ("dma 64 bytes mode 0", dma(64, 0)),
        ("nop x1 + dma 16", [rep(&[0xEA], 1), dma(16, 1)].concat()),
        ("nop x2 + dma 16", [rep(&[0xEA], 2), dma(16, 1)].concat()),
        ("nop x3 + dma 16", [rep(&[0xEA], 3), dma(16, 1)].concat()),
        ("nop x4 + dma 16", [rep(&[0xEA], 4), dma(16, 1)].concat()),
        (
            "lda #1 + dma 16",
            [rep(&[0xA9, 0x01], 1), dma(16, 1)].concat(),
        ),
        (
            "dma 16, then nop x4",
            [dma(16, 1), rep(&[0xEA], 4)].concat(),
        ),
        (
            "mul 8x8 + read",
            vec![
                0xA9, 0x07, 0x8D, 0x02, 0x42, 0x8D, 0x03, 0x42, 0xEA, 0xEA, 0xEA, 0xEA, 0xAD, 0x16,
                0x42,
            ],
        ),
    ]
}

fn rom() -> Vec<u8> {
    let mut r = vec![0xFFu8; 0x8000];
    let mut code: Vec<u8> = vec![0x78, 0x9C, 0x2C, 0x21, 0xA9, 0x0F, 0x8D, 0x00, 0x21];
    for (_, snippet) in snippets() {
        code.extend(latch_read(0));
        code.extend(&snippet);
        code.extend(latch_read(4));
        code.extend([0x20, SHOW as u8, (SHOW >> 8) as u8]);
    }
    code.extend([0x80, 0xFE]);
    assert!(code.len() < 0xE00, "program too long: {}", code.len());
    r[..code.len()].copy_from_slice(&code);
    r[0xE00] = 0x60; // $8E00: RTS for the jsr snippet
    let mut show: Vec<u8> = vec![0xA2, 0x00];
    let top = show.len();
    show.extend([
        0xB5, 0x00, 0x9C, 0x21, 0x21, 0x8D, 0x22, 0x21, 0x9C, 0x22, 0x21, 0xA0, 0x03,
    ]);
    let wait = show.len();
    show.extend([
        0xAD, 0x12, 0x42, 0x10, 0xFB, 0xAD, 0x12, 0x42, 0x30, 0xFB, 0x88,
    ]);
    let off = (wait as i32 - (show.len() as i32 + 2)) as i8 as u8;
    show.extend([0xD0, off, 0xE8, 0xE0, 0x08]);
    let off = (top as i32 - (show.len() as i32 + 2)) as i8 as u8;
    show.extend([0xD0, off, 0x60]);
    let at = (SHOW - 0x8000) as usize;
    r[at..at + show.len()].copy_from_slice(&show);
    r[0x7FC0..0x7FE0].fill(0);
    r[0x7FC0..0x7FCA].copy_from_slice(b"TIMINGPROB");
    r[0x7FCA..0x7FD5].fill(b' ');
    r[0x7FD5] = 0x20;
    r[0x7FD7] = 0x05;
    r[0x7FD9] = 0x01;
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
        r[v] = 0;
        r[v + 1] = 0x80;
    }
    let sum: u32 = r.iter().map(|&b| u32::from(b)).sum::<u32>() & 0xFFFF;
    let (s, c) = (sum as u16, !(sum as u16));
    r[0x7FDC..0x7FE0].copy_from_slice(&[c as u8, (c >> 8) as u8, s as u8, (s >> 8) as u8]);
    r
}

fn decode(p: [u8; 3]) -> u8 {
    let c5 = |v: u8| (u16::from(v) * 31 + 127) / 255;
    (c5(p[0]) | c5(p[1]) << 5 | c5(p[2]) << 10) as u8
}

/// The bytes shown, three frames each: runs of equal frames split into 3s.
fn bytes(frames: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < frames.len() {
        let mut j = i;
        while j < frames.len() && frames[j] == frames[i] {
            j += 1;
        }
        for _ in 0..(j - i) / 3 {
            out.push(frames[i]);
        }
        i = j;
    }
    out
}

/// Dots elapsed between the two latches of a snippet's eight bytes.
fn elapsed(b: &[u8]) -> i32 {
    let at = |lo: u8, hi: u8| i32::from(lo) | i32::from(hi & 1) << 8;
    let (h1, v1, h2, v2) = (
        at(b[0], b[1]),
        at(b[2], b[3]),
        at(b[4], b[5]),
        at(b[6], b[7]),
    );
    (v2 - v1) * 1364 + (h2 - h1) * 4
}

fn main() {
    let rom = rom();
    let names: Vec<&str> = snippets().iter().map(|s| s.0).collect();
    let frames = names.len() * 8 * 3 + 40;
    let sfc = sfc::Sfc::parse(&rom).unwrap();
    let mut s = snes::Snes::from_sfc(&sfc);
    let mut mine = Vec::new();
    for _ in 0..frames {
        s.run_frame();
        let p = s.sys.ppu.picture().nth(100 * 256 + 128).unwrap();
        mine.push(decode([(p >> 16) as u8, (p >> 8) as u8, p as u8]));
    }
    let mine = bytes(&mine);
    let mut theirs = Vec::new();
    if let (Some(cores), Some(sys)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
    ) {
        let path = std::env::temp_dir().join("timingprobe.sfc");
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
        let f: Vec<u8> = o
            .frames
            .iter()
            .map(|f| {
                let rgb = f.rgb.as_ref().unwrap();
                let i = (100 * 256 + 128) * 3;
                decode([rgb[i], rgb[i + 1], rgb[i + 2]])
            })
            .collect();
        theirs = bytes(&f);
    }
    println!(
        "{:<26} {:>8} {:>8}  (master clocks between the two latches, rounded to a dot)",
        "snippet", "ours", "bsnes"
    );
    for (i, n) in names.iter().enumerate() {
        let a = mine.get(i * 8..i * 8 + 8).map(elapsed);
        let b = theirs.get(i * 8..i * 8 + 8).map(elapsed);
        let flag = if a == b { "" } else { "  <--" };
        println!(
            "{n:<26} {:>8} {:>8}{flag}",
            a.map_or("?".into(), |v| v.to_string()),
            b.map_or("?".into(), |v| v.to_string())
        );
        if std::env::var_os("RAW").is_some() {
            println!(
                "    ours {:02x?}  bsnes {:02x?}",
                mine.get(i * 8..i * 8 + 8),
                theirs.get(i * 8..i * 8 + 8)
            );
        }
    }
}
