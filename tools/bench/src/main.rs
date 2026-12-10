//! Headless speed measurement of the machines in release mode, without the window or the host's pacing.
//!
//!   rcbench nes|snes ROM [--frames N] [--input SCRIPT] [--oracle CORE.dll --system-dir DIR]
//!
//! Prints one line of `key=value` pairs: frames, seconds, fps, real-time factor (against the machine's own frame rate),
//! mean and worst frame time, and the peak heap in bytes (a counting allocator: the emulator's data, not the process's
//! working set). With `--oracle` the reference core runs the same media and script and its time is reported for context
//! only (it includes the harness's per-frame hashing).

use refharness::InputScript;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

struct Counting;
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards every call unchanged to the system allocator and only keeps two counters on the side.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = CURRENT.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        CURRENT.fetch_sub(l.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static A: Counting = Counting;

fn nes_pad(m: u16) -> u8 {
    (((m & 1) as u8) * nes::button::B)
        | (((m >> 8 & 1) as u8) * nes::button::A)
        | (((m >> 2 & 1) as u8) * nes::button::SELECT)
        | (((m >> 3 & 1) as u8) * nes::button::START)
        | (((m >> 4 & 1) as u8) * nes::button::UP)
        | (((m >> 5 & 1) as u8) * nes::button::DOWN)
        | (((m >> 6 & 1) as u8) * nes::button::LEFT)
        | (((m >> 7 & 1) as u8) * nes::button::RIGHT)
}

fn snes_pad(m: u16) -> u16 {
    (0..12)
        .filter(|i| m >> i & 1 != 0)
        .fold(0, |v, i| v | 1 << (15 - i))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 2 {
        eprintln!(
            "usage: rcbench nes|snes ROM [--frames N] [--input SCRIPT] [--oracle CORE --system-dir DIR]"
        );
        std::process::exit(2);
    }
    let opt = |name: &str| {
        a.iter()
            .position(|x| x == name)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let frames: u64 = opt("--frames").and_then(|v| v.parse().ok()).unwrap_or(3000);
    let script = opt("--input")
        .map(|p| InputScript::parse(&std::fs::read_to_string(p).unwrap()).unwrap())
        .unwrap_or_default();
    let rom = std::fs::read(&a[1]).unwrap();
    let mut times = Vec::with_capacity(frames as usize);
    let hz = 60.0988;
    let start = Instant::now();
    match a[0].as_str() {
        "nes" => {
            let mut m = nes::Nes::from_ines(&rom).unwrap();
            for f in 1..=frames {
                m.set_pad(0, nes_pad(script.mask_at(f)));
                let t = Instant::now();
                m.run_frame();
                m.take_audio();
                times.push(t.elapsed().as_secs_f64());
            }
        }
        "snes" => {
            let mut m = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
            for f in 1..=frames {
                m.set_pad(0, snes_pad(script.mask_at(f)));
                let t = Instant::now();
                m.run_frame();
                m.take_audio();
                times.push(t.elapsed().as_secs_f64());
            }
        }
        other => {
            eprintln!("unknown machine {other}");
            std::process::exit(2);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let busy: f64 = times.iter().sum();
    let worst = times.iter().cloned().fold(0.0, f64::max);
    println!(
        "machine={} frames={frames} seconds={secs:.3} fps={:.1} realtime={:.2}x mean_ms={:.3} worst_ms={:.3} peak_heap_bytes={}",
        a[0],
        frames as f64 / busy,
        frames as f64 / busy / hz,
        busy / frames as f64 * 1e3,
        worst * 1e3,
        PEAK.load(Ordering::Relaxed)
    );
    if let (Some(core), Some(sys)) = (opt("--oracle"), opt("--system-dir")) {
        let t = Instant::now();
        refharness::core::run(&refharness::core::Options {
            core,
            rom: a[1].clone(),
            frames,
            system_dir: sys,
            script,
            options: vec![],
            keep: vec![],
            keep_all: false,
            probe: None,
        })
        .unwrap();
        let s = t.elapsed().as_secs_f64();
        println!(
            "oracle seconds={s:.3} fps={:.1} realtime={:.2}x (with per-frame hashing)",
            frames as f64 / s,
            frames as f64 / s / hz
        );
    }
}
