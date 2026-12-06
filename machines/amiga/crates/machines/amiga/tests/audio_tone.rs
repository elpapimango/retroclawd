//! A square tone on channel 0 (probe p31_tone200: period 200, volume 64, 64 samples a cycle, LED filter off) against the reference core's capture
//! (fact Y11: RMS 15959.2 on the left, silence on the right, fundamental 275.6 Hz by the autocorrelation rule of scenarios/audio_features.py).
//! Needs `KS` (a Kickstart 1.3 image) and the program built by `scenarios/run_probe.py` (target/amiga/p31_tone200.payload.bin); skipped without them.
use amiga::{Amiga, Config};
use std::path::Path;

const REFERENCE_RMS: f64 = 15959.2;
const REFERENCE_HZ: f64 = 275.6;

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

/// The lag of the first autocorrelation peak that reaches 90 % of the highest one (scenarios/audio_features.py `fundamental`).
fn fundamental(x: &[f64], rate: f64) -> f64 {
    let x = &x[..8192];
    let m = x.iter().sum::<f64>() / x.len() as f64;
    let x: Vec<f64> = x.iter().map(|v| v - m).collect();
    let (lo, hi) = ((rate / 20000.0) as usize, (rate / 20.0) as usize);
    let ac: Vec<f64> = (lo..hi.min(x.len() / 2))
        .map(|k| (0..x.len() - k).map(|i| x[i] * x[i + k]).sum())
        .collect();
    let top = ac.iter().cloned().fold(f64::MIN, f64::max);
    for i in 1..ac.len() - 1 {
        if ac[i] >= 0.9 * top && ac[i] >= ac[i - 1] && ac[i] >= ac[i + 1] {
            return rate / (lo + i) as f64;
        }
    }
    0.0
}

#[test]
fn a_square_tone_has_the_reference_level_and_pitch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/amiga");
    let (Ok(ks), Ok(code)) = (
        std::env::var("KS"),
        std::fs::read(root.join("p31_tone200.payload.bin")),
    ) else {
        eprintln!("skipped: no KS or probe program");
        return;
    };
    let mut m = Amiga::new(Config::a500(std::fs::read(ks).unwrap())).unwrap();
    while m.frames() < 250 {
        m.run_frame();
    }
    m.drain_audio();
    m.inject_program(0x30000, &code, 0x7_F000);
    let mut pcm = Vec::new();
    while m.frames() < 400 {
        m.run_frame();
        pcm.extend(m.drain_audio());
    }
    // the last 1.5 s: 66150 stereo frames
    let n = 66_150;
    let tail = &pcm[pcm.len() - 2 * n..];
    let left: Vec<f64> = tail.iter().step_by(2).map(|v| f64::from(*v)).collect();
    let right: Vec<f64> = tail
        .iter()
        .skip(1)
        .step_by(2)
        .map(|v| f64::from(*v))
        .collect();
    assert!(rms(&right) < 1.0, "channel 0 is the left output");
    let level = rms(&left);
    assert!(
        (level / REFERENCE_RMS - 1.0).abs() < 0.02,
        "rms {level} against {REFERENCE_RMS}"
    );
    let hz = fundamental(&left, 44100.0);
    assert!(
        (hz / REFERENCE_HZ - 1.0).abs() < 0.01,
        "{hz} Hz against {REFERENCE_HZ}"
    );
}
