//! The SA-1 against bsnes: a small cartridge built here runs the arithmetic unit, the variable length reader, DMA, the
//! bitmap view and character conversion, and shows the results as tile data. The pictures must be equal. Needs
//! `RC_LIBRETRO_CORES` and `RC_FIRMWARE_DIR`; skipped otherwise.

use refharness::core::{Options, run};
use refharness::{InputScript, video_hash};
use std::path::PathBuf;

/// Machine code written at a ROM offset.
struct Code<'a> {
    rom: &'a mut [u8],
    at: usize,
}

impl Code<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.rom[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }
    /// `LDA #v; STA addr`
    fn set(&mut self, addr: u16, v: u8) {
        self.put(&[0xA9, v, 0x8D, addr as u8, (addr >> 8) as u8]);
    }
    /// `LDA from; STA to`
    fn copy(&mut self, from: u16, to: u16) {
        self.put(&[
            0xAD,
            from as u8,
            (from >> 8) as u8,
            0x8D,
            to as u8,
            (to >> 8) as u8,
        ]);
    }
    /// `LDA #v; STA long`
    fn set_long(&mut self, addr: u32, v: u8) {
        self.put(&[
            0xA9,
            v,
            0x8F,
            addr as u8,
            (addr >> 8) as u8,
            (addr >> 16) as u8,
        ]);
    }
    fn copy_long(&mut self, from: u32, to: u16) {
        self.put(&[
            0xAF,
            from as u8,
            (from >> 8) as u8,
            (from >> 16) as u8,
            0x8D,
            to as u8,
            (to >> 8) as u8,
        ]);
    }
}

