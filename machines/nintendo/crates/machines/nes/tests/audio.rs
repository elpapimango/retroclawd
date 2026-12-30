//! Our sound against Mesen's (libretro, a black box) for the same cartridge: bit-exact hashes cannot match (the two cores
//! resample and filter differently), so the comparison is on what a listener hears: the level (RMS) and the pitch (zero-crossings per second of the left channel) in windows of 30 frames.
//! Needs `RC_LIBRETRO_CORES`, `RC_FIRMWARE_DIR`, `RC_ROMS_DIR`; skipped otherwise. `AUDIO_ROMS=a.nes;b.nes`, `AUDIO_FRAMES`;
//! `AUDIO_WINDOW=<frames>` lists every window of that many frames.

use refharness::InputScript;
use refharness::core::{Options, run};
use std::path::PathBuf;

const RATE: f64 = nes::SAMPLE_RATE as f64;

/// Pearson correlation of two equally long series (NaN when one is constant).
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len()) as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    sab / (saa * sbb).sqrt()
}

/// (rms, crossings per second) of the left channel of interleaved stereo `pcm` at `rate` Hz.
fn metrics(pcm: &[i16], rate: f64) -> (f64, f64) {
    let left: Vec<f64> = pcm.iter().step_by(2).map(|&s| f64::from(s)).collect();
    if left.len() < 2 {
        return (0.0, 0.0);
    }
    let mean = left.iter().sum::<f64>() / left.len() as f64;
    let left: Vec<f64> = left.iter().map(|s| s - mean).collect();
    let rms = (left.iter().map(|s| s * s).sum::<f64>() / left.len() as f64).sqrt();
    let crossings = left
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    (rms, crossings as f64 / (left.len() as f64 / rate))
}

#[test]
fn nes_sound_against_the_reference() {
    let (Some(cores), Some(sys), Some(roms)) = (
        std::env::var_os("RC_LIBRETRO_CORES"),
        std::env::var_os("RC_FIRMWARE_DIR"),
        std::env::var_os("RC_ROMS_DIR"),
    ) else {
        eprintln!("RC_LIBRETRO_CORES, RC_FIRMWARE_DIR or RC_ROMS_DIR unset: skipped");
        return;
    };
    let Ok(names) = std::env::var("AUDIO_ROMS") else {
        eprintln!("AUDIO_ROMS unset: skipped");
        return;
    };
    let frames: u64 = std::env::var("AUDIO_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let core = PathBuf::from(cores).join("mesen_libretro.dll");
    let dir = PathBuf::from(roms).join("nes");
    for n in names.split(';') {
        let path = if std::path::Path::new(n).is_absolute() {
            PathBuf::from(n)
        } else {
            dir.join(n)
        };
        let theirs = run(&Options {
            core: core.to_str().unwrap().into(),
            rom: path.to_str().unwrap().into(),
            frames,
            system_dir: PathBuf::from(&sys).to_str().unwrap().into(),
            script: InputScript::default(),
            options: vec![],
            keep: vec![],
            keep_all: true,
            probe: None,
        })
        .unwrap();
        let rom = std::fs::read(&path).unwrap();
        let mut ours = nes::Nes::from_ines(&rom).unwrap();
        let mut mine: Vec<Vec<i16>> = Vec::new();
        for _ in 0..frames {
            ours.run_frame();
            mine.push(ours.take_audio());
        }
        let listed = std::env::var("AUDIO_WINDOW")
            .ok()
            .and_then(|v| v.parse().ok());
        let window: usize = listed.unwrap_or(30);
        let (mut env_t, mut env_m) = (Vec::new(), Vec::new());
        for w in (60..frames as usize).step_by(window) {
            let end = (w + window).min(frames as usize);
            let t: Vec<i16> = theirs.frames[w..end]
                .iter()
                .flat_map(|f| f.audio_pcm.clone().unwrap_or_default())
                .collect();
            let m: Vec<i16> = mine[w..end].iter().flatten().copied().collect();
            let (t, m) = (metrics(&t, theirs.sample_rate), metrics(&m, RATE));
            if listed.is_some() {
                println!(
                    "frame {w}: level {:.0} / {:.0}, crossings {:.0} / {:.0} a second",
                    m.0, t.0, m.1, t.1
                );
            }
            env_t.push(t.0);
            env_m.push(m.0);
        }
        let all_t: Vec<i16> = theirs.frames[60..]
            .iter()
            .flat_map(|f| f.audio_pcm.clone().unwrap_or_default())
            .collect();
        let all_m: Vec<i16> = mine[60..].iter().flatten().copied().collect();
        let ((tr, tc), (mr, mc)) = (metrics(&all_t, theirs.sample_rate), metrics(&all_m, RATE));
        println!(
            "{n}: level ours/theirs {:.3}, zero-crossing rate ours/theirs {:.3}, correlation of the {window}-frame level envelopes {:.3}",
            if tr > 0.0 { mr / tr } else { f64::NAN },
            if tc > 0.0 { mc / tc } else { f64::NAN },
            correlation(&env_t, &env_m)
        );
    }
}
