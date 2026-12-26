//! Runs a 2600 cartridge headless and writes the last picture's colour codes (PGM) and the speed.
//! `cargo run --release -p atari-2600 --example a2600-probe -- ROM FRAMES OUT.pgm`
use atari_2600::{Atari2600, Tv};
use machine::Machine;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rom = std::fs::read(&args[0]).expect("ROM");
    let frames: u64 = args[1].parse().expect("frames");
    let mut machine = Atari2600::new(rom, None, Tv::Auto).expect("cartridge");
    let start = std::time::Instant::now();
    while machine.frames() < frames {
        machine.step();
        let _ = machine.drain_audio();
    }
    let seconds = start.elapsed().as_secs_f64();
    let (height, pixels) = machine.picture();
    let mut out = format!("P5 160 {height} 255\n").into_bytes();
    out.extend_from_slice(pixels);
    std::fs::write(&args[2], out).expect("write");
    println!(
        "{:?} lines {} frames {frames} in {seconds:.3}s ({:.0} fps)",
        machine.core.cart.mapper,
        machine.frame_rate().den / 76,
        frames as f64 / seconds
    );
}
