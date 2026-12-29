//! The MCS-51 microcontroller with 4 KB of program ROM and 128 bytes of RAM (8051, 8751), from Intel's "MCS 51
//! Microcontroller Family User's Manual" (order number 272383): the instructions, two timers, and five interrupts with
//! two priorities. Time is counted in machine cycles of 12 clocks.
//!
//! An interrupt request counts when it was there before the last machine cycle of an instruction. So one that comes
//! while a program waits for the same pin with `JB` lets the wait end first, as the chip does.
//!
//! Left out: the serial port (its registers keep what is written) and the power saving modes, which the 8751 does not
//! have.
#![forbid(unsafe_code)]

mod exec;

use serde::{Deserialize, Serialize};

/// What is outside the chip.
pub trait Bus {
    /// External data memory (`MOVX`). With `@R0` or `@R1`, port 2 gives the high byte.
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, value: u8);
    /// The levels at the pins of a port, as far as something outside drives them.
    fn port_in(&mut self, _port: usize) -> u8 {
        0xFF
    }
    /// A port's latch was written.
    fn port_out(&mut self, _port: usize, _value: u8) {}
}

// special function registers
const SP: u8 = 0x81;
const DPL: u8 = 0x82;
const DPH: u8 = 0x83;
const TCON: u8 = 0x88;
const TMOD: u8 = 0x89;
const TL0: u8 = 0x8A;
const TL1: u8 = 0x8B;
const TH0: u8 = 0x8C;
const TH1: u8 = 0x8D;
const SCON: u8 = 0x98;
const IE: u8 = 0xA8;
const P3: u8 = 0xB0;
const IP: u8 = 0xB8;
const PSW: u8 = 0xD0;
const ACC: u8 = 0xE0;
const B: u8 = 0xF0;

const CARRY: u8 = 0x80;
const AUX: u8 = 0x40;
const OVERFLOW: u8 = 0x04;

/// Machine cycles of each opcode.
#[rustfmt::skip]
const CYCLES: [u8; 256] = {
    let mut cycles = [1; 256];
    let mut op = 0;
    while op < 256 {
        let (row, column) = (op >> 4, op & 15);
        cycles[op] = match (row, column) {
            // AJMP and ACALL
            (_, 1) => 2,
            // conditional and long jumps, calls, returns
            (0, 2) | (1..=3, 0 | 2) | (4..=7, 0) | (7, 2 | 3) | (8, 0) | (0xB, 4..) | (0xD, 5 | 8..) => 2,
            // logic on a direct byte with a constant
            (4..=6, 3) => 2,
            // MOV direct,#n; MOVC; DPTR; MOV direct,direct / @Ri / Rn and back
            (7, 5) | (8, 2 | 3 | 5..) | (9, 0 | 2 | 3) | (0xA, 0 | 3 | 6..) | (0xB, 0) => 2,
            // MUL and DIV
            (8 | 0xA, 4) => 4,
            // PUSH, POP, MOVX
            (0xC | 0xD, 0) | (0xE | 0xF, 0 | 2 | 3) => 2,
            _ => 1,
        };
        op += 1;
    }
    cycles
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cpu {
    pub pc: u16,
    ram: Vec<u8>,
    /// The special function registers from $80 on, those kept as plain bytes.
    sfr: Vec<u8>,
    /// The external interrupt pins are low, which is active.
    active: [bool; 2],
    /// An interrupt of low and of high priority is being served.
    serving: [bool; 2],
    /// The interrupt to take before the next instruction.
    due: Option<u8>,
    /// The instruction has written IE or IP.
    touched: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Cpu::new()
    }
}

impl Cpu {
    /// The chip after reset.
    pub fn new() -> Self {
        let mut sfr = vec![0; 128];
        sfr[usize::from(SP - 0x80)] = 7;
        for port in 0..4 {
            sfr[port * 0x10] = 0xFF;
        }
        Cpu {
            pc: 0,
            ram: vec![0; 128],
            sfr,
            active: [false; 2],
            serving: [false; 2],
            due: None,
            touched: false,
        }
    }

    /// Whether the sizes are right, for a state that was loaded.
    pub fn valid(&self) -> bool {
        self.ram.len() == 128 && self.sfr.len() == 128 && self.due.is_none_or(|n| n < 5)
    }

    fn reg(&self, addr: u8) -> u8 {
        self.sfr[usize::from(addr & 0x7F)]
    }

    fn reg_mut(&mut self, addr: u8) -> &mut u8 {
        &mut self.sfr[usize::from(addr & 0x7F)]
    }

    pub fn acc(&self) -> u8 {
        self.reg(ACC)
    }

    /// The program status word, with the parity of the accumulator.
    pub fn psw(&self) -> u8 {
        self.reg(PSW) & 0xFE | (self.acc().count_ones() & 1) as u8
    }

