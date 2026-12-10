//! Our picture against the reference emulator's (Mesen through libretro, a black box) for the same ROM and input script:
//! per-frame hashes of the RGB picture, first divergent frame reported. `RC_LIBRETRO_CORES` (the folder with
//! `mesen_libretro.dll`), `RC_FIRMWARE_DIR` and `RC_ROMS_DIR` must be set; skipped otherwise.
//! `ORACLE_ROMS=a.nes,b.nes` (names under `$RC_ROMS_DIR/nes`) and `ORACLE_FRAMES` choose what runs.

use refharness::core::{Options, run};
use refharness::{InputScript, video_hash};
use std::path::PathBuf;

pub struct Compared {
    pub matched: usize,
    pub frames: usize,
    pub first_divergence: Option<usize>,
    pub shift: i32,
}

pub fn ours(rom: &[u8], frames: usize, script: &InputScript) -> Vec<String> {
    let mut nes = nes::Nes::from_ines(rom).unwrap();
    let mut out = Vec::new();
    for f in 1..=frames as u64 {
        let m = script.mask_at(f);
        nes.set_pad(0, ((m >> 0 & 1) as u8) * nes::button::B  // RetroPad b -> NES B
            | ((m >> 8 & 1) as u8) * nes::button::A            // RetroPad a -> NES A
            | ((m >> 2 & 1) as u8) * nes::button::SELECT
            | ((m >> 3 & 1) as u8) * nes::button::START
            | ((m >> 4 & 1) as u8) * nes::button::UP
            | ((m >> 5 & 1) as u8) * nes::button::DOWN
            | ((m >> 6 & 1) as u8) * nes::button::LEFT
            | ((m >> 7 & 1) as u8) * nes::button::RIGHT);
        nes.run_frame();
        let rgb: Vec<u8> = nes.frame_argb().iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        out.push(video_hash(&rgb, nes::WIDTH, nes::HEIGHT));
    }
    out
}

pub fn compare(core: &str, sys: &str, rom_path: &str, frames: usize, script: InputScript) -> Compared {
    let theirs = run(&Options {
        core: core.into(),
        rom: rom_path.into(),
        frames: frames as u64,
        system_dir: sys.into(),
        script: script.clone(),
        options: vec![],
        keep: vec![],
        keep_all: false,
        probe: None,
    })
    .unwrap();
    let rom = std::fs::read(rom_path).unwrap();
    let mine = ours(&rom, frames, &script);
    // The two frame boundaries need not coincide: take the shift (ours = theirs + shift) with the most equal frames.
    let mut best = Compared { matched: 0, frames, first_divergence: Some(0), shift: 0 };
    for shift in -3i32..=3 {
        let mut matched = 0;
        let mut first = None;
        for (i, t) in theirs.frames.iter().enumerate() {
            let j = i as i32 + shift;
            if j < 0 || j as usize >= mine.len() {
                continue;
            }
            if mine[j as usize] == t.video {
                matched += 1;
            } else if first.is_none() {
                first = Some(i + 1);
            }
        }
        if matched > best.matched {
            best = Compared { matched, frames, first_divergence: first, shift };
        }
    }
    best
}

#[test]
fn pictures_against_the_reference() {
    let (Some(cores), Some(sys), Some(roms)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
        std::env::var_os("RC_ROMS_DIR"),
    ) else {
        eprintln!("RC_LIBRETRO_CORES, RC_FIRMWARE_DIR or RC_ROMS_DIR unset: skipped");
        return;
    };
    let core = PathBuf::from(cores).join("mesen_libretro.dll");
    let dir = PathBuf::from(roms).join("nes");
    let frames: usize = std::env::var("ORACLE_FRAMES").ok().and_then(|f| f.parse().ok()).unwrap_or(300);
    let names: Vec<String> = std::env::var("ORACLE_ROMS")
        .map(|v| v.split(',').map(str::to_string).collect())
        .unwrap_or_else(|_| vec!["instr_test-v5__rom_singles__01-basics.nes".into(), "other__nestest.nes".into()]);
    for n in names {
        let c = compare(core.to_str().unwrap(), sys.to_str().unwrap(), dir.join(&n).to_str().unwrap(), frames, InputScript::default());
        println!("{n}: {}/{} frames equal (shift {}), first divergence {:?}", c.matched, c.frames, c.shift, c.first_divergence);
    }
}
