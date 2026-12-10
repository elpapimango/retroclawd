//! Prints every change of INIDISP ($2100) with the frame, scanline and the CPU's program counter: a dev aid for comparing
//! when a game changes the brightness.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    let mut last = n.sys.ppu.inidisp;
    let mut frame = 0;
    while frame < frames {
        let (_, ended) = n.step();
        if ended {
            frame += 1;
        }
        let v = n.sys.ppu.inidisp;
        if v != last {
            println!(
                "frame {frame} line {} pc {:06X} inidisp {last:02X} -> {v:02X}",
                n.sys.line,
                n.cpu.pc24()
            );
            last = v;
        }
    }
}
