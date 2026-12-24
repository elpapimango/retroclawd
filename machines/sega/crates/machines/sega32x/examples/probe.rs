//! Runs a 32X cartridge without the application and writes what it shows, plays and leaves in the work RAM.
//!
//! `probe ROM --bios DIR [--frames N] [--region usa|europe|japan] [--press FRAME:BUTTON,...] [--png-at N,N] [--out PREFIX]
//! [--ram FILE] [--fast] [--trace] [--state]`
//!
//! `DIR` holds `32X_G_BIOS.BIN`, `32X_M_BIOS.BIN` and `32X_S_BIOS.BIN`. Pictures are written as PPM, sound as raw 32-bit floats.

use genesis::{Config, Region};
use machine::Machine;
use sega32x::{Bios, Sega32x};
use std::fs;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let flag = |name: &str| args.iter().any(|a| a == name);
    let dir = value("--bios").expect("--bios DIR");
    let bios = |n: &str| fs::read(format!("{dir}/32X_{n}_BIOS.BIN")).expect("a boot ROM");
    let region = value("--region").map_or(Region::Usa, |r| Region::parse(r).expect("a region"));
    let frames: u64 = value("--frames").map_or(300, |v| v.parse().expect("a number"));
    let out = value("--out").unwrap_or("probe");
    let mut config = Config::new(fs::read(&args[0]).expect("the cartridge"), region);
    config.exact_timing = !flag("--fast");
    let bios = Bios {
        m68k: bios("G"),
        master: bios("M"),
        slave: bios("S"),
    };
    let mut m = sega32x::machine(config, bios).expect("a machine");
    let press: Vec<(u64, &str)> = value("--press")
        .unwrap_or("")
        .split(',')
        .filter_map(|p| p.split_once(':'))
        .map(|(f, b)| (f.parse().expect("a frame"), b))
        .collect();
    let shots: Vec<u64> = value("--png-at")
        .unwrap_or("")
        .split(',')
        .filter_map(|f| f.parse().ok())
        .collect();
    let mut audio = Vec::new();
    let mut worst = 0.0f64;
    let start = Instant::now();
    for frame in 1..=frames {
        for &(f, b) in &press {
            if frame == f || frame == f + 6 {
                m.set_pad_button(0, b, frame == f).expect("a button");
            }
        }
        let t = Instant::now();
        let done = m.bus().vdp.frames();
        while m.bus().vdp.frames() == done {
            m.step();
            if let Some(report) = m.take_stop_report() {
                println!("frame {frame}: {report}");
                show(&m);
                return;
            }
        }
        audio.extend(m.drain_audio());
        worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
        if shots.contains(&frame) || frame == frames {
            let (w, h, rgb) = m.render_frame().expect("a picture");
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            ppm.extend(rgb);
            fs::write(format!("{out}-{frame}.ppm"), ppm).expect("the picture");
        }
        if flag("--trace") {
            print!("{frame}: ");
            show(&m);
        }
        if flag("--state") {
            let state = m.save_state();
            m.load_state(&state).expect("its own state");
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{frames} frames in {seconds:.2} s, {:.0} a second, worst {worst:.1} ms",
        frames as f64 / seconds
    );
    show(&m);
    let bytes: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
    fs::write(format!("{out}.f32"), bytes).expect("the sound");
    // instructions of an SH-2: CPU:ADDRESS:COUNT
    for at in value("--dis")
        .unwrap_or("")
        .split(',')
        .filter(|a| !a.is_empty())
    {
        let part: Vec<&str> = at.split(':').collect();
        let cpu = part[0].parse().expect("0 or 1");
        let start = u32::from_str_radix(part[1], 16).expect("an address");
        let e = m.bus().expansion().expect("the 32X");
        let x = e.as_any().downcast_ref::<Sega32x>().expect("the 32X");
        for a in (0..part[2].parse().expect("a count")).map(|i| start + 2 * i) {
            let code = [a, a + 1].map(|a| x.peek_sh2(cpu, a, &m.bus().cart));
            println!(
                "{a:08X} {:02X}{:02X} {}",
                code[0],
                code[1],
                sega32x::sh2::disassemble::disassemble(&code, a).0
            );
        }
    }
    if let Some(file) = value("--ram") {
        let ram: Vec<u8> = (0..0x1_0000)
            .map(|a| m.read_memory(0xFF_0000 + a))
            .collect();
        fs::write(file, ram).expect("the memory");
    }
}

fn show(m: &genesis::Genesis) {
    let e = m.bus().expansion().expect("the 32X");
    let x = e.as_any().downcast_ref::<Sega32x>().expect("the 32X");
    let fields: Vec<String> = x
        .fields()
        .into_iter()
        .filter(|(_, v)| *v != 0)
        .map(|(n, v)| format!("{n}={v:X}"))
        .collect();
    let pcs = [0, 1].map(|i| x.cpus[i].pc);
    println!(
        "68000 {:06X} SH-2 {:08X} {:08X} mode {:X} {}",
        m.pc(),
        pcs[0],
        pcs[1],
        x.video().fields()[0].1,
        fields.join(" ")
    );
}
