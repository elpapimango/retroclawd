//! The instructions and the timers.

use crate::*;

impl Cpu {
    pub(crate) fn fetch(&mut self, rom: &[u8]) -> u8 {
        let byte = rom.get(usize::from(self.pc)).copied().unwrap_or(0xFF);
        self.pc = self.pc.wrapping_add(1);
        byte
    }

    /// The address of register `n` of the bank in use.
    fn register(&self, n: u8) -> u8 {
        self.reg(PSW) & 0x18 | n & 7
    }

    /// The internal RAM as `@Ri` and the stack reach it; this chip has nothing above 128 bytes.
    fn indirect(&self, addr: u8) -> u8 {
        self.peek(addr).unwrap_or(0xFF)
    }

    fn set_indirect(&mut self, addr: u8, value: u8) {
        if let Some(byte) = self.ram.get_mut(usize::from(addr)) {
            *byte = value;
        }
    }

    pub(crate) fn push(&mut self, value: u8) {
        let sp = self.reg(SP).wrapping_add(1);
        *self.reg_mut(SP) = sp;
        self.set_indirect(sp, value);
    }

    fn pop(&mut self) -> u8 {
        let sp = self.reg(SP);
        *self.reg_mut(SP) = sp.wrapping_sub(1);
        self.indirect(sp)
    }

    /// A direct byte. An instruction that changes it reads the latch of a port, every other one the pins.
    fn direct<X: Bus>(&self, addr: u8, latch: bool, bus: &mut X) -> u8 {
        match addr {
            0..=0x7F => self.ram[usize::from(addr)],
            PSW => self.psw(),
            0x80 | 0x90 | 0xA0 | P3 if !latch => {
                let port = usize::from(addr >> 4 & 3);
                let mut pins = self.reg(addr) & bus.port_in(port);
                if addr == P3 {
                    // the interrupt pins
                    pins &= !(u8::from(self.active[0]) << 2 | u8::from(self.active[1]) << 3);
                }
                pins
            }
            _ => self.reg(addr),
        }
    }

    fn set_direct<X: Bus>(&mut self, addr: u8, value: u8, bus: &mut X) {
        if let Some(byte) = self.ram.get_mut(usize::from(addr)) {
            *byte = value;
            return;
        }
        *self.reg_mut(addr) = value;
        match addr {
            0x80 | 0x90 | 0xA0 | P3 => bus.port_out(usize::from(addr >> 4 & 3), value),
            IE | IP => self.touched = true,
            // a flag of a pin that counts by level follows the pin
            TCON => {
                for pin in 0..2 {
                    if value & (1 << (2 * pin)) == 0 {
                        self.set_interrupt(pin, self.active[pin]);
                    }
                }
            }
            _ => {}
        }
    }

    /// The byte that holds a bit, and the bit's mask.
    fn bit_place(bit: u8) -> (u8, u8) {
        let byte = if bit < 0x80 {
            0x20 + (bit >> 3)
        } else {
            bit & 0xF8
        };
        (byte, 1 << (bit & 7))
    }

    fn bit<X: Bus>(&self, bit: u8, latch: bool, bus: &mut X) -> bool {
        let (byte, mask) = Self::bit_place(bit);
        self.direct(byte, latch, bus) & mask != 0
    }

    fn set_bit<X: Bus>(&mut self, bit: u8, on: bool, bus: &mut X) {
        let (byte, mask) = Self::bit_place(bit);
        let old = self.direct(byte, true, bus);
        self.set_direct(byte, if on { old | mask } else { old & !mask }, bus);
    }

    fn carry(&self) -> bool {
        self.reg(PSW) & CARRY != 0
    }

    fn set_flags(&mut self, mask: u8, flags: u8) {
        let psw = self.reg_mut(PSW);
        *psw = *psw & !mask | flags;
    }

    fn set_carry(&mut self, on: bool) {
        self.set_flags(CARRY, if on { CARRY } else { 0 });
    }

    fn set_acc(&mut self, value: u8) {
        *self.reg_mut(ACC) = value;
    }

    fn dptr(&self) -> u16 {
        u16::from_be_bytes([self.reg(DPH), self.reg(DPL)])
    }

    fn set_dptr(&mut self, value: u16) {
        [*self.reg_mut(DPH), *self.reg_mut(DPL)] = value.to_be_bytes();
    }

    fn jump_if(&mut self, condition: bool, rom: &[u8]) {
        let by = self.fetch(rom) as i8;
        if condition {
            self.pc = self.pc.wrapping_add_signed(i16::from(by));
        }
    }

    fn call(&mut self, to: u16) {
        let [low, high] = self.pc.to_le_bytes();
        self.push(low);
        self.push(high);
        self.pc = to;
    }

    fn ret(&mut self) {
        let high = self.pop();
        self.pc = u16::from_be_bytes([high, self.pop()]);
    }

