//! `dump ROM FRAMES ADDR LEN`: writes LEN bytes of the 24-bit bus at ADDR (hex) to stdout as hex (dev aid).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let frames: u64 = a[2].parse().unwrap();
    let addr = u32::from_str_radix(&a[3], 16).unwrap();
    let len: u32 = a[4].parse().unwrap();
    let mut n = snes::Snes::from_sfc(&sfc::Sfc::parse(&rom).unwrap());
    for _ in 0..frames {
        n.run_frame();
    }
    let bytes: Vec<String> = (0..len)
        .map(|i| format!("{:02X}", n.peek(addr + i)))
        .collect();
    println!("{}", bytes.join(" "));
}
