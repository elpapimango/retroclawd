//! timing ROM [FRAMES] [nodrain]: times the parts of a frame on their own (stepping, the picture, the audio) to find where a host's time goes.
use sms::{Config, Model, Region, Sms, Tv};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("ROM")).expect("read ROM");
    let frames: u32 = args.next().map_or(600, |v| v.parse().expect("number"));
    let drain = args.next().as_deref() != Some("nodrain");
    let mut m = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom,
        bios: None,
    })
    .unwrap();
    let (mut run, mut pic, mut snd) = (0.0, 0.0, 0.0);
    for _ in 0..frames {
        let t = Instant::now();
        m.run_frame();
        run += t.elapsed().as_secs_f64();
        let t = Instant::now();
        std::hint::black_box(m.render_rgb());
        pic += t.elapsed().as_secs_f64();
        let t = Instant::now();
        if drain {
            std::hint::black_box(m.take_audio());
        }
        snd += t.elapsed().as_secs_f64();
    }
    let n = f64::from(frames);
    println!(
        "per frame: run {:.3} ms, picture {:.3} ms, audio {:.3} ms",
        run / n * 1e3,
        pic / n * 1e3,
        snd / n * 1e3
    );
}
