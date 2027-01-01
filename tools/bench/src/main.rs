//! Headless speed measurement of the machines in release mode, without the window or the host's pacing.
//!
//!   rcbench nes|snes|sms|gg|32x ROM [--frames N] [--input SCRIPT] [--oracle CORE.dll] [--system-dir DIR] [--frame-times FILE] [--fast]
//!   rcbench a2600|a5200|a7800|lynx ROM [--bios FILE] [the same options]\n       rcbench x68000|x68030 DISK --ipl FILE --cg FILE [--frames N] [--input SCRIPT] [--fast]
//!   rcbench arcade ZIP [the same options]
//!   rcbench arcade ZIP [the same options]\n       rcbench cd32 DISC --kickstart FILE --extended FILE [--fast] [the same options]
//!
//! The 32X takes its BIOS files (`32X_G_BIOS.BIN`, `32X_M_BIOS.BIN`, `32X_S_BIOS.BIN`) from the system directory; `--fast` is its fast
//! execution mode.
//!
//! Prints one line of `key=value` pairs: frames, seconds, fps, real-time factor (against the machine's own frame rate),
//! mean and worst frame time, which frame that was, how many took over 16 ms, and the peak heap in bytes (a counting allocator: the emulator's data, not the process's
//! working set). With `--oracle` the reference core runs the same media and script and its time is reported for context
//! only (it includes the harness's per-frame hashing). `--raised-priority` runs at the thread priority the player's emulation thread has (Windows).
//! `--frame-times` writes each frame's milliseconds, one to a line: the work is the same
//! in every run, so the least time of a frame over several runs is its cost without what else the computer was doing.

use machine::Machine;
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

/// Applies a RetroPad mask (the input script's bits) to the Master System / Game Gear pad: B and A buttons, Start, the directions.
fn sms_pad(m: &mut sms::Sms, mask: u16) {
    for (bit, key) in [
        (0, "Joy1B"),
        (8, "Joy1A"),
        (3, "Joy1Start"),
        (4, "Joy1Up"),
        (5, "Joy1Down"),
        (6, "Joy1Left"),
        (7, "Joy1Right"),
    ] {
        m.set_key(key, mask >> bit & 1 != 0);
    }
}

/// A RetroPad mask on a Mega Drive pad: Y is A, B is B, A is C, as the cores have them; Start and the directions.
fn genesis_pad(m: &mut genesis::Genesis, mask: u16) {
    for (bit, button) in [
        (1, "A"),
        (0, "B"),
        (8, "C"),
        (3, "Start"),
        (4, "Up"),
        (5, "Down"),
        (6, "Left"),
        (7, "Right"),
    ] {
        m.set_pad_button(0, button, mask >> bit & 1 != 0).unwrap();
    }
}

/// Applies a RetroPad mask to the X68000's first joystick.
fn x68000_pad(m: &mut x68000::X68000, mask: u16) {
    let on = |bit: u8| mask >> bit & 1 != 0;
    m.joystick(
        0,
        x68000::machine::Joystick {
            up: on(4),
            down: on(5),
            left: on(6),
            right: on(7),
            a: on(0),
            b: on(8),
        },
    );
}

/// Applies a RetroPad mask to the CD32 pad in port 2, with the reference core's names: B red, A blue, Y green, X yellow, L and R the front
/// buttons, Start play.
fn cd32_pad(m: &mut amiga::Amiga, mask: u16) {
    use amiga::{JoyBits, cd32::pad};
    let pick = |map: &[(u16, u8)]| {
        map.iter()
            .filter(|(bit, _)| mask >> bit & 1 != 0)
            .fold(0, |v, (_, b)| v | b)
    };
    let directions = pick(&[
        (4, JoyBits::UP),
        (5, JoyBits::DOWN),
        (6, JoyBits::LEFT),
        (7, JoyBits::RIGHT),
    ]);
    let buttons = pick(&[
        (0, pad::RED),
        (8, pad::BLUE),
        (1, pad::GREEN),
        (9, pad::YELLOW),
        (10, pad::REVERSE),
        (11, pad::FORWARD),
        (3, pad::PLAY),
    ]);
    m.pad(1, JoyBits(directions), buttons);
}

/// Whether the RetroPad bit is held.
fn held(mask: u16, bit: u32) -> bool {
    mask >> bit & 1 != 0
}

/// Up, down, left, right of a RetroPad mask.
fn stick(mask: u16) -> [bool; 4] {
    [4, 5, 6, 7].map(|bit| held(mask, bit))
}