    fn add(&mut self, value: u8, carry: bool) {
        let (a, c) = (self.acc(), u8::from(carry));
        let sum = u16::from(a) + u16::from(value) + u16::from(c);
        let result = sum as u8;
        let mut flags = if sum > 0xFF { CARRY } else { 0 };
        if (a & 15) + (value & 15) + c > 15 {
            flags |= AUX;
        }
        if (a ^ result) & (value ^ result) & 0x80 != 0 {
            flags |= OVERFLOW;
        }
        self.set_flags(CARRY | AUX | OVERFLOW, flags);
        self.set_acc(result);
    }

    fn subtract(&mut self, value: u8) {
        let (a, c) = (self.acc(), u8::from(self.carry()));
        let result = a.wrapping_sub(value).wrapping_sub(c);
        let mut flags = 0;
        if u16::from(a) < u16::from(value) + u16::from(c) {
            flags |= CARRY;
        }
        if a & 15 < (value & 15) + c {
            flags |= AUX;
        }
        if (a ^ value) & (a ^ result) & 0x80 != 0 {
            flags |= OVERFLOW;
        }
        self.set_flags(CARRY | AUX | OVERFLOW, flags);
        self.set_acc(result);
    }

    fn decimal_adjust(&mut self) {
        let mut a = u16::from(self.acc());
        if a & 15 > 9 || self.reg(PSW) & AUX != 0 {
            a += 6;
        }
        if a > 0x9F || self.carry() {
            a += 0x60;
        }
        if a > 0xFF {
            self.set_carry(true);
        }
        self.set_acc(a as u8);
    }

    /// The operand the low half of an opcode names from 5 on: a direct byte, `@R0`, `@R1` or `R0` to `R7`.
    fn place(&mut self, op: u8, rom: &[u8]) -> Place {
        match op & 15 {
            5 => Place::Direct(self.fetch(rom)),
            n @ (6 | 7) => Place::Internal(self.ram[usize::from(self.register(n & 1))]),
            n => Place::Internal(self.register(n)),
        }
    }

    fn load<X: Bus>(&self, place: Place, latch: bool, bus: &mut X) -> u8 {
        match place {
            Place::Direct(addr) => self.direct(addr, latch, bus),
            Place::Internal(addr) => self.indirect(addr),
        }
    }

    fn store<X: Bus>(&mut self, place: Place, value: u8, bus: &mut X) {
        match place {
            Place::Direct(addr) => self.set_direct(addr, value, bus),
            Place::Internal(addr) => self.set_indirect(addr, value),
        }
    }

    /// The second operand of an arithmetic or logic instruction: a constant for column 4.
    fn operand<X: Bus>(&mut self, op: u8, rom: &[u8], bus: &mut X) -> u8 {
        if op & 15 == 4 {
            return self.fetch(rom);
        }
        let place = self.place(op, rom);
        self.load(place, false, bus)
    }

