//! `ports ROM FRAMES FIRST COUNT`: after FRAMES frames, prints COUNT consecutive port accesses starting at the FIRST-th one
//! after that, collapsing repeated reads (dev aid for the sound-CPU handshake).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let first: usize = a[3].parse().unwrap();
    let count: usize = a[4].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        n.run_frame();
    }
    n.sys.apu.trace_ports = true;
    while n.sys.apu.port_log.len() < first + count * 20 {
        n.step();
    }
    let mut last = None;
    let mut out = Vec::new();
    for &(w, p, v) in &n.sys.apu.port_log[first..] {
        if Some((w, p, v)) == last {
            continue;
        }
        last = Some((w, p, v));
        out.push(format!("{w}{p}={v:02X}"));
        if out.len() >= count {
            break;
        }
    }
    println!("{}", out.join(" "));
}
