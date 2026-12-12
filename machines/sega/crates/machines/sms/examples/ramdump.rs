//! ramdump ROM FRAMES FILE [--bios FILE]: runs FRAMES frames and writes the 8 KB of system RAM to FILE (to compare with a reference's dump).
use sms::{Config, Model, Region, Sms, Tv};

fn main() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("ROM")).expect("read ROM");
    let frames: u32 = args.next().expect("FRAMES").parse().expect("number");
    let out = args.next().expect("FILE");
    let mut m = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom,
        bios: None,
    })
    .unwrap();
    for _ in 0..frames {
        m.run_frame();
    }
    let ram: Vec<u8> = (0..0x2000u16).map(|a| m.sys.peek(0xC000 + a)).collect();
    std::fs::write(out, ram).expect("write");
}
