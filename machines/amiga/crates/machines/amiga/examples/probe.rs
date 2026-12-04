//! Runs the machine headless: env `KS` (Kickstart path), `FRAMES` (default 120), `RAMOUT` (file for the chip RAM), `FAST`/`SLOW` (KiB).
use amiga::{Amiga, Config};

fn main() {
    let ks = std::env::var("KS").expect("KS=path to a Kickstart image");
    let frames: u64 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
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
    if let Ok(v) = std::env::var("TRACE_FROM") {
        let from: u64 = v.parse().unwrap();
        while m.frames() < from && m.stopped().is_none() {
            m.run_frame();
        }
        m.set_trace_cia();
    }
    while m.frames() < frames && m.stopped().is_none() {
        m.run_frame();
    }
    if let Some(report) = m.take_stop_report() {
        println!("{report}");
    } else {
        println!("ran {} frames, pc ${:06X}", m.frames(), m.pc());
    }
    println!("{}", m.debug_state());
    println!("{}", m.cia_dump());
    if std::env::var("PCHIST").is_ok() {
        let mut h = std::collections::BTreeMap::new();
        for _ in 0..20000 {
            *h.entry(m.pc()).or_insert(0u32) += 1;
            m.step();
        }
        for (pc, n) in h {
            println!("pc ${pc:06X} x{n}");
        }
    }
    if let Some(log) = m.lax_log() {
        for (what, n) in log {
            println!("x{n} {what}");
        }
    }
    if let Ok(path) = std::env::var("RASTEROUT") {
        let mut out = format!(
            "P6
{} {}
255
",
            amiga::custom::RASTER_W,
            amiga::custom::RASTER_H
        )
        .into_bytes();
        for p in m.raster() {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(path, out).expect("write RASTEROUT");
    }
    if let Ok(path) = std::env::var("FRAMEOUT") {
        let mut out = format!(
            "P6
{} {}
255
",
            amiga::machine::CANVAS_W,
            amiga::machine::CANVAS_H
        )
        .into_bytes();
        for p in m.frame() {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        std::fs::write(path, out).expect("write FRAMEOUT");
    }
    if let Ok(path) = std::env::var("MEMOUT") {
        // chip 0-$7FFFF, slow $C00000-$CFFFFF, fast at $200000-$2FFFFF, in that order
        let mut v = Vec::new();
        for r in [0u32..0x80000, 0xC0_0000..0xD0_0000, 0x20_0000..0x30_0000] {
            v.extend(r.map(|a| m.peek8(a)));
        }
        std::fs::write(path, v).expect("write MEMOUT");
    }
    if let Ok(path) = std::env::var("RAMOUT") {
        std::fs::write(path, m.chip_ram()).expect("write RAMOUT");
    }
}
