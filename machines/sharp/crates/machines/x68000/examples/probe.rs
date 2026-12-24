//! Runs the machine without the application and leaves pictures, sound and memory for comparisons with a reference.
//!
//! `x68k-probe --ipl F --cg F [--model 030] [--hz N] [--ram N] [--disk0 F] [--disk1 F] [--frames N] [--shot N]... [--out DIR]
//! [--mem FRAME:START:LEN:FILE]... [--key FRAME:NAME:0|1]... [--joy FRAME:udlrab]... [--wav FILE] [--hashes FILE] [--poke FRAME:ADDR:FILE] [--jump FRAME:ADDR]
//! [--log CHIP:FROM:TO (debug feature)] [--sram FILE] [--trace FILE:COUNT:FROMFRAME] [--state FRAME] [--time] [--fast]`

use std::io::Write as _;
use x68000::machine::Joystick;
use x68000::{Config, Execution, Model, X68000};

fn num(s: &str) -> u32 {
    s.strip_prefix("0x").or(s.strip_prefix('$')).map_or_else(
        || s.parse().unwrap(),
        |h| u32::from_str_radix(h, 16).unwrap(),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = |name: &str| -> Vec<Vec<String>> {
        args.windows(2)
            .filter(|w| w[0] == name)
            // a drive letter's colon is not a separator
            .map(|w| {
                w[1].replace(":/", "\u{1}/")
                    .replace(":\\", "\u{1}\\")
                    .split(':')
                    .map(|p| p.replace('\u{1}', ":"))
                    .collect()
            })
            .collect()
    };
    let one = |name: &str| args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone());
    let flag = |name: &str| args.iter().any(|a| a == name);
    let file = |name: &str| {
        std::fs::read(one(name).unwrap_or_else(|| panic!("{name} FILE is needed"))).unwrap()
    };
    let x030 = one("--model").as_deref() == Some("030");
    let mut m = X68000::new(Config {
        model: if x030 { Model::X68030 } else { Model::X68000 },
        cpu_hz: one("--hz").map_or(if x030 { 25_000_000 } else { 10_000_000 }, |s| num(&s)),
        ram_mib: one("--ram").map_or(4, |s| num(&s)),
        execution: if flag("--fast") {
            Execution::Fast
        } else {
            Execution::Accurate
        },
        ipl: file("--ipl"),
        cg: file("--cg"),
        sram: one("--sram").map(|p| std::fs::read(p).unwrap()),
        fit_ram: !flag("--keep-ram"),
        rtc_time: 0,
    })
    .unwrap();
    for (unit, name) in ["--disk0", "--disk1"].iter().enumerate() {
        if let Some(p) = one(name) {
            m.insert_disk(unit, Some(&p), &std::fs::read(&p).unwrap(), false)
                .unwrap();
        }
    }
    let out = one("--out").unwrap_or_else(|| ".".into());
    let frames = one("--frames").map_or(300, |s| num(&s));
    let (shots, mems, keys, joys) = (all("--shot"), all("--mem"), all("--key"), all("--joy"));
    let (pokes, jumps, states) = (all("--poke"), all("--jump"), all("--state"));
    #[cfg(feature = "debug")]
    let logs = all("--log");
    let trace = all("--trace").pop();
    let mut hashes =
        one("--hashes").map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
    let mut wav = Vec::new();
    let start = std::time::Instant::now();
    for f in 1..=frames {
        for k in keys.iter().filter(|k| num(&k[0]) == f) {
            m.key(
                x68000::keyboard::code(&k[1]).expect("a key name"),
                k[2] == "1",
            );
        }
        for j in joys.iter().filter(|j| num(&j[0]) == f) {
            let on = |c: char| j.get(1).is_some_and(|s| s.contains(c));
            let j = Joystick {
                up: on('u'),
                down: on('d'),
                left: on('l'),
                right: on('r'),
                a: on('a'),
                b: on('b'),
            };
            m.joystick(0, j);
        }
        for p in pokes.iter().filter(|p| num(&p[0]) == f) {
            for (i, b) in std::fs::read(&p[2]).unwrap().into_iter().enumerate() {
                m.poke(num(&p[1]) + i as u32, b);
            }
        }
        for j in jumps.iter().filter(|j| num(&j[0]) == f) {
            if let m68k::Processor::M68000(c) = m.cpu_mut() {
                c.set_sr(0x2700);
            }
            m.set_pc(num(&j[1]));
        }
        if let Some(t) = trace.as_ref().filter(|t| num(&t[2]) == f) {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&t[0]).unwrap());
            for _ in 0..num(&t[1]) {
                let (d, a, sr, pc) = m.registers();
                let bytes: Vec<u8> = (0..10).map(|i| m.peek(pc + i)).collect();
                let model = if x030 {
                    m68k::Model::M68030
                } else {
                    m68k::Model::M68000
                };
                let text = m68k::disassemble::disassemble(&bytes, pc, model).0;
                writeln!(w, "{pc:06X} {sr:04X} {text:32} D {d:08X?} A {a:08X?}").unwrap();
                m.step();
            }
        }
        #[cfg(feature = "debug")]
        for l in &logs {
            if num(&l[1]) == f {
                m.write_log_mut()
                    .enable(x68000::machine::LOG_CHIPS, &[l[0].clone()])
                    .unwrap();
            }
            if (num(&l[1])..num(&l[2])).contains(&(f - 1)) {
                for e in m.write_log_mut().take() {
                    println!(
                        "{} {}:{} {:06X}={:02X}",
                        f - 1,
                        e.line.unwrap(),
                        e.cycle.unwrap(),
                        e.address,
                        e.value
                    );
                }
            }
        }
        m.run_frame();
        if states.iter().any(|s| num(&s[0]) == f) {
            let s = m.save_state();
            m.load_state(&s).unwrap();
        }
        if let Some(h) = &mut hashes {
            let (w, hgt) = m.frame_size();
            writeln!(h, "{f} {w}x{hgt} {:08x}", crc32fast::hash(&m.frame_rgb())).unwrap();
        }
        wav.extend(m.drain_audio());
        if shots.iter().any(|s| num(&s[0]) == f) {
            let (w, h) = m.frame_size();
            let path = format!("{out}/frame_{f}.png");
            image::save_buffer(
                &path,
                &m.frame_rgb(),
                w as u32,
                h as u32,
                image::ColorType::Rgb8,
            )
            .unwrap();
            println!(
                "SHOT {f} {w}x{h} {:.3} Hz pc {:06X}{}",
                f64::from(m.clock_hz()) / f64::from(m.frame_clocks()),
                m.pc(),
                if m.halted() { " HALTED" } else { "" }
            );
        }
        for r in mems.iter().filter(|r| num(&r[0]) == f) {
            let bytes: Vec<u8> = (0..num(&r[2])).map(|i| m.peek(num(&r[1]) + i)).collect();
            std::fs::write(&r[3], bytes).unwrap();
        }
    }
    if flag("--time") {
        let t = start.elapsed().as_secs_f64();
        println!(
            "{frames} frames in {t:.2} s: {:.1} a second",
            f64::from(frames) / t
        );
    }
    if flag("--chips") {
        for (name, fields, raw) in m.chip_dumps() {
            println!("{name} {fields:x?} {raw:02x?}");
        }
    }
    if let Some(p) = one("--wav") {
        let n = 2 * wav.len() as u32;
        let mut w = Vec::new();
        w.extend(b"RIFF");
        w.extend((36 + n).to_le_bytes());
        w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        w.extend(44_100u32.to_le_bytes());
        w.extend(176_400u32.to_le_bytes());
        w.extend(b"\x04\0\x10\0data");
        w.extend(n.to_le_bytes());
        w.extend(wav.iter().flat_map(|s| s.to_le_bytes()));
        std::fs::write(p, w).unwrap();
    }
}
