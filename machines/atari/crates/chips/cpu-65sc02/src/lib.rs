//! The 65SC02 core inside the Lynx's Mikey: the CMOS 6502 without the Rockwell bit instructions, `WAI` and `STP`.
//! Every bus cycle the chip makes is one call on the [`Bus`], so the machine times it.
//! Sources: the WDC W65C02S data sheet (instruction and cycle tables); Bruce Clark, "65C02 opcodes"
//! (<http://www.6502.org/tutorials/65c02opcodes.html>).
#![forbid(unsafe_code)]

mod table;

pub use table::{Mode, Op, TABLE, disassemble};

use serde::{Deserialize, Serialize};

pub trait Bus {
    fn read(&mut self, address: u16) -> u8;
    fn write(&mut self, address: u16, value: u8);
    /// A read of the program, opcode or operand, which memory may answer faster than other reads.
    fn fetch(&mut self, address: u16) -> u8 {
        self.read(address)
    }
    /// A cycle in which the CPU only works inside.
    fn idle(&mut self);
}

const C: u8 = 0x01;
const Z: u8 = 0x02;
const I: u8 = 0x04;
const D: u8 = 0x08;
const B: u8 = 0x10;
const U: u8 = 0x20;
const V: u8 = 0x40;
const N: u8 = 0x80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub p: u8,
}

impl Cpu {
    pub fn new() -> Self {
        Self {
            sp: 0xfd,
            p: U | I,
            ..Self::default()
        }
    }

    pub fn reset(&mut self, bus: &mut impl Bus) {
        self.p = (self.p | I | U) & !D;
        self.sp = 0xfd;
        self.pc = read_word(bus, 0xfffc);
    }

    /// Whether an interrupt request would be taken before the next instruction.
    pub fn irq_enabled(&self) -> bool {
        self.p & I == 0
    }

    /// Takes a maskable interrupt, if enabled.
    pub fn irq(&mut self, bus: &mut impl Bus) -> bool {
        if !self.irq_enabled() {
            return false;
        }
        bus.idle();
        bus.idle();
        self.enter(bus, 0xfffe, self.p & !B);
        true
    }

    pub fn nmi(&mut self, bus: &mut impl Bus) {
        bus.idle();
        bus.idle();
        self.enter(bus, 0xfffa, self.p & !B);
    }

    fn enter(&mut self, bus: &mut impl Bus, vector: u16, pushed: u8) {
        let [low, high] = self.pc.to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
        self.push(bus, pushed | U);
        self.p = (self.p | I) & !D;
        self.pc = read_word(bus, vector);
    }

    pub fn set_register(&mut self, name: &str, value: u64) -> Result<(), String> {
        let byte = || u8::try_from(value).map_err(|_| format!("{name} takes 8 bits"));
        match name.to_ascii_uppercase().as_str() {
            "A" => self.a = byte()?,
            "X" => self.x = byte()?,
            "Y" => self.y = byte()?,
            "SP" => self.sp = byte()?,
            "P" => self.p = byte()? | U,
            "PC" => self.pc = u16::try_from(value).map_err(|_| "PC takes 16 bits".to_string())?,
            _ => return Err(format!("unknown register {name:?}")),
        }
        Ok(())
    }

    fn push(&mut self, bus: &mut impl Bus, value: u8) {
        bus.write(0x100 | u16::from(self.sp), value);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pull(&mut self, bus: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x100 | u16::from(self.sp))
    }

