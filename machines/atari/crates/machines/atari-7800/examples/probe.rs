//! `a7800-probe CART FRAMES OUT.ppm [BIOS]`: run a cartridge and write its picture.
use atari_7800::Atari7800;
use machine::Machine;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, cart, frames, out, rest @ ..] = args.as_slice() else {
        panic!("usage: a7800-probe CART FRAMES OUT.ppm [BIOS]");
    };
    let bios = rest.first().map(|p| std::fs::read(p).expect("BIOS"));
    let mut machine = Atari7800::new(
        std::fs::read(cart).expect("cartridge"),
        bios,
        std::env::var_os("PAL").map(|_| true),
        None,
    )
    .unwrap();
    let frames: u64 = frames.parse().expect("frames");
    let start = std::time::Instant::now();
    while machine.frames() < frames && !machine.halted() {
        machine.step();
    }
    let (width, height, rgb) = machine.render_frame().unwrap();
    let mut file = format!("P6 {width} {height} 255\n").into_bytes();
    file.extend(rgb);
    std::fs::write(out, file).expect("write");
    println!(
        "pc {:04x} control {:x} halted {} {:.0} fps",
        machine.cpu.pc,
        machine.core.control,
        machine.cpu.halted,
        frames as f64 / start.elapsed().as_secs_f64()
    );
}
