//! Our picture against bsnes (through libretro, a black box): per-frame hashes, first divergent frame, and the mean per-channel
//! difference of the differing frames. `RC_LIBRETRO_CORES`, `RC_FIRMWARE_DIR`, `RC_ROMS_DIR` must be set; skipped otherwise.
//! `ORACLE_ROMS=a.sfc;b.sfc` (under `$RC_ROMS_DIR/snes`, or absolute), `ORACLE_FRAMES`, `ORACLE_INPUT`, `ORACLE_DUMP=dir`.

use refharness::core::{Options, run};
use refharness::{InputScript, video_hash};
use std::path::PathBuf;

/// The libretro core's own video defaults darken every channel value below 16 (gamma); the hardware's output is the plain 5-bit
/// colour, so the reference is asked for that (found with `examples/brightness.rs`).
fn neutral_video() -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = [
        "bsnes_video_gamma",
        "bsnes_video_luminance",
        "bsnes_video_saturation",
    ]
    .iter()
    .map(|k| (k.to_string(), "100".to_string()))
    .collect();
    // it also averages neighbouring hi-res columns, as a television would
    o.push(("bsnes_blur_emulation".to_string(), "OFF".to_string()));
    if let Ok(e) = std::env::var("ORACLE_ENTROPY") {
        o.push(("bsnes_entropy".to_string(), e));
    }
    o
}

fn pad(m: u16) -> u16 {
    // RetroPad bits: 0 B, 1 Y, 2 Select, 3 Start, 4 Up, 5 Down, 6 Left, 7 Right, 8 A, 9 X, 10 L, 11 R
    // SNES register bits (MSB first): B Y Select Start Up Down Left Right A X L R
    let mut v = 0u16;
    for i in 0..12 {
        if m >> i & 1 != 0 {
            v |= 1 << (15 - i);
        }
    }
    v
}

fn ours(rom: &[u8], frames: usize, script: &InputScript) -> Vec<(String, Vec<u8>, (usize, usize))> {
    let sfc = sfc::Sfc::parse(rom).unwrap();
    let mut s = snes::Snes::from_sfc(&sfc);
    if s.needs_dsp_firmware() {
        let dir = PathBuf::from(std::env::var_os("RC_FIRMWARE_DIR").unwrap());
        s.set_dsp_firmware(&std::fs::read(dir.join("dsp1b.rom")).unwrap())
            .unwrap();
    }
    let mut out = Vec::new();
    for f in 1..=frames as u64 {
        s.set_pad(0, pad(script.mask_at(f)));
        s.run_frame();
        let (w, h) = (s.sys.ppu.frame_width(), s.sys.ppu.frame_height);
        let rgb = s.render_rgb();
        out.push((video_hash(&rgb, w, h), rgb, (w, h)));
    }
    out
}

fn ppm(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut v = format!("P6\n{w} {h}\n255\n").into_bytes();
    v.extend_from_slice(rgb);
    v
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
    let sys = PathBuf::from(sys);
    let core = PathBuf::from(cores).join("bsnes_libretro.dll");
    let dir = PathBuf::from(roms).join("snes");
    let frames: usize = std::env::var("ORACLE_FRAMES")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(300);
    let Ok(names) = std::env::var("ORACLE_ROMS") else {
        eprintln!("ORACLE_ROMS unset: skipped");
        return;
    };
    for n in names.split(';') {
        let script = match std::env::var("ORACLE_INPUT") {
            Ok(p) => InputScript::parse(&std::fs::read_to_string(p).unwrap()).unwrap(),
            Err(_) => InputScript::default(),
        };
        let path = if std::path::Path::new(n).is_absolute() {
            PathBuf::from(n)
        } else {
            dir.join(n)
        };
        let theirs = run(&Options {
            core: core.to_str().unwrap().into(),
            rom: path.to_str().unwrap().into(),
            frames: frames as u64,
            system_dir: sys.to_str().unwrap().into(),
            script: script.clone(),
            options: neutral_video(),
            keep: vec![],
            keep_all: std::env::var_os("ORACLE_DUMP").is_some(),
            probe: None,
        })
        .unwrap();
        let rom = std::fs::read(&path).unwrap();
        let mine = ours(&rom, frames, &script);
        let mut best = (0usize, 0i32, vec![]);
        let forced: Option<i32> = std::env::var("ORACLE_SHIFT")
            .ok()
            .and_then(|v| v.parse().ok());
        for shift in forced.map_or(-8i32..=8, |f| f..=f) {
            let mut matched = 0;
            let mut differing = vec![];
            for (i, t) in theirs.frames.iter().enumerate() {
                let j = i as i32 + shift;
                if j < 0 || j as usize >= mine.len() {
                    continue;
                }
                if mine[j as usize].0 == t.video {
                    matched += 1;
                } else {
                    differing.push(i + 1);
                }
            }
            if matched > best.0 || best.2.is_empty() && matched == best.0 {
                best = (matched, shift, differing);
            }
        }
        println!(
            "{n}: {}/{} frames equal (shift {}), first divergence {:?}, last {:?}, differing {:?}",
            best.0,
            frames,
            best.1,
            best.2.first(),
            best.2.last(),
            &best.2[..best.2.len().min(12)]
        );
        if std::env::var_os("ORACLE_DUMP").is_some() {
            for &i in best.2.iter().take(6) {
                let j = (i as i32 - 1 + best.1) as usize;
                if let Some(t) = theirs.frames[i - 1].rgb.as_ref() {
                    let m = &mine[j].1;
                    let n = m.len().min(t.len());
                    let bad = (0..n).filter(|&k| m[k] != t[k]).count();
                    let max = (0..n)
                        .map(|k| (m[k] as i32 - t[k] as i32).abs())
                        .max()
                        .unwrap_or(0);
                    println!(
                        "  frame {i}: {bad} differing channel bytes of {n}, max {max}, sizes {:?} vs {:?}",
                        mine[j].2,
                        (theirs.frames[i - 1].width, theirs.frames[i - 1].height)
                    );
                }
            }
        }
        let at = std::env::var("ORACLE_AT")
            .ok()
            .and_then(|v| v.parse::<usize>().ok());
        if let (Some(d), Some(&first)) = (
            std::env::var_os("ORACLE_DUMP"),
            at.as_ref().or(best.2.first()),
        ) {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let j = (first as i32 - 1 + best.1).max(0) as usize;
            let d = PathBuf::from(d);
            std::fs::write(
                d.join(format!("{stem}_ours.ppm")),
                ppm(&mine[j].1, mine[j].2.0, mine[j].2.1),
            )
            .unwrap();
            if let Some(t) = theirs.frames[first - 1].rgb.as_ref() {
                let f = &theirs.frames[first - 1];
                let image = ppm(t, f.width, f.height);
                std::fs::write(d.join(format!("{stem}_theirs.ppm")), image).unwrap();
            }
        }
    }
}