    fn next(&mut self, bus: &mut impl Bus) -> u8 {
        let value = bus.fetch(self.pc);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    fn next_word(&mut self, bus: &mut impl Bus) -> u16 {
        u16::from_le_bytes([self.next(bus), self.next(bus)])
    }

    fn flags(&mut self, value: u8) -> u8 {
        self.p = self.p & !(N | Z) | (value & N) | if value == 0 { Z } else { 0 };
        value
    }

    fn set(&mut self, flag: u8, on: bool) {
        self.p = if on { self.p | flag } else { self.p & !flag };
    }

    /// The operand's address. `write` accesses always spend the cycle an index may need.
    fn address(&mut self, bus: &mut impl Bus, mode: Mode, write: bool) -> u16 {
        let indexed = |bus: &mut dyn FnMut(), base: u16, index: u8| {
            let address = base.wrapping_add(u16::from(index));
            if write || address & 0xff00 != base & 0xff00 {
                bus();
            }
            address
        };
        match mode {
            Mode::Zp => u16::from(self.next(bus)),
            Mode::ZpX | Mode::ZpY => {
                let base = self.next(bus);
                bus.idle();
                let index = if mode == Mode::ZpX { self.x } else { self.y };
                u16::from(base.wrapping_add(index))
            }
            Mode::Abs => self.next_word(bus),
            Mode::AbsX | Mode::AbsY => {
                let base = self.next_word(bus);
                let index = if mode == Mode::AbsX { self.x } else { self.y };
                indexed(&mut || bus.idle(), base, index)
            }
            Mode::IndX => {
                let pointer = self.next(bus).wrapping_add(self.x);
                bus.idle();
                read_zp_word(bus, pointer)
            }
            Mode::IndY => {
                let pointer = self.next(bus);
                let base = read_zp_word(bus, pointer);
                indexed(&mut || bus.idle(), base, self.y)
            }
            Mode::ZpInd => {
                let pointer = self.next(bus);
                read_zp_word(bus, pointer)
            }
            _ => unreachable!("mode {mode:?} has no address"),
        }
    }

    fn operand(&mut self, bus: &mut impl Bus, mode: Mode) -> u8 {
        if mode == Mode::Imm {
            self.next(bus)
        } else {
            let address = self.address(bus, mode, false);
            bus.read(address)
        }
    }

    fn compare(&mut self, register: u8, value: u8) {
        self.set(C, register >= value);
        self.flags(register.wrapping_sub(value));
    }

    fn add(&mut self, bus: &mut impl Bus, value: u8) {
        let carry = u16::from(self.p & C);
        if self.p & D == 0 {
            let sum = u16::from(self.a) + u16::from(value) + carry;
            self.set(V, !(self.a ^ value) & (self.a ^ sum as u8) & 0x80 != 0);
            self.set(C, sum > 0xff);
            self.a = self.flags(sum as u8);
        } else {
            let mut low = u16::from(self.a & 15) + u16::from(value & 15) + carry;
            if low > 9 {
                low += 6;
            }
            let mut sum = u16::from(self.a & 0xf0) + u16::from(value & 0xf0) + (low & 0x0f);
            if low > 0x0f {
                sum += 0x10;
            }
            self.set(V, !(self.a ^ value) & (self.a ^ sum as u8) & 0x80 != 0);
            if sum > 0x9f {
                sum += 0x60;
            }
            self.set(C, sum > 0xff);
            bus.idle();
            self.a = self.flags(sum as u8);
        }
    }

    fn subtract(&mut self, bus: &mut impl Bus, value: u8) {
        let borrow = i16::from(self.p & C == 0);
        let a = i16::from(self.a);
        let binary = a - i16::from(value) - borrow;
        self.set(V, (self.a ^ value) & (self.a ^ binary as u8) & 0x80 != 0);
        self.set(C, binary >= 0);
        let mut result = binary;
        if self.p & D != 0 {
            let low = (a & 15) - i16::from(value & 15) - borrow;
            if binary < 0 {
                result -= 0x60;
            }
            if low < 0 {
                result -= 6;
            }
            bus.idle();
        }
        self.a = self.flags(result as u8);
    }

    fn branch(&mut self, bus: &mut impl Bus, taken: bool) {
        let offset = self.next(bus) as i8;
        if taken {
            bus.idle();
            let target = self.pc.wrapping_add_signed(i16::from(offset));
            if target & 0xff00 != self.pc & 0xff00 {
                bus.idle();
            }
            self.pc = target;
        }
    }

    fn modify(&mut self, bus: &mut impl Bus, mode: Mode, change: impl Fn(&mut Self, u8) -> u8) {
        if mode == Mode::Acc {
            bus.idle();
            self.a = change(self, self.a);
            return;
        }
        // shifts at abs,X spend the index cycle only across a page; INC and DEC always do
        let address = self.address(bus, mode, false);
        let value = bus.read(address);
        bus.idle();
        let result = change(self, value);
        bus.write(address, result);
    }

    /// Runs one instruction.
    pub fn step(&mut self, bus: &mut impl Bus) {
        let opcode = bus.fetch(self.pc);
        self.pc = self.pc.wrapping_add(1);
        let (op, mode) = TABLE[usize::from(opcode)];
        use Op::*;
        match op {
            Lda => {
                let v = self.operand(bus, mode);
                self.a = self.flags(v);
            }
            Ldx => {
                let v = self.operand(bus, mode);
                self.x = self.flags(v);
            }
            Ldy => {
                let v = self.operand(bus, mode);
                self.y = self.flags(v);
            }
            Sta | Stx | Sty | Stz => {
                let address = self.address(bus, mode, true);
                let value = match op {
                    Sta => self.a,
                    Stx => self.x,
                    Sty => self.y,
                    _ => 0,
                };
                bus.write(address, value);
            }
            Ora => {
                let v = self.operand(bus, mode);
                self.a = self.flags(self.a | v);
            }
            And => {
                let v = self.operand(bus, mode);
                self.a = self.flags(self.a & v);
            }
            Eor => {
                let v = self.operand(bus, mode);
                self.a = self.flags(self.a ^ v);
            }
            Adc => {
                let v = self.operand(bus, mode);
                self.add(bus, v);
            }
            Sbc => {
                let v = self.operand(bus, mode);
                self.subtract(bus, v);
            }
            Cmp => {
                let v = self.operand(bus, mode);
                self.compare(self.a, v);
            }
            Cpx => {
                let v = self.operand(bus, mode);
                self.compare(self.x, v);
            }
            Cpy => {
                let v = self.operand(bus, mode);
                self.compare(self.y, v);
            }
            Bit => {
                let v = self.operand(bus, mode);
                // the immediate form has no memory bits to copy
                if mode != Mode::Imm {
                    self.p = self.p & !(N | V) | (v & (N | V));
                }
                self.set(Z, self.a & v == 0);
            }
            Tsb | Trb => {
                let a = self.a;
                self.modify(bus, mode, |cpu, v| {
                    cpu.set(Z, a & v == 0);
                    if op == Tsb { v | a } else { v & !a }
                });
            }
            Asl => self.modify(bus, mode, |cpu, v| {
                cpu.set(C, v & 0x80 != 0);
                cpu.flags(v << 1)
            }),
            Lsr => self.modify(bus, mode, |cpu, v| {
                cpu.set(C, v & 1 != 0);
                cpu.flags(v >> 1)
            }),
            Rol => self.modify(bus, mode, |cpu, v| {
                let carry = cpu.p & C;
                cpu.set(C, v & 0x80 != 0);
                cpu.flags(v << 1 | carry)
            }),
            Ror => self.modify(bus, mode, |cpu, v| {
                let carry = cpu.p & C;
                cpu.set(C, v & 1 != 0);
                cpu.flags(v >> 1 | carry << 7)
            }),
            Inc => self.modify(bus, mode, |cpu, v| cpu.flags(v.wrapping_add(1))),
            Dec => self.modify(bus, mode, |cpu, v| cpu.flags(v.wrapping_sub(1))),
            Inx | Dex | Iny | Dey | Tax | Txa | Tay | Tya | Tsx | Txs | Clc | Sec | Cli | Sei
            | Clv | Cld | Sed => {
                bus.idle();
                match op {
                    Inx => self.x = self.flags(self.x.wrapping_add(1)),
                    Dex => self.x = self.flags(self.x.wrapping_sub(1)),
                    Iny => self.y = self.flags(self.y.wrapping_add(1)),
                    Dey => self.y = self.flags(self.y.wrapping_sub(1)),
                    Tax => self.x = self.flags(self.a),
                    Txa => self.a = self.flags(self.x),
                    Tay => self.y = self.flags(self.a),
                    Tya => self.a = self.flags(self.y),
                    Tsx => self.x = self.flags(self.sp),
                    Txs => self.sp = self.x,
                    Clc => self.p &= !C,
                    Sec => self.p |= C,
                    Cli => self.p &= !I,
                    Sei => self.p |= I,
                    Clv => self.p &= !V,
                    Cld => self.p &= !D,
                    _ => self.p |= D,
                }
            }
            Pha | Phx | Phy | Php => {
                bus.idle();
                let value = match op {
                    Pha => self.a,
                    Phx => self.x,
                    Phy => self.y,
                    _ => self.p | B | U,
                };
                self.push(bus, value);
            }
            Pla | Plx | Ply | Plp => {
                bus.idle();
                bus.idle();
                let value = self.pull(bus);
                match op {
                    Pla => self.a = self.flags(value),
                    Plx => self.x = self.flags(value),
                    Ply => self.y = self.flags(value),
                    _ => self.p = value & !B | U,
                }
            }
            Bpl => self.branch(bus, self.p & N == 0),
            Bmi => self.branch(bus, self.p & N != 0),
            Bvc => self.branch(bus, self.p & V == 0),
            Bvs => self.branch(bus, self.p & V != 0),
            Bcc => self.branch(bus, self.p & C == 0),
            Bcs => self.branch(bus, self.p & C != 0),
            Bne => self.branch(bus, self.p & Z == 0),
            Beq => self.branch(bus, self.p & Z != 0),
            Bra => self.branch(bus, true),
            Jmp => {
                let target = self.next_word(bus);
                self.pc = match mode {
                    Mode::Abs => target,
                    Mode::Ind => {
                        bus.idle();
                        read_word(bus, target)
                    }
                    _ => {
                        bus.idle();
                        read_word(bus, target.wrapping_add(u16::from(self.x)))
                    }
                };
            }
            Jsr => {
                let low = self.next(bus);
                bus.idle();
                let [return_low, return_high] = self.pc.to_le_bytes();
                self.push(bus, return_high);
                self.push(bus, return_low);
                let high = self.next(bus);
                self.pc = u16::from_le_bytes([low, high]);
            }
            Rts => {
                bus.idle();
                bus.idle();
                let low = self.pull(bus);
                let high = self.pull(bus);
                bus.idle();
                self.pc = u16::from_le_bytes([low, high]).wrapping_add(1);
            }
            Rti => {
                bus.idle();
                bus.idle();
                self.p = self.pull(bus) & !B | U;
                let low = self.pull(bus);
                let high = self.pull(bus);
                self.pc = u16::from_le_bytes([low, high]);
            }
            Brk => {
                self.next(bus);
                self.enter(bus, 0xfffe, self.p | B);
            }
            // the unused opcodes do nothing, in as many bytes and cycles as the chip takes
            Nop => match (mode, opcode) {
                (Mode::Implied, 0xea) => bus.idle(),
                (Mode::Implied, _) => {}
                (Mode::Abs, 0x5c) => {
                    self.next_word(bus);
                    for _ in 0..5 {
                        bus.idle();
                    }
                }
                _ => {
                    self.operand(bus, mode);
                }
            },
        }
    }
}

fn read_word(bus: &mut impl Bus, address: u16) -> u16 {
    u16::from_le_bytes([bus.read(address), bus.read(address.wrapping_add(1))])
}

fn read_zp_word(bus: &mut impl Bus, pointer: u8) -> u16 {
    u16::from_le_bytes([
        bus.read(u16::from(pointer)),
        bus.read(u16::from(pointer.wrapping_add(1))),
    ])
}
