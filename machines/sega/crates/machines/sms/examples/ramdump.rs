//! ramdump ROM FRAMES FILE [SP [RAM0]] (PAL=1 in the environment for a 50 Hz console): runs FRAMES frames and writes the 8 KB of system RAM to FILE (to compare with a reference's dump).
use sms::{Config, Model, Region, Sms, Tv};

fn main() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("ROM")).expect("read ROM");
    let frames: u32 = args.next().expect("FRAMES").parse().expect("number");
    let out = args.next().expect("FILE");
    let sp: Option<u16> = args
        .next()
        .map(|v| u16::from_str_radix(&v, 16).expect("hex SP"));
    let ram0: Option<u8> = args
        .next()
        .map(|v| u8::from_str_radix(&v, 16).expect("hex RAM0"));
    let mut m = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: if std::env::var_os("PAL").is_some() {
            Tv::Pal
        } else {
            Tv::Ntsc
        },
        rom,
        bios: None,
    })
    .unwrap();
    if let Some(sp) = sp {
        m.cpu.sp = sp;
    }
    if let Some(r) = ram0 {
        m.sys.ram[0] = r;
    }
    for _ in 0..frames {
        m.run_frame();
    }
    let ram: Vec<u8> = (0..0x2000u16).map(|a| m.sys.peek(0xC000 + a)).collect();
    std::fs::write(out, ram).expect("write");
}