/// Runs an Atari console for `frames`, setting the controls from the script before each.
fn console<M: Machine>(
    m: &mut M,
    frames: u64,
    script: &InputScript,
    times: &mut Vec<f64>,
    set: impl Fn(&mut M, u16),
) {
    for f in 1..=frames {
        set(m, script.mask_at(f));
        let t = Instant::now();
        // one frame's worth of the machine's own clock (`Machine::run` runs until told to stop)
        let rate = m.frame_rate();
        let budget = m.clock_hz() * u64::from(rate.den) / u64::from(rate.num);
        let mut done = 0;
        while done < budget {
            done += u64::from(m.step());
        }
        std::hint::black_box(m.render_frame());
        m.drain_audio();
        times.push(t.elapsed().as_secs_f64());
    }
}

/// Stops with a message: a file or an option the run needs is missing.
/// What `host::priority::raise_this_thread` does for the player's emulation thread.
#[cfg(windows)]
#[allow(unsafe_code)]
fn raise_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // SAFETY: the pseudo handle of the calling thread is always valid.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
        fail(format!(
            "--raised-priority: {}",
            std::io::Error::last_os_error()
        ));
    }
}

#[cfg(not(windows))]
fn raise_priority() {
    fail("--raised-priority works on Windows only".into());
}

fn fail(message: String) -> ! {
    eprintln!("rcbench: {message}");
    std::process::exit(2);
}

/// Reads a file, or stops and names it; `what` is the option it came from.
fn read(what: &str, path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| fail(format!("cannot read {what} file '{path}': {e}")))
}

