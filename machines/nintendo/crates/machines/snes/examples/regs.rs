fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: usize = a[2].parse().unwrap();
    let s = sfc::Sfc::parse(&rom).unwrap();
    let mut n = snes::Snes::from_sfc(&s);
    for _ in 0..frames {
        n.run_frame();
    }
    println!("{}", n.sys.ppu.debug_regs());
}
