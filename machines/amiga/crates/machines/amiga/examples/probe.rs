//! Runs the machine headless: env `KS` (Kickstart path), `FRAMES` (default 120), `RAMOUT` (file for the chip RAM), `FAST`/`SLOW` (KiB).
use amiga::{Amiga, Config};

fn main() {
    let ks = std::env::var("KS").expect("KS=path to a Kickstart image");
    let frames: u64 = std::env::var("FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let mut cfg = Config::a500(std::fs::read(&ks).expect("read KS"));
    if let Ok(v) = std::env::var("FAST") {
        cfg.fast_kib = v.parse().expect("FAST in KiB");
    }
    if let Ok(v) = std::env::var("SLOW") {
        cfg.slow_kib = v.parse().expect("SLOW in KiB");
    }
    let mut m = Amiga::new(cfg).unwrap_or_else(|e| panic!("{e}"));
    if std::env::var("LAX").is_ok() {
        m.set_lax();
    }
    while m.frames() < frames && m.stopped().is_none() {
        m.run_frame();
    }
    if let Some(report) = m.take_stop_report() {
        println!("{report}");
    } else {
        println!("ran {} frames, pc ${:06X}", m.frames(), m.pc());
    }
    if let Some(log) = m.lax_log() {
        for ((reg, w), (n, last)) in log {
            println!("{} ${reg:03X} x{n} last ${last:04X}", if *w { "W" } else { "R" });
        }
    }
    if let Ok(path) = std::env::var("RAMOUT") {
        std::fs::write(path, m.chip_ram()).expect("write RAMOUT");
    }
}
