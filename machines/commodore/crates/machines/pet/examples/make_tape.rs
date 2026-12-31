//! `cargo run -p pet --example make_tape -- FILE.prg OUT.tap [NAME]`: a program as a `.tap`, the way the KERNAL records it.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let prg = std::fs::read(&args[1]).expect("the program");
    let name = args.get(3).map_or("PROGRAM", String::as_str);
    let start = u16::from_le_bytes([prg[0], prg[1]]);
    let pulses = c64_tape::rom_format::encode_program(1, name.as_bytes(), start, &prg[2..]);
    std::fs::write(
        &args[2],
        c64_tape::write_tap(&c64_tape::Tape::from_pulses(pulses)),
    )
    .expect("the tape");
}
