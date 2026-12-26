//! Klaus Dormann's 6502 functional test, when its image is given: every documented NMOS instruction behaves the
//! same on the CMOS chip, `BRK` and `JMP (ind)` included. Run with `RC_6502_FUNCTIONAL=<6502_functional_test.bin>`.

struct Flat(Vec<u8>);

impl cpu_65sc02::Bus for Flat {
    fn read(&mut self, address: u16) -> u8 {
        self.0[usize::from(address)]
    }
    fn write(&mut self, address: u16, value: u8) {
        self.0[usize::from(address)] = value;
    }
    fn idle(&mut self) {}
}

#[test]
fn functional_test_reaches_its_success_trap() {
    let Some(path) = std::env::var_os("RC_6502_FUNCTIONAL") else {
        println!("skipped: RC_6502_FUNCTIONAL is not set");
        return;
    };
    let mut bus = Flat(std::fs::read(path).unwrap());
    let mut cpu = cpu_65sc02::Cpu::new();
    cpu.pc = 0x400;
    for _ in 0..100_000_000u64 {
        let before = cpu.pc;
        cpu.step(&mut bus);
        if cpu.pc == before {
            assert_eq!(before, 0x3469, "trapped at {before:#06x}");
            return;
        }
    }
    panic!("no trap");
}
