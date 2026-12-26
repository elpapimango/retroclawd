//! `lynx-probe CART BOOT FRAMES OUT.ppm`: runs a cartridge and writes the picture.
use atari_lynx::Lynx;
use machine::Machine;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let read = |p: &str| std::fs::read(p).expect(p);
    let mut lynx = Lynx::new(read(&args[0]), read(&args[1])).expect("machine");
    let frames: u64 = args[2].parse().expect("frames");
    while lynx.frames() < frames {
        lynx.step();
    }
    let (width, height, rgb) = lynx.render_frame().expect("picture");
    let mut file = format!("P6 {width} {height} 255\n").into_bytes();
    file.extend(rgb);
    std::fs::write(&args[3], file).expect("write");
    println!(
        "pc {:04x} map {:02x} rate {:?} ticks {}",
        lynx.cpu.pc,
        lynx.core.map,
        (lynx.frame_rate().num, lynx.frame_rate().den),
        lynx.core.ticks
    );
}
