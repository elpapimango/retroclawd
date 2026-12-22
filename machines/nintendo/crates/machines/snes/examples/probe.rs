//! `probe ROM FRAMES X Y`: the colour of one pixel after each frame, with the INIDISP value (dev aid for comparing with the
//! reference harness's `--probe`).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let (x, y): (usize, usize) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for f in 1..=frames {
        n.run_frame();
        println!(
            "frame {f} px={:06x} inidisp={:02x}",
            n.sys
                .ppu
                .picture()
                .nth(y * n.sys.ppu.frame_width() + x)
                .unwrap(),
            n.sys.ppu.inidisp
        );
    }
}
