//! trace ROM [START] [COUNT] [--bios FILE] [--gg]: runs the machine and prints one line per instruction from step START for COUNT
//! steps (PC, the bytes at it, AF BC DE HL SP, line, line cycle). A debugging aid for comparing against a reference by hand.
use sms::{Config, Model, Region, Sms, Tv};

fn main() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("ROM")).expect("read ROM");
    let (mut start, mut count, mut bios, mut gg) = (0u64, 100u64, None, false);
    let mut nums = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bios" => bios = Some(std::fs::read(args.next().expect("file")).expect("read BIOS")),
            "--gg" => gg = true,
            n => nums.push(n.parse::<u64>().expect("number")),
        }
    }
    if let Some(s) = nums.first() {
        start = *s;
    }
    if let Some(c) = nums.get(1) {
        count = *c;
    }
    let model = if gg {
        Model::GameGear
    } else {
        Model::MasterSystem
    };
    let mut m = Sms::new(Config {
        model,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom,
        bios,
    })
    .unwrap();
    for i in 0..start + count {
        if i >= start {
            let c = &m.cpu;
            println!(
                "{i:>8} pc={:04X} [{:02X} {:02X} {:02X}] af={:04X} bc={:04X} de={:04X} hl={:04X} sp={:04X} iff={} r0={:02X} r1={:02X} irq={} line={} cyc={}",
                c.pc,
                m.sys.peek(c.pc),
                m.sys.peek(c.pc.wrapping_add(1)),
                m.sys.peek(c.pc.wrapping_add(2)),
                c.af,
                c.bc,
                c.de,
                c.hl,
                c.sp,
                c.iff1 as u8,
                m.sys.vdp.register(0),
                m.sys.vdp.register(1),
                m.sys.vdp.irq() as u8,
                m.sys.line,
                m.sys.line_cycle
            );
        }
        m.step();
    }
}