    pub(crate) fn execute<X: Bus>(&mut self, op: u8, rom: &[u8], bus: &mut X) {
        self.touched = false;
        let a = self.acc();
        match (op >> 4, op & 15) {
            // AJMP, ACALL: within the 2 KB of the next instruction
            (row, 1) => {
                let low = self.fetch(rom);
                let to = self.pc & 0xF800 | u16::from(row >> 1) << 8 | u16::from(low);
                if row & 1 == 0 {
                    self.pc = to;
                } else {
                    self.call(to);
                }
            }
            (row @ 0..=3, 0) if row != 0 => {
                // JBC, JB, JNB
                let bit = self.fetch(rom);
                let set = self.bit(bit, row == 1, bus);
                if row == 1 && set {
                    self.set_bit(bit, false, bus);
                }
                self.jump_if(set == (row != 3), rom);
            }
            (4, 0) => self.jump_if(self.carry(), rom),
            (5, 0) => self.jump_if(!self.carry(), rom),
            (6, 0) => self.jump_if(a == 0, rom),
            (7, 0) => self.jump_if(a != 0, rom),
            (8, 0) => self.jump_if(true, rom),
            (row @ (0 | 1), 2) => {
                // LJMP, LCALL
                let high = self.fetch(rom);
                let to = u16::from_be_bytes([high, self.fetch(rom)]);
                if row == 0 {
                    self.pc = to;
                } else {
                    self.call(to);
                }
            }
            (2, 2) => self.ret(),
            (3, 2) => {
                self.ret();
                let level = usize::from(self.serving[1]);
                self.serving[level] = false;
            }
            (7, 3) => self.pc = self.dptr().wrapping_add(u16::from(a)),
            // the rotations
            (0, 3) => self.set_acc(a.rotate_right(1)),
            (2, 3) => self.set_acc(a.rotate_left(1)),
            (1, 3) => {
                self.set_acc(a >> 1 | u8::from(self.carry()) << 7);
                self.set_carry(a & 1 != 0);
            }
            (3, 3) => {
                self.set_acc(a << 1 | u8::from(self.carry()));
                self.set_carry(a & 0x80 != 0);
            }
            (row @ (0 | 1), column) if column >= 4 => {
                // INC, DEC
                let by = if row == 0 { 1 } else { 0xFF };
                if column == 4 {
                    self.set_acc(a.wrapping_add(by));
                } else {
                    let place = self.place(op, rom);
                    let value = self.load(place, true, bus);
                    self.store(place, value.wrapping_add(by), bus);
                }
            }
            (row @ (2 | 3), 4..) => {
                let value = self.operand(op, rom, bus);
                self.add(value, row == 3 && self.carry());
            }
            (9, 4..) => {
                let value = self.operand(op, rom, bus);
                self.subtract(value);
            }
            (row @ 4..=6, column) => {
                // ORL, ANL, XRL
                let logic = |x: u8, y: u8| match row {
                    4 => x | y,
                    5 => x & y,
                    _ => x ^ y,
                };
                if column < 4 {
                    let addr = self.fetch(rom);
                    let with = if column == 2 { a } else { self.fetch(rom) };
                    let value = logic(self.direct(addr, true, bus), with);
                    self.set_direct(addr, value, bus);
                } else {
                    let value = self.operand(op, rom, bus);
                    self.set_acc(logic(a, value));
                }
            }
            (7, 4) => {
                let value = self.fetch(rom);
                self.set_acc(value);
            }
            (7, 5..) => {
                let place = self.place(op, rom);
                let value = self.fetch(rom);
                self.store(place, value, bus);
            }
            (8, 5) => {
                // the source comes first
                let from = self.fetch(rom);
                let value = self.direct(from, false, bus);
                let to = self.fetch(rom);
                self.set_direct(to, value, bus);
            }
            (8, 6..) => {
                let to = self.fetch(rom);
                let from = self.place(op, rom);
                let value = self.load(from, false, bus);
                self.set_direct(to, value, bus);
            }
            (0xA, 6..) => {
                let from = self.fetch(rom);
                let value = self.direct(from, false, bus);
                let to = self.place(op, rom);
                self.store(to, value, bus);
            }
            (0xE, 5..) => {
                let value = self.operand(op, rom, bus);
                self.set_acc(value);
            }
            (0xF, 5..) => {
                let to = self.place(op, rom);
                self.store(to, a, bus);
            }
            (9, 0) => {
                let high = self.fetch(rom);
                let value = u16::from_be_bytes([high, self.fetch(rom)]);
                self.set_dptr(value);
            }
            (0xA, 3) => self.set_dptr(self.dptr().wrapping_add(1)),
            (row @ (8 | 9), 3) => {
                // MOVC
                let base = if row == 8 { self.pc } else { self.dptr() };
                let at = usize::from(base.wrapping_add(u16::from(a)));
                self.set_acc(rom.get(at).copied().unwrap_or(0xFF));
            }
            (row @ (0xE | 0xF), 0 | 2 | 3) => {
                // MOVX
                let addr = match op & 15 {
                    0 => self.dptr(),
                    n => {
                        let low = self.ram[usize::from(self.register(n & 1))];
                        u16::from_be_bytes([self.reg(0xA0), low])
                    }
                };
                if row == 0xE {
                    let value = bus.read(addr);
                    self.set_acc(value);
                } else {
                    bus.write(addr, a);
                }
            }
            (0xE, 4) => self.set_acc(0),
            (0xF, 4) => self.set_acc(!a),
            // the carry with a bit
            (row @ (7..=0xB), 0 | 2) => {
                let bit = self.fetch(rom);
                match (row, op & 15) {
                    (9, _) => self.set_bit(bit, self.carry(), bus),
                    (0xB, 2) => {
                        let old = self.bit(bit, true, bus);
                        self.set_bit(bit, !old, bus);
                    }
                    _ => {
                        let value = self.bit(bit, false, bus);
                        let carry = self.carry();
                        self.set_carry(match (row, op & 15) {
                            (7, _) => carry | value,
                            (8, _) => carry & value,
                            (0xA, 0) => carry | !value,
                            (0xB, 0) => carry & !value,
                            _ => value,
                        });
                    }
                }
            }
            (0xB, 3) => self.set_carry(!self.carry()),
            (row @ (0xC | 0xD), 2) => {
                let bit = self.fetch(rom);
                self.set_bit(bit, row == 0xD, bus);
            }
            (row @ (0xC | 0xD), 3) => self.set_carry(row == 0xD),
            (8, 4) => {
                let by = self.reg(B);
                self.set_flags(CARRY | OVERFLOW, if by == 0 { OVERFLOW } else { 0 });
                if let (Some(quotient), Some(rest)) = (a.checked_div(by), a.checked_rem(by)) {
                    self.set_acc(quotient);
                    *self.reg_mut(B) = rest;
                }
            }
            (0xA, 4) => {
                let product = u16::from(a) * u16::from(self.reg(B));
                let [low, high] = product.to_le_bytes();
                self.set_acc(low);
                *self.reg_mut(B) = high;
                self.set_flags(CARRY | OVERFLOW, if high != 0 { OVERFLOW } else { 0 });
            }
            (0xB, 4..) => {
                // CJNE
                let left = match op & 15 {
                    4 | 5 => a,
                    _ => {
                        let place = self.place(op, rom);
                        self.load(place, false, bus)
                    }
                };
                let mut right = self.fetch(rom);
                if op == 0xB5 {
                    right = self.direct(right, false, bus);
                }
                self.set_carry(left < right);
                self.jump_if(left != right, rom);
            }
            (0xC, 0) => {
                let addr = self.fetch(rom);
                let value = self.direct(addr, false, bus);
                self.push(value);
            }
            (0xD, 0) => {
                let addr = self.fetch(rom);
                let value = self.pop();
                self.set_direct(addr, value, bus);
            }
            (0xC, 4) => self.set_acc(a.rotate_left(4)),
            (0xD, 4) => self.decimal_adjust(),
            (0xD, 6 | 7) => {
                // XCHD: the low halves
                let place = self.place(op, rom);
                let value = self.load(place, false, bus);
                self.store(place, value & 0xF0 | a & 15, bus);
                self.set_acc(a & 0xF0 | value & 15);
            }
            (0xC, 5..) => {
                let place = self.place(op, rom);
                let value = self.load(place, true, bus);
                self.store(place, a, bus);
                self.set_acc(value);
            }
            (0xD, 5..) => {
                // DJNZ
                let place = self.place(op, rom);
                let value = self.load(place, true, bus).wrapping_sub(1);
                self.store(place, value, bus);
                self.jump_if(value != 0, rom);
            }
            // NOP, and $A5, which is not an instruction
            _ => {}
        }
    }