/// Runs an arcade board a frame at a time with the input script on its cabinet: the RetroPad's select is the coin,
/// B and A the first and second button.
fn arcade(
    frames: u64,
    script: &InputScript,
    times: &mut Vec<f64>,
    mut frame: impl FnMut([(&'static str, bool); 8]),
) {
    for f in 1..=frames {
        let mask = script.mask_at(f);
        let [up, down, left, right] = stick(mask);
        let keys = [
            ("Coin1", held(mask, 2)),
            ("Start1", held(mask, 3)),
            ("Joy1Up", up),
            ("Joy1Down", down),
            ("Joy1Left", left),
            ("Joy1Right", right),
            ("Joy1A", held(mask, 0)),
            ("Joy1B", held(mask, 8)),
        ];
        let t = Instant::now();
        frame(keys);
        times.push(t.elapsed().as_secs_f64());
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 2 {
        eprintln!(
            "usage: rcbench nes|snes|sms|gg|32x ROM [--frames N] [--input SCRIPT] [--oracle CORE --system-dir DIR] [--frame-times FILE] [--fast] [--raised-priority]\n       rcbench x68000|x68030 DISK --ipl FILE --cg FILE [--frames N] [--input SCRIPT] [--fast]\n       rcbench cd32 DISC --kickstart FILE --extended FILE [--fast] [the same options]"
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
        .map(|p| {
            InputScript::parse(&String::from_utf8_lossy(&read("--input", &p)))
                .unwrap_or_else(|e| fail(format!("--input file '{p}': {e}")))
        })
        .unwrap_or_default();
    // the reference core runs last: a wrong path is reported before the run, not after it (opened, not read: the peak heap is measured)
    if let Some(core) = opt("--oracle")
        && let Err(e) = std::fs::File::open(&core)
    {
        fail(format!("cannot read --oracle file '{core}': {e}"));
    }
    // the file an option names; the option must be there
    let file = |name: &str| match opt(name) {
        Some(path) => read(name, &path),
        None => fail(format!("{} needs {name} FILE", a[0])),
    };
    // a disc is read by the drive as it goes, not held in memory
    let rom = if a[0] == "cd32" {
        Vec::new()
    } else {
        read("media", &a[1])
    };
    let mut times = Vec::with_capacity(frames as usize);
    // the machine's own frame rate: 60.0988 Hz for the NTSC NES and SNES, 59.9227 Hz for the NTSC Master System, Game Gear and 32X, 49.92 Hz for
    // the PAL CD32, 55.46 Hz for the X68000's 31 kHz modes
    let hz = match a[0].as_str() {
        "sms" | "gg" | "32x" => 59.9227,
        "x68000" | "x68030" => 55.46,
        "cd32" => 7_093_790.0 / 142_102.0,
        // the CPS1's; the other boards take their own below
        "arcade" => capcom_cps1::MASTER_HZ as f64 / capcom_cps1::FRAME_CLOCKS as f64,
        _ => 60.0988,
    };
    if a.iter().any(|x| x == "--raised-priority") {
        raise_priority();
    }
    let mut hz = hz;
    let start = Instant::now();
    match a[0].as_str() {
        "a2600" => {
            let mut m = atari_2600::Atari2600::new(rom, None, atari_2600::Tv::Auto).unwrap();
            console(&mut m, frames, &script, &mut times, |m, mask| {
                m.set_controls(atari_2600::Controls {
                    joystick: [stick(mask), [false; 4]],
                    fire: [held(mask, 0), false],
                    reset: held(mask, 3),
                    select: held(mask, 2),
                    ..Default::default()
                });
            });
            hz = m.frame_rate().num as f64 / f64::from(m.frame_rate().den);
        }
        "a5200" => {
            let mut m = atari_8bit::Atari800::with_profile(
                atari_8bit::Profile::Atari5200,
                atari_8bit::Roms {
                    os: file("--bios"),
                    basic: None,
                },
                false,
                atari_8bit::Timing::Accurate,
            )
            .unwrap();
            m.attach_cartridge("a52", &rom).unwrap();
            console(&mut m, frames, &script, &mut times, |_, _| {});
            hz = m.frame_rate().num as f64 / f64::from(m.frame_rate().den);
        }
        "a7800" => {
            let mut m = atari_7800::Atari7800::new(rom, None, None, None).unwrap();
            console(&mut m, frames, &script, &mut times, |m, mask| {
                m.set_controls(atari_7800::Controls {
                    joystick: [stick(mask), [false; 4]],
                    fire: [[held(mask, 0), held(mask, 8)], [false; 2]],
                    reset: held(mask, 3),
                    select: held(mask, 2),
                    ..Default::default()
                });
            });
            hz = m.frame_rate().num as f64 / f64::from(m.frame_rate().den);
        }
        "lynx" => {
            let mut m = atari_lynx::Lynx::new(rom, file("--bios")).unwrap();
            console(&mut m, frames, &script, &mut times, |m, mask| {
                let [up, down, left, right] = stick(mask);
                m.set_controls(atari_lynx::Controls {
                    up,
                    down,
                    left,
                    right,
                    a: held(mask, 8),
                    b: held(mask, 0),
                    option1: held(mask, 2),
                    pause: held(mask, 3),
                    ..Default::default()
                });
            });
            hz = m.frame_rate().num as f64 / f64::from(m.frame_rate().den);
        }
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
        "sms" | "gg" => {
            let model = if a[0] == "gg" {
                sms::Model::GameGear
            } else {
                sms::Model::MasterSystem
            };
            let mut m = sms::Sms::new(sms::Config {
                model,
                region: sms::Region::Export,
                tv: sms::Tv::Ntsc,
                rom,
                bios: None,
            })
            .unwrap();
            for f in 1..=frames {
                sms_pad(&mut m, script.mask_at(f));
                let t = Instant::now();
                m.run_frame();
                m.take_audio();
                times.push(t.elapsed().as_secs_f64());
            }
        }
        "32x" => {
            let dir = opt("--system-dir").unwrap_or_else(|| {
                fail("32x needs --system-dir DIR, the folder with its BIOS files".into())
            });
            let bios = |n: &str| read("--system-dir", &format!("{dir}/32X_{n}_BIOS.BIN"));
            let mut config = genesis::Config::new(rom, genesis::Region::Usa);
            config.exact_timing = !a.iter().any(|x| x == "--fast");
            let bios = sega32x::Bios {
                m68k: bios("G"),
                master: bios("M"),
                slave: bios("S"),
            };
            let mut m = sega32x::machine(config, bios).unwrap();
            for f in 1..=frames {
                genesis_pad(&mut m, script.mask_at(f));
                let t = Instant::now();
                let done = m.bus().vdp.frames();
                while m.bus().vdp.frames() == done {
                    m.step();
                }
                std::hint::black_box(m.render_frame());
                m.drain_audio();
                times.push(t.elapsed().as_secs_f64());
            }
        }
        "x68000" | "x68030" => {
            let (model, cpu_hz) = if a[0] == "x68030" {
                (x68000::Model::X68030, 25_000_000)
            } else {
                (x68000::Model::X68000, 10_000_000)
            };
            let mut m = x68000::X68000::new(x68000::Config {
                model,
                cpu_hz,
                ram_mib: 4,
                execution: if a.iter().any(|x| x == "--fast") {
                    x68000::Execution::Fast
                } else {
                    x68000::Execution::Accurate
                },
                ipl: file("--ipl"),
                cg: file("--cg"),
                sram: None,
                fit_ram: true,
                rtc_time: 0,
            })
            .unwrap();
            m.insert_disk(0, Some(&a[1]), &rom, false).unwrap();
            for f in 1..=frames {
                x68000_pad(&mut m, script.mask_at(f));
                let t = Instant::now();
                m.run_frame();
                m.drain_audio();
                times.push(t.elapsed().as_secs_f64());
            }
        }
        "arcade" => {
            let set = arcade_set::load(&rom).unwrap_or_else(|e| fail(e.to_string()));
            if set.game.board == "capcom-1942" {
                let mut m = capcom_1942::Capcom1942::new(&set.regions).unwrap_or_else(|e| fail(e));
                hz = capcom_1942::MASTER_HZ as f64 / capcom_1942::FRAME_CLOCKS as f64;
                arcade(frames, &script, &mut times, |keys| {
                    for (key, down) in keys {
                        m.set_key(key, down);
                    }
                    while !m.step().1 {}
                    std::hint::black_box(m.render_rgb());
                    m.drain_audio();
                });
            } else if set.game.board == "capcom-cps2" {
                let mut m = capcom_cps2::Cps2::new(&set.game.name, &set.regions)
                    .unwrap_or_else(|e| fail(e));
                hz = capcom_cps2::MASTER_HZ as f64 / capcom_cps2::FRAME as f64;
                arcade(frames, &script, &mut times, |keys| {
                    for (key, down) in keys {
                        m.set_key(key, down);
                    }
                    while !m.step().1 {}
                    std::hint::black_box(m.render_rgb());
                    m.drain_audio();
                });
            } else if set.game.board == "cave-68000" {
                let mut m =
                    cave_68000::Cave::new(&set.game.name, &set.regions).unwrap_or_else(|e| fail(e));
                // as they leave the factory; only Thunder Heroes has a switch that is on then
                m.set_dips(if set.game.name.starts_with("theroes") {
                    0xFFFB
                } else {
                    0xFFFF
                });
                hz = cave_68000::CPU_HZ as f64 / cave_68000::FRAME as f64;
                arcade(frames, &script, &mut times, |keys| {
                    for (key, down) in keys {
                        m.set_key(key, down);
                    }
                    while !m.step().1 {}
                    std::hint::black_box(m.render_rgb());
                    m.drain_audio();
                });
            } else if set.game.board == "irem-m72" {
                let mut m =
                    irem_m72::M72::new(&set.game.name, &set.regions).unwrap_or_else(|e| fail(e));
                m.set_dips(m.title().factory_dips());
                hz = irem_m72::MAIN_HZ as f64 / irem_m72::FRAME_CLOCKS as f64;
                arcade(frames, &script, &mut times, |keys| {
                    for (key, down) in keys {
                        m.set_key(key, down);
                    }
                    while !m.step().1 {}
                    std::hint::black_box(m.render_rgb());
                    m.drain_audio();
                });
            } else {
                let mut m = capcom_cps1::Cps1::new(&set.game.name, &set.regions)
                    .unwrap_or_else(|e| fail(e));
                m.set_dips(m.factory_dips());
                hz = m.clock_hz() as f64 / m.frame_clocks() as f64;
                arcade(frames, &script, &mut times, |keys| {
                    for (key, down) in keys {
                        m.set_key(key, down);
                    }
                    while !m.step().1 {}
                    std::hint::black_box(m.render_rgb());
                    m.drain_audio();
                });
            }
        }
        "cd32" => {
            let mut cfg = amiga::Config::cd32(file("--kickstart"), file("--extended"));
            if a.iter().any(|x| x == "--fast") {
                cfg.execution = amiga::Execution::Fast;
            }
            let disc = amiga::Disc::open(std::path::Path::new(&a[1]))
                .unwrap_or_else(|e| fail(format!("cannot open disc '{}': {e}", a[1])));
            let mut m = amiga::Amiga::new(cfg).unwrap();
            m.set_disc(Some(disc));
            for f in 1..=frames {
                cd32_pad(&mut m, script.mask_at(f));
                let t = Instant::now();
                m.run_frame();
                m.drain_audio();
                times.push(t.elapsed().as_secs_f64());
            }
            assert!(m.stopped().is_none(), "{:?}", m.stopped());
        }
        other => {
            eprintln!("unknown machine {other}");
            std::process::exit(2);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let busy: f64 = times.iter().sum();
    if let Some(path) = opt("--frame-times") {
        let lines: String = times.iter().map(|t| format!("{:.4}\n", t * 1e3)).collect();
        if let Err(e) = std::fs::write(&path, lines) {
            fail(format!("cannot write --frame-times file '{path}': {e}"));
        }
    }
    let worst = times.iter().cloned().fold(0.0, f64::max);
    let worst_at = times.iter().position(|t| *t == worst).map_or(0, |i| i + 1);
    let over = times.iter().filter(|t| **t > 0.016).count();
    println!(
        "machine={} frames={frames} seconds={secs:.3} fps={:.1} realtime={:.2}x mean_ms={:.3} worst_ms={:.3} worst_frame={worst_at} over_16ms={over} peak_heap_bytes={}",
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
