//! `spchist ROM FRAMES`: runs until the sound CPU reaches $FFE5 with the boot ROM off (it ran into the end of its memory) and
//! prints the last 64 program counters before that (dev aid).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    n.record_spc = true;
    let mut ended = 0;
    while ended < frames {
        let (_, e) = n.step();
        ended += u64::from(e);
        if n.spc.pc >= 0xFFC0 && n.sys.apu.ram[0xFFE5] == 0xFF && n.spc.pc == 0xFFE5 {
            println!("{:04X?}", n.spc_history);
            return;
        }
    }
    println!("never");
}