    /// Sets external interrupt pin 0 or 1; `active` is the low level.
    pub fn set_interrupt(&mut self, pin: usize, active: bool) {
        let (flag, edge) = (2 << (2 * pin), 1 << (2 * pin));
        let tcon = self.reg(TCON);
        if tcon & edge == 0 {
            // a level: the flag follows the pin
            *self.reg_mut(TCON) = if active { tcon | flag } else { tcon & !flag };
        } else if active && !self.active[pin] {
            *self.reg_mut(TCON) = tcon | flag;
        }
        self.active[pin] = active;
    }

    /// A byte of the internal RAM, for a debugger; `None` past its end.
    pub fn peek(&self, addr: u8) -> Option<u8> {
        self.ram.get(usize::from(addr)).copied()
    }

    /// Runs one instruction, or enters an interrupt handler. Returns the machine cycles it took.
    pub fn step<X: Bus>(&mut self, rom: &[u8], bus: &mut X) -> u32 {
        let cycles = if let Some(source) = self.due.take() {
            self.enter(source);
            2
        } else {
            let op = self.fetch(rom);
            self.execute(op, rom, bus);
            let cycles = u32::from(CYCLES[usize::from(op)]);
            self.run_timers(cycles - 1);
            // the instruction after RETI, or after a write to IE or IP, always runs
            let holds = op == 0x32 || self.touched;
            self.due = if holds { None } else { self.request() };
            self.run_timers(1);
            return cycles;
        };
        self.run_timers(cycles);
        cycles
    }

    /// The interrupt that comes first among those asked for and allowed.
    fn request(&self) -> Option<u8> {
        let ie = self.reg(IE);
        if ie & 0x80 == 0 || self.serving[1] {
            return None;
        }
        let tcon = self.reg(TCON);
        let serial = u8::from(self.reg(SCON) & 3 != 0);
        let flags = tcon >> 1 & 1
            | (tcon >> 5 & 1) << 1
            | (tcon >> 3 & 1) << 2
            | (tcon >> 7) << 3
            | serial << 4;
        let asked = flags & ie & 0x1F;
        let high = asked & self.reg(IP);
        let from = match (high, self.serving[0]) {
            (0, true) => 0,
            (0, false) => asked,
            _ => high,
        };
        (from != 0).then(|| from.trailing_zeros() as u8)
    }

    fn enter(&mut self, source: u8) {
        let pc = self.pc.to_le_bytes();
        self.push(pc[0]);
        self.push(pc[1]);
        self.pc = u16::from(source) * 8 + 3;
        let high = self.reg(IP) >> source & 1;
        self.serving[usize::from(high)] = true;
        // the flags of the timers, and of the pins when their edges count, are cleared
        let tcon = self.reg(TCON);
        *self.reg_mut(TCON) = tcon
            & !match source {
                0 => (tcon & 0x01) << 1,
                1 => 0x20,
                2 => (tcon & 0x04) << 1,
                3 => 0x80,
                _ => 0,
            };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// External memory, and what port 1 was given.
    #[derive(Default)]
    struct Board {
        memory: std::collections::BTreeMap<u16, u8>,
        port1: Vec<u8>,
    }

    impl Bus for Board {
        fn read(&mut self, addr: u16) -> u8 {
            self.memory.get(&addr).copied().unwrap_or(0)
        }
        fn write(&mut self, addr: u16, value: u8) {
            self.memory.insert(addr, value);
        }
        fn port_out(&mut self, port: usize, value: u8) {
            if port == 1 {
                self.port1.push(value);
            }
        }
    }

    fn rom(parts: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0; 0x1000];
        for (at, code) in parts {
            rom[*at..*at + code.len()].copy_from_slice(code);
        }
        rom
    }

    /// Runs `code` until it jumps to itself (`SJMP $`); returns the chip, the board and the cycles.
    fn run(code: &[u8]) -> (Cpu, Board, u32) {
        let mut program = code.to_vec();
        program.extend([0x80, 0xFE]);
        let rom = rom(&[(0, &program)]);
        let (mut cpu, mut board, mut cycles) = (Cpu::new(), Board::default(), 0);
        while usize::from(cpu.pc) != code.len() {
            cycles += cpu.step(&rom, &mut board);
            assert!(cycles < 10_000, "does not end");
        }
        (cpu, board, cycles)
    }

    #[test]
    fn arithmetic_sets_the_flags_the_manual_gives() {
        // the manual's examples: ADD of $C3 and $AA, SUBB of $C9 and $54 with carry
        let (cpu, ..) = run(&[0x74, 0xC3, 0x24, 0xAA]);
        assert_eq!((cpu.acc(), cpu.psw() & 0xC4), (0x6D, 0x84));
        let (cpu, ..) = run(&[0xD3, 0x74, 0xC9, 0x94, 0x54]);
        assert_eq!((cpu.acc(), cpu.psw() & 0xC4), (0x74, 0x04));
        // 56 + 67 + 1 in decimal is 124
        let (cpu, ..) = run(&[0xD3, 0x74, 0x56, 0x34, 0x67, 0xD4]);
        assert_eq!((cpu.acc(), cpu.psw() & 0x80), (0x24, 0x80));
        // 80 * 160 = $3200, and 251 / 18 = 13 rest 17
        let (cpu, _, cycles) = run(&[0x74, 80, 0x75, 0xF0, 160, 0xA4]);
        assert_eq!((cpu.acc(), cpu.reg(B), cycles), (0, 0x32, 7));
        assert_eq!(cpu.psw() & 0x84, 0x04);
        let (cpu, ..) = run(&[0x74, 251, 0x75, 0xF0, 18, 0x84]);
        assert_eq!((cpu.acc(), cpu.reg(B)), (13, 17));
    }

