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
    pub differing: Vec<usize>,
}

pub fn ours(rom: &[u8], frames: usize, script: &InputScript) -> Vec<String> {
    let mut nes = nes::Nes::from_ines(rom).unwrap();
    let mut out = Vec::new();
    for f in 1..=frames as u64 {
        let m = script.mask_at(f);
        nes.set_pad(
            0,
            (((m & 1) as u8) * nes::button::B)
                | (((m >> 8 & 1) as u8) * nes::button::A)
                | (((m >> 2 & 1) as u8) * nes::button::SELECT)
                | (((m >> 3 & 1) as u8) * nes::button::START)
                | (((m >> 4 & 1) as u8) * nes::button::UP)
                | (((m >> 5 & 1) as u8) * nes::button::DOWN)
                | (((m >> 6 & 1) as u8) * nes::button::LEFT)
                | (((m >> 7 & 1) as u8) * nes::button::RIGHT),
        );
        nes.run_frame();
        let rgb: Vec<u8> = nes
            .frame_argb()
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        out.push(video_hash(&rgb, nes::WIDTH, nes::HEIGHT));
    }
    out
}

pub fn compare(
    core: &str,
    sys: &str,
    rom_path: &str,
    frames: usize,
    script: InputScript,
) -> Compared {
    let theirs = run(&Options {
        core: core.into(),
        rom: rom_path.into(),
        frames: frames as u64,
        system_dir: sys.into(),
        script: script.clone(),
        options: vec![],
        keep: vec![],
        keep_all: std::env::var_os("ORACLE_DUMP").is_some(),
        probe: None,
    })
    .unwrap();
    let rom = std::fs::read(rom_path).unwrap();
    let mine = ours(&rom, frames, &script);
    // The two frame boundaries need not coincide: take the shift (ours = theirs + shift) with the most equal frames.
    let mut best = Compared {
        matched: 0,
        frames,
        first_divergence: Some(0),
        shift: 0,
        differing: vec![],
    };
    for shift in -3i32..=3 {
        let mut matched = 0;
        let mut first = None;
        let mut differing = Vec::new();
        for (i, t) in theirs.frames.iter().enumerate() {
            let j = i as i32 + shift;
            if j < 0 || j as usize >= mine.len() {
                continue;
            }
            if mine[j as usize] == t.video {
                matched += 1;
            } else {
                differing.push(i + 1);
                if first.is_none() {
                    first = Some(i + 1);
                }
            }
        }
        if matched > best.matched {
            best = Compared {
                matched,
                frames,
                first_divergence: first,
                shift,
                differing,
            };
        }
    }
    if let (Some(dir), Some(first)) = (std::env::var_os("ORACLE_DUMP"), best.first_divergence) {
        let ppm = |rgb: &[u8]| {
            let mut v = format!("P6\n{} {}\n255\n", nes::WIDTH, nes::HEIGHT).into_bytes();
            v.extend_from_slice(rgb);
            v
        };
        let stem = std::path::Path::new(rom_path)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut nes = nes::Nes::from_ines(&rom).unwrap();
        let j = (first as i32 - 1 + best.shift).max(0) as usize;
        for f in 0..=j {
            nes.set_pad(0, 0);
            let _ = f;
            nes.run_frame();
        }
        let rgb: Vec<u8> = nes
            .frame_argb()
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        let d = std::path::PathBuf::from(dir);
        std::fs::write(d.join(format!("{stem}_ours.ppm")), ppm(&rgb)).unwrap();
        if let Some(t) = theirs.frames[first - 1].rgb.as_ref() {
            std::fs::write(d.join(format!("{stem}_theirs.ppm")), ppm(t)).unwrap();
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
    let frames: usize = std::env::var("ORACLE_FRAMES")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(300);
    let names: Vec<String> = std::env::var("ORACLE_ROMS")
        .map(|v| v.split(';').map(str::to_string).collect())
        .unwrap_or_else(|_| {
            vec![
                "instr_test-v5__rom_singles__01-basics.nes".into(),
                "other__nestest.nes".into(),
            ]
        });
    for n in names {
        let script = match std::env::var("ORACLE_INPUT") {
            Ok(p) => InputScript::parse(&std::fs::read_to_string(p).unwrap()).unwrap(),
            Err(_) => InputScript::default(),
        };
        let path = if std::path::Path::new(&n).is_absolute() {
            PathBuf::from(&n)
        } else {
            dir.join(&n)
        };
        let c = compare(
            core.to_str().unwrap(),
            sys.to_str().unwrap(),
            path.to_str().unwrap(),
            frames,
            script,
        );
        println!(
            "{n}: {}/{} frames equal (shift {}), first divergence {:?}, differing frames {:?}",
            c.matched,
            c.frames,
            c.shift,
            c.first_divergence,
            &c.differing[..c.differing.len().min(12)]
        );
    }
}

/// Which power-on PPU position (scanline 0-261, dot 0-340) makes our frames equal the reference's? Dev tool:
/// `cargo test --release -p nes --test oracle align_search -- --ignored --nocapture`.
#[test]
#[ignore]
fn align_search() {
    let (Some(cores), Some(sys), Some(roms)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
        std::env::var_os("RC_ROMS_DIR"),
    ) else {
        return;
    };
    let core = PathBuf::from(cores).join("mesen_libretro.dll");
    let dir = PathBuf::from(roms).join("nes");
    let names = [
        "instr_test-v5__rom_singles__01-basics.nes",
        "other__nestest.nes",
        "instr_test-v5__rom_singles__04-zero_page.nes",
        "apu_test__rom_singles__1-len_ctr.nes",
    ];
    let frames = 200;
    let theirs: Vec<Vec<String>> = names
        .iter()
        .map(|n| {
            run(&Options {
                core: core.to_str().unwrap().into(),
                rom: dir.join(n).to_str().unwrap().into(),
                frames,
                system_dir: sys.to_str().unwrap().into(),
                script: InputScript::default(),
                options: vec![],
                keep: vec![],
                keep_all: false,
                probe: None,
            })
            .unwrap()
            .frames
            .iter()
            .map(|f| f.video.clone())
            .collect()
        })
        .collect();
    let roms: Vec<Vec<u8>> = names
        .iter()
        .map(|n| std::fs::read(dir.join(n)).unwrap())
        .collect();
    let mut results = Vec::new();
    for (sl, dot) in (0..341).step_by(6).map(|d| (261u16, d)) {
        unsafe { std::env::set_var("NES_PPU_START", format!("{sl},{dot}")) };
        let mut total = 0;
        for (r, t) in roms.iter().zip(&theirs) {
            let m = ours(r, frames as usize, &InputScript::default());
            total += m.iter().zip(t).filter(|(a, b)| a == b).count();
        }
        results.push((total, sl, dot));
    }
    results.sort();
    results.reverse();
    for (t, sl, dot) in results.iter().take(12) {
        println!(
            "start ({sl},{dot}): {t}/{} frames equal",
            frames as usize * names.len()
        );
    }
}