    /// Lets the timers count for some machine cycles. Counting pins T0 and T1 is left out: nothing is on them here.
    pub(crate) fn run_timers(&mut self, cycles: u32) {
        if self.reg(TCON) & 0x50 == 0 {
            return;
        }
        for _ in 0..cycles {
            let modes = [self.reg(TMOD) & 3, self.reg(TMOD) >> 4 & 3];
            for timer in 0..2 {
                if self.counts(timer, modes[0]) && self.count(timer, modes[timer]) {
                    // with timer 0 in mode 3, timer 1 has no flag of its own
                    if timer == 0 || modes[0] != 3 {
                        *self.reg_mut(TCON) |= 0x20 << (2 * timer);
                    }
                }
            }
            // mode 3 makes timer 0's high half a timer with timer 1's run bit and flag
            if modes[0] == 3 && self.reg(TCON) & 0x40 != 0 {
                let high = self.reg_mut(TH0);
                *high = high.wrapping_add(1);
                if *high == 0 {
                    *self.reg_mut(TCON) |= 0x80;
                }
            }
        }
    }

    /// Whether a timer runs: its run bit is set, it counts cycles, and its gate is off or its interrupt pin high.
    fn counts(&self, timer: usize, mode0: u8) -> bool {
        let control = self.reg(TMOD) >> (4 * timer);
        if timer == 1 && mode0 == 3 {
            return true;
        }
        self.reg(TCON) & 0x10 << (2 * timer) != 0
            && control & 4 == 0
            && (control & 8 == 0 || !self.active[timer])
    }

    /// Counts once; `true` when the timer ran over.
    fn count(&mut self, timer: usize, mode: u8) -> bool {
        let (low, high) = ([TL0, TL1][timer], [TH0, TH1][timer]);
        let count = self.reg(low).wrapping_add(1);
        match mode {
            0 => {
                // 13 bits: five in the low half
                *self.reg_mut(low) = count & 0x1F;
                if count & 0x1F != 0 {
                    return false;
                }
            }
            1 => {
                *self.reg_mut(low) = count;
                if count != 0 {
                    return false;
                }
            }
            2 => {
                *self.reg_mut(low) = if count == 0 { self.reg(high) } else { count };
                return count == 0;
            }
            _ if timer == 0 => {
                *self.reg_mut(low) = count;
                return count == 0;
            }
            // timer 1 stands still in mode 3
            _ => return false,
        }
        let carried = self.reg(high).wrapping_add(1);
        *self.reg_mut(high) = carried;
        carried == 0
    }
}

/// Where an operand is.
#[derive(Clone, Copy)]
enum Place {
    /// A direct address: the internal RAM or a special function register.
    Direct(u8),
    /// The internal RAM.
    Internal(u8),
}
