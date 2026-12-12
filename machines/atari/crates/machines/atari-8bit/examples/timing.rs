//! timing OS BASIC [FRAMES] [fast]: milliseconds per frame of an Atari XL at the BASIC prompt, the machine alone.
use atari_8bit::{Atari800, Profile, Roms, Timing};
use machine::Machine;

fn main() {
    let mut args = std::env::args().skip(1);
    let os = std::fs::read(args.next().expect("OS file")).unwrap();
    let basic = std::fs::read(args.next().expect("BASIC file")).unwrap();
    let frames: u64 = args.next().map_or(600, |s| s.parse().unwrap());
    let timing = if args.next().as_deref() == Some("fast") {
        Timing::Fast
    } else {
        Timing::Accurate
    };
    let mut m = Atari800::with_profile(
        Profile::Atari800Xl,
        Roms {
            os,
            basic: Some(basic),
        },
        true,
        timing,
    )
    .unwrap();
    let per_frame = 114 * 312;
    let warm = 120 * per_frame;
    while m.cycles() < warm {
        m.step();
    }
    let start = std::time::Instant::now();
    let end = m.cycles() + frames * per_frame;
    while m.cycles() < end {
        m.step();
    }
    let secs = start.elapsed().as_secs_f64();
    let mut hash = 0xcbf29ce484222325u64;
    let mut feed = |b: u8| hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
    if let Some((_, _, rgb)) = m.render_frame() {
        rgb.iter().for_each(|&b| feed(b));
    }
    m.drain_audio()
        .iter()
        .for_each(|v| v.to_bits().to_le_bytes().iter().for_each(|&b| feed(b)));
    println!("output hash {hash:016x}");
    println!(
        "per frame: {:.3} ms ({:.0} fps)",
        secs * 1000.0 / frames as f64,
        frames as f64 / secs
    );
}