    #[test]
    fn banks_bits_and_the_stack_share_the_internal_ram() {
        // bank 1's R2 is byte $0A; bit $7F is bit 7 of byte $2F
        let (cpu, ..) = run(&[
            0x75, 0xD0, 0x08, 0x7A, 0x55, 0xD2, 0x7F, 0xC0, 0x0A, 0xD0, 0xE0,
        ]);
        assert_eq!(cpu.peek(0x0A), Some(0x55));
        assert_eq!(cpu.peek(0x2F), Some(0x80));
        assert_eq!((cpu.acc(), cpu.reg(SP)), (0x55, 7));
    }

    #[test]
    fn external_memory_is_reached_through_the_data_pointer_or_port_2() {
        let (cpu, board, _) = run(&[
            0x90, 0xC1, 0x23, 0x74, 0x99, 0xF0, 0x75, 0xA0, 0xC1, 0x78, 0x24, 0xF2, 0xE4, 0xE0,
        ]);
        assert_eq!(board.memory[&0xC123], 0x99);
        assert_eq!(board.memory[&0xC124], 0x99);
        assert_eq!(cpu.acc(), 0x99);
    }

    #[test]
    fn a_wait_for_the_interrupt_pin_ends_before_the_handler_runs() {
        // SETB IT0; MOV IE,#$81; JB P3.2,$; then the handler returns behind the wait
        let rom = rom(&[
            (0, &[0x80, 0x1E]),
            (3, &[0x32]),
            (
                0x20,
                &[0xD2, 0x88, 0x75, 0xA8, 0x81, 0x20, 0xB2, 0xFD, 0x00],
            ),
        ]);
        let (mut cpu, mut board) = (Cpu::new(), Board::default());
        for _ in 0..10 {
            cpu.step(&rom, &mut board);
        }
        assert_eq!(cpu.pc, 0x25);
        cpu.set_interrupt(0, true);
        cpu.step(&rom, &mut board);
        assert_eq!(cpu.pc, 0x28);
        assert_eq!(cpu.step(&rom, &mut board), 2);
        assert_eq!(cpu.pc, 3);
        cpu.step(&rom, &mut board);
        assert_eq!(cpu.pc, 0x28);
        // the edge was used up
        cpu.step(&rom, &mut board);
        assert_eq!(cpu.pc, 0x29);
    }

    #[test]
    fn a_timer_reloads_and_interrupts_at_its_rate() {
        // timer 0 in mode 2, 100 cycles; its handler inverts P1.0
        let rom = rom(&[
            (0, &[0x80, 0x1E]),
            (0x0B, &[0xB2, 0x90, 0x32]),
            (
                0x20,
                &[
                    0x75, 0x89, 0x02, 0x75, 0x8C, 156, 0x75, 0x8A, 156, 0x75, 0xA8, 0x82, 0xD2,
                    0x8C, 0x80, 0xFE,
                ],
            ),
        ]);
        let (mut cpu, mut board, mut cycles) = (Cpu::new(), Board::default(), 0);
        while cycles < 10_000 {
            cycles += cpu.step(&rom, &mut board);
        }
        assert_eq!(board.port1.len(), 99);
        assert_eq!(board.port1[..3], [0xFE, 0xFF, 0xFE]);
    }

    #[test]
    fn a_high_priority_interrupt_breaks_into_a_low_one_only() {
        // both external interrupts by level; INT1 has the high priority
        let rom = rom(&[
            (0, &[0x80, 0x1E]),
            (3, &[0x80, 0xFE]),
            (0x13, &[0x80, 0xFE]),
            (0x20, &[0x75, 0xB8, 0x04, 0x75, 0xA8, 0x85, 0x80, 0xFE]),
        ]);
        let (mut cpu, mut board) = (Cpu::new(), Board::default());
        let mut run = |cpu: &mut Cpu| {
            for _ in 0..8 {
                cpu.step(&rom, &mut board);
            }
            cpu.pc
        };
        assert_eq!(run(&mut cpu), 0x26);
        cpu.set_interrupt(0, true);
        assert_eq!(run(&mut cpu), 0x03);
        cpu.set_interrupt(1, true);
        assert_eq!(run(&mut cpu), 0x13);
        assert_eq!(cpu.serving, [true, true]);
    }
}