fn cartridge() -> Vec<u8> {
    let mut rom = vec![0u8; 0x10000];
    for i in 0..64 {
        rom[0x2000 + i] = (i as u8).wrapping_mul(37) ^ 0x5C;
        rom[0xA000 + i] = (i as u8).wrapping_mul(11) ^ 0xC3;
    }

    // the SA-1's program at $9000
    let mut c = Code {
        rom: &mut rom,
        at: 0x1000,
    };
    c.set(0x222A, 0xFF);
    c.set(0x2227, 0x80);
    let math = |c: &mut Code, mode: u8, a: u16, b: u16, to: u16, n: u16| {
        c.set(0x2250, mode);
        c.set(0x2251, a as u8);
        c.set(0x2252, (a >> 8) as u8);
        c.set(0x2253, b as u8);
        c.set(0x2254, (b >> 8) as u8);
        c.put(&[0xEA; 6]);
        for i in 0..n {
            c.copy(0x2306 + i, to + i);
        }
    };
    math(&mut c, 0, 0x1234, 0xFF85, 0x3000, 4);
    math(&mut c, 1, 0xFB2E, 0x0007, 0x3004, 4);
    math(&mut c, 1, 0x1234, 0x0000, 0x3008, 4);
    c.set(0x2250, 2);
    for _ in 0..3 {
        math(&mut c, 2, 0x7FFF, 0x7FFF, 0x300C, 6);
    }
    // variable length bits
    c.set(0x2258, 0x05);
    c.set(0x2259, 0x00);
    c.set(0x225A, 0xA0);
    c.set(0x225B, 0x00);
    for i in 0..4 {
        c.copy(0x230C, 0x3020 + i * 2);
        c.copy(0x230D, 0x3021 + i * 2);
        c.set(0x2258, 0x05);
    }
    // DMA from the ROM to I-RAM $040
    c.set(0x2230, 0x80);
    c.set(0x2232, 0x00);
    c.set(0x2233, 0x20);
    c.set(0x2234, 0xC0);
    c.set(0x2238, 0x10);
    c.set(0x2239, 0x00);
    c.set(0x2235, 0x40);
    c.set(0x2236, 0x00);
    c.put(&[0xEA; 32]);
    c.set(0x2230, 0x00);
    // the bitmap view, 4 and 2 bits a pixel
    for i in 0..4 {
        c.set_long(0x60_0000 + i, 0x21 + i as u8 * 3);
    }
    c.copy_long(0x40_0000, 0x3050);
    c.copy_long(0x40_0001, 0x3051);
    c.set(0x223F, 0x80);
    for i in 0..4 {
        c.set_long(0x60_0010 + i, i as u8 + 1);
    }
    c.copy_long(0x40_0004, 0x3052);
    c.set(0x2225, 0x01);
    c.set(0x6000, 0x5A);
    c.copy_long(0x40_2000, 0x3053);
    // character conversion 2: two rows of pixels from the register file to I-RAM $080
    c.set(0x2231, 0x01);
    c.set(0x2230, 0xA0);
    c.set(0x2235, 0x80);
    c.set(0x2236, 0x00);
    for i in 0..16u16 {
        c.set(0x2240 + i, (i * 7 + 3) as u8 & 0x0F);
    }
    c.set(0x2230, 0x00);
    // character conversion 1 is ready, then tell the SNES
    c.set(0x2230, 0xB0);
    c.set(0x2209, 0x01);
    c.put(&[0xDB]);

    // the SNES program at $8000
    let mut c = Code {
        rom: &mut rom,
        at: 0,
    };
    c.put(&[0x78]);
    c.set(0x2100, 0x8F);
    // clear the video RAM with a fixed source DMA
    c.set(0x2115, 0x80);
    c.set(0x2116, 0);
    c.set(0x2117, 0);
    c.set(0x4300, 0x09);
    c.set(0x4301, 0x18);
    c.set(0x4302, 0x00);
    c.set(0x4303, 0xF0);
    c.set(0x4304, 0x00);
    c.set(0x4305, 0x00);
    c.set(0x4306, 0x00);
    c.set(0x420B, 0x01);
    c.set(0x2229, 0xFF);
    c.set(0x2226, 0x80);
    // a pattern in the battery RAM for the conversion
    c.put(&[
        0xA2, 0x00, 0x8A, 0x49, 0x5A, 0x9F, 0, 0, 0x40, 0xE8, 0xD0, 0xF6,
    ]);
    c.set(0x2203, 0x00);
    c.set(0x2204, 0x90);
    c.set(0x2200, 0x00);
    // wait for the message
    c.put(&[0xAD, 0x00, 0x23, 0x29, 0x0F, 0xC9, 0x01, 0xD0, 0xF7]);
    // results to tile data at word $1000
    c.set(0x2116, 0x00);
    c.set(0x2117, 0x10);
    c.put(&[
        0xA2, 0x00, 0xBD, 0x00, 0x30, 0x8D, 0x18, 0x21, 0xBD, 0x01, 0x30, 0x8D, 0x19, 0x21, 0xE8,
        0xE8, 0xD0, 0xF0,
    ]);
    // converted tiles after them
    c.set(0x2231, 0x05);
    c.set(0x2232, 0x00);
    c.set(0x2233, 0x00);
    c.set(0x2234, 0x40);
    c.set(0x2235, 0x00);
    c.set(0x2236, 0x05);
    c.set(0x4300, 0x01);
    c.set(0x4302, 0x00);
    c.set(0x4303, 0x00);
    c.set(0x4304, 0x40);
    c.set(0x4305, 0x80);
    c.set(0x4306, 0x00);
    c.set(0x420B, 0x01);
    c.set(0x2231, 0x80);
    // tile map: the first 64 tiles
    c.set(0x2116, 0x00);
    c.set(0x2117, 0x00);
    c.put(&[
        0xA2, 0x00, 0x8E, 0x18, 0x21, 0x9C, 0x19, 0x21, 0xE8, 0xE0, 0x40, 0xD0, 0xF5,
    ]);
    c.set(0x2105, 0x00);
    c.set(0x2107, 0x00);
    c.set(0x210B, 0x01);
    c.set(0x2121, 0x00);
    for color in [0x0000u16, 0x001F, 0x03E0, 0x7FFF] {
        c.set(0x2122, color as u8);
        c.set(0x2122, (color >> 8) as u8);
    }
    c.set(0x212C, 0x01);
    c.set(0x2100, 0x0F);
    c.put(&[0x80, 0xFE]);

    rom[0x7FC0..0x7FD5].copy_from_slice(b"SA1 CHECK            ");
    rom[0x7FD5..0x7FDC].copy_from_slice(&[0x23, 0x35, 0x06, 0x03, 0x01, 0x00, 0x00]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    let mut sfc = sfc::Sfc::parse(&rom).unwrap();
    sfc.fix_checksum();
    sfc.rom
}

#[test]
fn the_sa1_gives_the_references_results() {
    let (Some(cores), Some(sys)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
    ) else {
        eprintln!("RC_LIBRETRO_CORES or RC_FIRMWARE_DIR unset: skipped");
        return;
    };
    let rom = cartridge();
    let path = std::env::temp_dir().join("retroclawd-sa1-check.sfc");
    std::fs::write(&path, &rom).unwrap();
    let frames = 30;
    let theirs = run(&Options {
        core: PathBuf::from(cores)
            .join("bsnes_libretro.dll")
            .to_str()
            .unwrap()
            .into(),
        rom: path.to_str().unwrap().into(),
        frames,
        system_dir: PathBuf::from(sys).to_str().unwrap().into(),
        script: InputScript::default(),
        options: [
            "bsnes_video_gamma",
            "bsnes_video_luminance",
            "bsnes_video_saturation",
        ]
        .iter()
        .map(|k| (k.to_string(), "100".to_string()))
        .collect(),
        keep: vec![],
        keep_all: true,
        probe: None,
    })
    .unwrap();
    let mut s = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        s.run_frame();
    }
    let ours = s.render_rgb();
    let last = theirs.frames.last().unwrap();
    let their_rgb = last.rgb.as_ref().unwrap();
    if video_hash(&ours, 256, ours.len() / 768) != last.video {
        let rows: Vec<(usize, usize)> = (0..ours.len().min(their_rgb.len()))
            .step_by(3)
            .filter(|&i| ours[i..i + 3] != their_rgb[i..i + 3])
            .map(|i| (i / 3 % 256, i / 768))
            .collect();
        panic!(
            "the pictures differ in {} pixels, first {:?}",
            rows.len(),
            &rows[..rows.len().min(20)]
        );
    }
}
