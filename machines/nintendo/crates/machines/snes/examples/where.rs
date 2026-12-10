//! `where ROM FRAMES`: where both processors are after FRAMES frames (dev aid): the main CPU's PC and the bytes there, the sound
//! CPU's PC, and the four ports each way.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        n.run_frame();
    }
    let pc = n.cpu.pc24();
    let bytes: Vec<String> = (0..16).map(|i| format!("{:02X}", n.peek(pc + i))).collect();
    println!("cpu pc {pc:06X}: {}", bytes.join(" "));
    println!("regs {:?}", n.cpu.registers());
    println!(
        "spc pc {:04X} a {:02X} x {:02X} y {:02X} psw {:02X}",
        n.spc.pc, n.spc.a, n.spc.x, n.spc.y, n.spc.psw
    );
    println!(
        "cpu->apu {:02X?} apu->cpu {:02X?}",
        n.sys.apu.cpu_to_apu, n.sys.apu.apu_to_cpu
    );
}
