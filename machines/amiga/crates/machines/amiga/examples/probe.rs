//! Runs the machine headless: env `KS` (Kickstart path), `FRAMES` (default 120), `RAMOUT` (file for the chip RAM), `FAST`/`SLOW` (KiB).
use amiga::{Amiga, Config};

fn main() {
    let ks = std::env::var("KS").expect("KS=path to a Kickstart image");
    let frames: u64 = std::env::var("FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let image = std::fs::read(&ks).expect("read KS");
    let mut cfg = match std::env::var("MODEL")
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "a1200" => Config::a1200(image),
        "a500plus" => Config::a500_plus(image),
        _ => Config::a500(image),
    };
    if let Ok(v) = std::env::var("FAST") {
        cfg.fast_kib = v.parse().expect("FAST in KiB");
    }
    if let Ok(v) = std::env::var("SLOW") {
        cfg.slow_kib = v.parse().expect("SLOW in KiB");
    }
    if std::env::var("EXECMODE").is_ok_and(|r| r.eq_ignore_ascii_case("fast")) {
        cfg.execution = amiga::Execution::Fast;
    }
    if std::env::var("REGION").is_ok_and(|r| r.eq_ignore_ascii_case("ntsc")) {
        cfg.region = amiga::Region::Ntsc;
    }
    let mut m = if std::env::var_os("ANYKS").is_some() {
        Amiga::new_unhashed(cfg)
    } else {
        Amiga::new(cfg)
    }
    .unwrap_or_else(|e| panic!("{e}"));
    if let Ok(path) = std::env::var("ADF") {
        // ADF=file: a disk in DF0 as if it had been there since power-on
        m.insert_disk_loaded(0, std::fs::read(path).expect("read ADF"))
            .unwrap_or_else(|e| panic!("{e}"));
    }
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
    if let Ok(path) = std::env::var("INJECT") {
        // INJECT=file: run Kickstart to frame INJECT_FRAME (default 250), then start the file's code at INJECT_AT (default $30000) as a boot block would.
        let at = std::env::var("INJECT_AT")
            .ok()
            .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0x30000);
        let from: u64 = std::env::var("INJECT_FRAME")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(250);
        while m.frames() < from && m.stopped().is_none() {
            m.run_frame();
        }
        m.inject_program(at, &std::fs::read(path).expect("read INJECT"), 0x7_F000);
    }
    // KEYS=frame:rawcode:1|0,...  JOY=frame:port:udlrf-letters,...  (the machine's input, applied at the start of that frame)
    let keys: Vec<(u64, u8, bool)> = std::env::var("KEYS")
        .map(|v| {
            v.split(',')
                .filter(|s| !s.is_empty())
                .map(|e| {
                    let p: Vec<&str> = e.split(':').collect();
                    (
                        p[0].parse().unwrap(),
                        u8::from_str_radix(p[1], 16).unwrap(),
                        p[2] == "1",
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let joys: Vec<(u64, u8, u8)> = std::env::var("JOY")
        .map(|v| {
            v.split(',')
                .filter(|s| !s.is_empty())
                .map(|e| {
                    let p: Vec<&str> = e.split(':').collect();
                    let mut bits = 0u8;
                    for c in p[2].chars() {
                        bits |= match c {
                            'u' => amiga::JoyBits::UP,
                            'd' => amiga::JoyBits::DOWN,
                            'l' => amiga::JoyBits::LEFT,
                            'r' => amiga::JoyBits::RIGHT,
                            'f' => amiga::JoyBits::FIRE,
                            '2' => amiga::JoyBits::FIRE2,
                            _ => 0,
                        };
                    }
                    (p[0].parse().unwrap(), p[1].parse().unwrap(), bits)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut audio: Vec<i16> = Vec::new();
    while m.frames() < frames && m.stopped().is_none() {
        for (f, code, down) in &keys {
            if *f == m.frames() {
                m.key_event(*code, *down);
            }
        }
        for (f, port, bits) in &joys {
            if *f == m.frames() {
                m.joystick(*port, amiga::JoyBits(*bits));
            }
        }
        m.run_frame();
        // FRAMEDIR=dir FRAMEFROM=n FRAMESTEP=k: a picture of every kth frame from frame n on, as dir/<frame>.ppm
        if let Ok(dir) = std::env::var("FRAMEDIR") {
            let from: u64 = std::env::var("FRAMEFROM")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let step: u64 = std::env::var("FRAMESTEP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            if m.frames() >= from && (m.frames() - from).is_multiple_of(step) {
                let (w, h) = m.frame_size();
                let mut out = format!(
                    "P6
{w} {h}
255
"
                )
                .into_bytes();
                for p in m.frame() {
                    out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
                std::fs::write(format!("{dir}/{}.ppm", m.frames()), out).expect("write FRAMEDIR");
            }
        }
        if std::env::var("AUDIOOUT").is_ok() {
            audio.extend(m.drain_audio());
        }
    }
    if let Ok(path) = std::env::var("AUDIOOUT") {
        // a 16-bit stereo WAV at the mixer's rate
        let data: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut w = Vec::new();
        w.extend(b"RIFF");
        w.extend((36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(amiga::mixer::RATE.to_le_bytes());
        w.extend((amiga::mixer::RATE * 4).to_le_bytes());
        w.extend(4u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend((data.len() as u32).to_le_bytes());
        w.extend(data);
        std::fs::write(path, w).expect("write AUDIOOUT");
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
        for _ in 0..std::env::var("PCSTEPS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20000u32)
        {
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
    if std::env::var("EXEC").is_ok() {
        // The running task and the memory lists as exec keeps them (SysBase at $4).
        let long =
            |m: &amiga::Amiga, a: u32| (0..4).fold(0u32, |v, i| v << 8 | u32::from(m.peek8(a + i)));
        let text = |m: &amiga::Amiga, a: u32| {
            (0..40)
                .map(|i| m.peek8(a + i))
                .take_while(|&b| b != 0)
                .map(|b| b as char)
                .collect::<String>()
        };
        let sys = long(&m, 4);
        let task = long(&m, sys + 0x114);
        println!(
            "SysBase ${sys:08X} ThisTask ${task:08X} name {:?}",
            text(&m, long(&m, task + 10))
        );
        println!(
            "ChipRevBits/AttnFlags ${:04X} MaxLocMem ${:08X}",
            long(&m, sys + 0x128) >> 16,
            long(&m, sys + 0x3E)
        );
        let mut node = long(&m, sys + 0x142);
        for _ in 0..16 {
            if node == 0 || long(&m, node) == 0 {
                break;
            }
            println!(
                "mem ${node:08X} {:?} lower ${:08X} upper ${:08X} free ${:08X}",
                text(&m, long(&m, node + 10)),
                long(&m, node + 0x14),
                long(&m, node + 0x18),
                long(&m, node + 0x1C)
            );
            node = long(&m, node);
        }
    }
    if let Ok(v) = std::env::var("RING_AT") {
        // RING_AT=0xADDR: after the run, step until the pc reaches the address (up to 20 million steps) and print the last 40 pcs.
        let at = u32::from_str_radix(v.trim_start_matches("0x"), 16).unwrap();
        let mut ring = std::collections::VecDeque::new();
        for _ in 0..20_000_000u32 {
            if m.pc() == at {
                break;
            }
            ring.push_back((m.pc(), m.registers()));
            if ring.len() > 400000 {
                ring.pop_front();
            }
            m.step();
        }
        let v: Vec<_> = ring.iter().collect();
        let from = v
            .iter()
            .rposition(|(pc, _)| *pc < 0xF80000 && *pc >= 0xF70000 && false)
            .unwrap_or(0);
        let _ = from;
        let mut jumps = 0;
        for w in v.windows(2) {
            let (p, (_, _, _, _)) = w[0];
            let q = w[1].0;
            if q.abs_diff(*p) > 12 && jumps < 400 {
                jumps += 1;
                println!("jump ${p:06X} -> ${q:06X}");
            }
        }
        for (pc, (d, a, sr, _)) in v.iter().rev().take(3) {
            println!(
                "pc ${pc:06X} sr {sr:04X} d0 {:08X} d1 {:08X} a0 {:08X} a1 {:08X} a7 {:08X}",
                d[0], d[1], a[0], a[1], a[7]
            );
        }
        println!("reached ${:06X}", m.pc());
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
            m.frame_size().0,
            m.frame_size().1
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
