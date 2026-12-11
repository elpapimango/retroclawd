//! `spctrace ROM FRAMES N`: after FRAMES frames, N sound-CPU instructions with their registers (dev aid).
use spc700::Bus;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let count: usize = a[3].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        n.run_frame();
    }
    for _ in 0..count {
        let pc = n.spc.pc;
        let op: Vec<String> = (0..3)
            .map(|i| format!("{:02X}", n.sys.apu.read(pc.wrapping_add(i))))
            .collect();
        let cycles = n.spc.step(&mut n.sys.apu);
        println!(
            "{pc:04X} {} a={:02X} x={:02X} y={:02X} psw={:02X} sp={:02X} cyc={cycles}",
            op.join(" "),
            n.spc.a,
            n.spc.x,
            n.spc.y,
            n.spc.psw,
            n.spc.sp
        );
    }
}
