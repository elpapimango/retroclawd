//! MOS/CSG 8520 complex interface adapter, as used twice in the Amiga: two 8-bit ports with direction registers, timers A and B, a 24-bit
//! time-of-day counter with alarm, an 8-bit serial shift register and the interrupt control register.
//!
//! Behaviour is from the Amiga Hardware Reference Manual, appendix F (facts C1-C16 in `machines/amiga/docs/hardware-facts.md`).
//! Where the manual is silent the choice is marked `[H?]` in the doc comment and in the facts file, and is confirmed against a
//! reference by a probe before anything depends on it.
//!
//! The chip knows no clock: the machine calls [`Cia::tick`] once per E clock (one tenth of the CPU clock), [`Cia::tod_pulse`] for each
//! rising edge on the TOD pin and [`Cia::cnt_edge`] for each rising edge on CNT.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Register numbers (RS3-RS0).
pub mod reg {
    pub const PRA: u8 = 0x0;
    pub const PRB: u8 = 0x1;
    pub const DDRA: u8 = 0x2;
    pub const DDRB: u8 = 0x3;
    pub const TALO: u8 = 0x4;
    pub const TAHI: u8 = 0x5;
    pub const TBLO: u8 = 0x6;
    pub const TBHI: u8 = 0x7;
    pub const TODLO: u8 = 0x8;
    pub const TODMID: u8 = 0x9;
    pub const TODHI: u8 = 0xA;
    pub const SDR: u8 = 0xC;
    pub const ICR: u8 = 0xD;
    pub const CRA: u8 = 0xE;
    pub const CRB: u8 = 0xF;
}

/// Interrupt control register bits (read and mask).
pub mod icr {
    pub const TA: u8 = 0x01;
    pub const TB: u8 = 0x02;
    pub const ALARM: u8 = 0x04;
    pub const SP: u8 = 0x08;
    pub const FLAG: u8 = 0x10;
    /// Read only: an enabled interrupt is pending (the IRQ pin is low).
    pub const IR: u8 = 0x80;
}

const START: u8 = 0x01;
const PBON: u8 = 0x02;
const OUTMODE_TOGGLE: u8 = 0x04;
const ONE_SHOT: u8 = 0x08;
const LOAD: u8 = 0x10;
const CRA_INMODE_CNT: u8 = 0x20;
const CRA_SPMODE_OUT: u8 = 0x40;
const CRB_ALARM: u8 = 0x80;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Timer {
    counter: u16,
    latch: u16,
    /// The timer output (toggle mode), set high when the timer starts.
    toggle: bool,
    /// The one-cycle pulse output for the cycle after an underflow.
    pulse: bool,
}

impl Timer {
    fn new() -> Self {
        Self {
            counter: 0xFFFF,
            latch: 0xFFFF,
            toggle: false,
            pulse: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cia {
    pra: u8,
    prb: u8,
    ddra: u8,
    ddrb: u8,
    a: Timer,
    b: Timer,
    cra: u8,
    crb: u8,
    tod: u32,
    alarm: u32,
    tod_latch: Option<u32>,
    /// TOD stops when the time is written and restarts on the write of its least significant byte.
    tod_stopped: bool,
    sdr: u8,
    shift: u8,
    /// Output mode: Timer A underflows left before the byte is out (two per CNT pulse, sixteen for a byte); 0 when idle.
    out_left: u8,
    in_bits: u8,
    sp_level: bool,
    cnt_level: bool,
    flag_level: bool,
    icr_data: u8,
    icr_mask: u8,
    ext_a: u8,
    ext_b: u8,
}

impl Default for Cia {
    fn default() -> Self {
        Self::new()
    }
}

impl Cia {
    /// Ports, timers and interrupt state, for the debugger's dumps.
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("pra", self.pra.into()),
            ("prb", self.prb.into()),
            ("ddra", self.ddra.into()),
            ("ddrb", self.ddrb.into()),
            ("cra", self.cra.into()),
            ("crb", self.crb.into()),
            ("timer_a", self.a.counter.into()),
            ("latch_a", self.a.latch.into()),
            ("timer_b", self.b.counter.into()),
            ("latch_b", self.b.latch.into()),
            ("tod", self.tod.into()),
            ("irq_mask", self.icr_mask.into()),
            ("irq_data", self.icr_data.into()),
        ]
    }

    /// A chip as left by the reset pin: ports inputs, control registers zero, timer latches all ones, the rest zero (fact C15).
    #[must_use]
    pub fn new() -> Self {
        Self {
            pra: 0,
            prb: 0,
            ddra: 0,
            ddrb: 0,
            a: Timer::new(),
            b: Timer::new(),
            cra: 0,
            crb: 0,
            tod: 0,
            alarm: 0,
            tod_latch: None,
            tod_stopped: false,
            sdr: 0,
            shift: 0,
            out_left: 0,
            in_bits: 0,
            sp_level: true,
            cnt_level: true,
            flag_level: true,
            icr_data: 0,
            icr_mask: 0,
            ext_a: 0xFF,
            ext_b: 0xFF,
        }
    }

    /// Sets the levels the outside world puts on port A and B pins (an input pin reads as this; passive pull-ups make an unconnected pin 1).
    pub fn set_port_inputs(&mut self, a: u8, b: u8) {
        self.ext_a = a;
        self.ext_b = b;
    }

    /// The pins port A drives: `(level, driven)`, where `driven` has a 1 for each pin set as an output.
    #[must_use]
    pub fn port_a_output(&self) -> (u8, u8) {
        (self.pra, self.ddra)
    }

    /// The pins port B drives, timer outputs included (PB6 and PB7 become outputs while the timer's PBON bit is set).
    #[must_use]
    pub fn port_b_output(&self) -> (u8, u8) {
        let mut level = self.prb;
        let mut driven = self.ddrb;
        for (timer, ctl, bit) in [(&self.a, self.cra, 0x40u8), (&self.b, self.crb, 0x80u8)] {
            if ctl & PBON != 0 {
                driven |= bit;
                let out = if ctl & OUTMODE_TOGGLE != 0 {
                    timer.toggle
                } else {
                    timer.pulse
                };
                level = if out { level | bit } else { level & !bit };
            }
        }
        (level, driven)
    }

    fn pins_a(&self) -> u8 {
        (self.pra & self.ddra) | (self.ext_a & !self.ddra)
    }

    fn pins_b(&self) -> u8 {
        let (level, driven) = self.port_b_output();
        (level & driven) | (self.ext_b & !driven)
    }

    /// The IRQ pin is low (an enabled interrupt is pending).
    #[must_use]
    pub fn dump(&self) -> String {
        format!(
            "CRA {:02X} CRB {:02X} TA {:04X}/{:04X} TB {:04X}/{:04X} ICRdata {:02X} mask {:02X} tod {:06X} alarm {:06X} stopped {}",
            self.cra,
            self.crb,
            self.a.counter,
            self.a.latch,
            self.b.counter,
            self.b.latch,
            self.icr_data,
            self.icr_mask,
            self.tod,
            self.alarm,
            self.tod_stopped
        )
    }

    pub fn irq(&self) -> bool {
        self.icr_data & self.icr_mask & 0x1F != 0
    }

    /// The SP pin level the chip drives while the serial port is in output mode (high otherwise).
    #[must_use]
    pub fn sp(&self) -> bool {
        self.sp_level
    }

    /// CRA bit 6: the serial port drives SP (output mode); the keyboard handshake is this bit rising and falling.
    #[must_use]
    pub fn spmode_out(&self) -> bool {
        self.cra & CRA_SPMODE_OUT != 0
    }

    /// The CNT pin level the chip drives in output mode.
    #[must_use]
    pub fn cnt(&self) -> bool {
        self.cnt_level
    }

    pub fn read(&mut self, r: u8) -> u8 {
        match r & 0xF {
            reg::PRA => self.pins_a(),
            reg::PRB => self.pins_b(),
            reg::DDRA => self.ddra,
            reg::DDRB => self.ddrb,
            reg::TALO => self.a.counter as u8,
            reg::TAHI => (self.a.counter >> 8) as u8,
            reg::TBLO => self.b.counter as u8,
            reg::TBHI => (self.b.counter >> 8) as u8,
            reg::TODLO => {
                let v = self.tod_latch.take().unwrap_or(self.tod);
                v as u8
            }
            reg::TODMID => (self.tod_latch.unwrap_or(self.tod) >> 8) as u8,
            reg::TODHI => {
                let v = self.tod;
                self.tod_latch = Some(v);
                (v >> 16) as u8
            }
            reg::SDR => self.sdr,
            reg::ICR => {
                let ir = if self.irq() { icr::IR } else { 0 };
                let v = (self.icr_data & 0x1F) | ir;
                self.icr_data = 0;
                v
            }
            reg::CRA => self.cra & !LOAD,
            reg::CRB => self.crb & !LOAD,
            _ => 0,
        }
    }

    pub fn write(&mut self, r: u8, v: u8) {
        match r & 0xF {
            reg::PRA => self.pra = v,
            reg::PRB => self.prb = v,
            reg::DDRA => self.ddra = v,
            reg::DDRB => self.ddrb = v,
            reg::TALO => self.a.latch = (self.a.latch & 0xFF00) | u16::from(v),
            reg::TAHI => {
                self.a.latch = (self.a.latch & 0x00FF) | (u16::from(v) << 8);
                Self::after_high_write(&mut self.a, &mut self.cra);
            }
            reg::TBLO => self.b.latch = (self.b.latch & 0xFF00) | u16::from(v),
            reg::TBHI => {
                self.b.latch = (self.b.latch & 0x00FF) | (u16::from(v) << 8);
                Self::after_high_write(&mut self.b, &mut self.crb);
            }
            reg::TODLO | reg::TODMID | reg::TODHI => self.write_tod(r & 0xF, v),
            reg::SDR => {
                self.sdr = v;
                if self.cra & CRA_SPMODE_OUT != 0 {
                    self.shift = v;
                    self.out_left = 16;
                }
            }
            reg::ICR => {
                let bits = v & 0x1F;
                if v & 0x80 != 0 {
                    self.icr_mask |= bits;
                } else {
                    self.icr_mask &= !bits;
                }
            }
            reg::CRA => {
                if v & LOAD != 0 {
                    self.a.counter = self.a.latch;
                }
                let was = self.cra & START;
                self.cra = v & !LOAD & 0x7F;
                if was == 0 && v & START != 0 {
                    self.a.toggle = true;
                }
                if self.cra & CRA_SPMODE_OUT == 0 {
                    self.out_left = 0;
                }
            }
            reg::CRB => {
                if v & LOAD != 0 {
                    self.b.counter = self.b.latch;
                }
                let was = self.crb & START;
                self.crb = v & !LOAD;
                if was == 0 && v & START != 0 {
                    self.b.toggle = true;
                }
            }
            _ => {}
        }
    }

    /// The write of a timer's high latch byte: a stopped timer loads its counter; in one-shot mode the write also starts it.
    fn after_high_write(t: &mut Timer, cr: &mut u8) {
        if *cr & START == 0 {
            t.counter = t.latch;
        }
        if *cr & ONE_SHOT != 0 {
            t.counter = t.latch;
            if *cr & START == 0 {
                *cr |= START;
                t.toggle = true;
            }
        }
    }

    fn write_tod(&mut self, r: u8, v: u8) {
        let shift = match r {
            reg::TODLO => 0,
            reg::TODMID => 8,
            _ => 16,
        };
        let target = if self.crb & CRB_ALARM != 0 {
            &mut self.alarm
        } else {
            &mut self.tod
        };
        *target = (*target & !(0xFF << shift)) | (u32::from(v) << shift);
        if self.crb & CRB_ALARM == 0 {
            // [H?] a write of the time stops the clock until the least significant byte is written; a write of the alarm does not.
            self.tod_stopped = r != reg::TODLO;
        }
    }

    /// One E clock (the `02` clock, one tenth of the CPU clock).
    pub fn tick(&mut self, e_clocks: u32) {
        for _ in 0..e_clocks {
            self.a.pulse = false;
            self.b.pulse = false;
            let a_under = self.cra & START != 0
                && self.cra & CRA_INMODE_CNT == 0
                && Self::count(&mut self.a, &mut self.cra);
            if a_under {
                self.timer_a_underflow();
            }
            let b_under = match (self.crb >> 5) & 3 {
                0 => self.crb & START != 0 && Self::count(&mut self.b, &mut self.crb),
                2 => self.crb & START != 0 && a_under && Self::count(&mut self.b, &mut self.crb),
                3 => {
                    self.crb & START != 0
                        && a_under
                        && self.cnt_level
                        && Self::count(&mut self.b, &mut self.crb)
                }
                _ => false,
            };
            if b_under {
                self.timer_b_underflow();
            }
        }
    }

    /// Counts one pulse into a timer; true when it underflowed (counted past 0 and reloaded from the latch).
    fn count(t: &mut Timer, cr: &mut u8) -> bool {
        if t.counter == 0 {
            t.counter = t.latch;
            t.toggle = !t.toggle;
            t.pulse = true;
            if *cr & ONE_SHOT != 0 {
                *cr &= !START;
            }
            true
        } else {
            t.counter -= 1;
            false
        }
    }

    fn timer_a_underflow(&mut self) {
        self.icr_data |= icr::TA;
        if self.out_left > 0 {
            self.out_left -= 1;
            // CNT is the divided clock; the byte leaves MSB first, one bit per two underflows.
            self.cnt_level = self.out_left % 2 == 1;
            let sent = (16 - self.out_left) / 2;
            if sent > 0 {
                self.sp_level = self.shift & (0x80 >> (sent - 1).min(7)) != 0;
            }
            if self.out_left == 0 {
                self.icr_data |= icr::SP;
                self.cnt_level = true;
            }
        }
    }

    fn timer_b_underflow(&mut self) {
        self.icr_data |= icr::TB;
    }

    /// A rising edge on the TOD pin: the 24-bit counter increments, and the alarm interrupt is requested when it reaches the alarm value.
    pub fn tod_pulse(&mut self) {
        if self.tod_stopped {
            return;
        }
        self.tod = (self.tod + 1) & 0xFF_FFFF;
        if self.tod == self.alarm {
            self.icr_data |= icr::ALARM;
        }
    }

    /// A rising edge on CNT from outside: counts into a timer set to CNT input and shifts the serial register in input mode.
    pub fn cnt_edge(&mut self, sp: bool) {
        if self.cra & CRA_INMODE_CNT != 0
            && self.cra & START != 0
            && Self::count(&mut self.a, &mut self.cra)
        {
            self.timer_a_underflow();
        }
        if (self.crb >> 5) & 3 == 1
            && self.crb & START != 0
            && Self::count(&mut self.b, &mut self.crb)
        {
            self.timer_b_underflow();
        }
        if self.cra & CRA_SPMODE_OUT == 0 {
            self.shift = (self.shift << 1) | u8::from(sp);
            self.in_bits += 1;
            if self.in_bits == 8 {
                self.in_bits = 0;
                self.sdr = self.shift;
                self.icr_data |= icr::SP;
            }
        }
    }

    /// The FLAG input changes level; a negative edge sets the FLAG interrupt bit.
    pub fn set_flag(&mut self, level: bool) {
        if self.flag_level && !level {
            self.icr_data |= icr::FLAG;
        }
        self.flag_level = level;
    }

    /// Sets the CNT pin level from outside (Timer B mode 3 counts only while it is high).
    pub fn set_cnt_level(&mut self, level: bool) {
        self.cnt_level = level;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(cr: u8, latch: u16) -> Cia {
        let mut c = Cia::new();
        c.write(reg::TALO, latch as u8);
        c.write(reg::TAHI, (latch >> 8) as u8);
        c.write(reg::CRA, cr | START);
        c
    }

    #[test]
    fn reset_state_has_latches_all_ones_and_ports_as_inputs() {
        let mut c = Cia::new();
        assert_eq!(c.read(reg::DDRA), 0);
        assert_eq!(c.read(reg::CRA), 0);
        assert_eq!(c.a.latch, 0xFFFF);
        assert_eq!(
            c.read(reg::PRA),
            0xFF,
            "passive pull-ups: an unconnected input reads high"
        );
    }

    #[test]
    fn port_reads_pins_where_input_and_latch_where_output() {
        let mut c = Cia::new();
        c.set_port_inputs(0b1010_1010, 0);
        c.write(reg::DDRA, 0x0F);
        c.write(reg::PRA, 0x05);
        assert_eq!(c.read(reg::PRA), 0xA5);
        assert_eq!(c.port_a_output(), (0x05, 0x0F));
    }

    #[test]
    fn timer_a_counts_e_clocks_and_underflows() {
        let mut c = started(0, 3);
        c.tick(3);
        assert_eq!(c.read(reg::TALO), 0);
        assert_eq!(c.icr_data & icr::TA, 0);
        c.tick(1);
        assert_eq!(c.icr_data & icr::TA, icr::TA);
        assert_eq!(c.read(reg::TALO), 3, "reloaded from the latch");
    }

    #[test]
    fn one_shot_stops_after_underflow() {
        let mut c = started(ONE_SHOT, 1);
        c.tick(2);
        assert_eq!(c.read(reg::CRA) & START, 0);
        c.icr_data = 0;
        c.tick(10);
        assert_eq!(c.icr_data & icr::TA, 0);
    }

    #[test]
    fn high_byte_write_loads_a_stopped_timer_but_not_a_running_one() {
        let mut c = Cia::new();
        c.write(reg::TALO, 0x34);
        c.write(reg::TAHI, 0x12);
        assert_eq!(c.read(reg::TAHI), 0x12);
        c.write(reg::CRA, START);
        c.write(reg::TAHI, 0x77);
        assert_eq!(
            c.read(reg::TAHI),
            0x12,
            "the running counter keeps counting from its own value"
        );
    }

    #[test]
    fn high_byte_write_in_one_shot_mode_starts_the_timer() {
        let mut c = Cia::new();
        c.write(reg::CRA, ONE_SHOT);
        c.write(reg::TALO, 5);
        c.write(reg::TAHI, 0);
        assert_eq!(c.read(reg::CRA) & START, START);
    }

    #[test]
    fn force_load_strobe_reads_back_zero() {
        let mut c = Cia::new();
        c.write(reg::TALO, 9);
        c.write(reg::TAHI, 0);
        c.write(reg::CRA, LOAD);
        assert_eq!(c.read(reg::TALO), 9);
        assert_eq!(c.read(reg::CRA) & LOAD, 0);
    }

    #[test]
    fn timer_b_counts_timer_a_underflows() {
        let mut c = started(0, 1);
        c.write(reg::TBLO, 1);
        c.write(reg::TBHI, 0);
        c.write(reg::CRB, START | 0x40);
        c.tick(2);
        assert_eq!(c.read(reg::TBLO), 0);
        c.tick(2);
        assert_eq!(c.icr_data & icr::TB, icr::TB);
    }

    #[test]
    fn icr_write_sets_and_clears_mask_by_bit_7() {
        let mut c = Cia::new();
        c.write(reg::ICR, 0x83);
        assert_eq!(c.icr_mask, 0x03);
        c.write(reg::ICR, 0x01);
        assert_eq!(c.icr_mask, 0x02, "bit 7 clear: the set bits are cleared");
    }

    #[test]
    fn icr_read_returns_flags_with_ir_and_clears_them() {
        let mut c = started(0, 0);
        c.write(reg::ICR, 0x81);
        c.tick(1);
        assert!(c.irq());
        assert_eq!(c.read(reg::ICR), 0x81);
        assert!(!c.irq());
        assert_eq!(c.read(reg::ICR), 0);
    }

    #[test]
    fn masked_interrupt_sets_the_flag_but_not_ir_or_irq() {
        let mut c = started(0, 0);
        c.tick(1);
        assert!(!c.irq());
        assert_eq!(c.read(reg::ICR), icr::TA);
    }

    #[test]
    fn tod_counts_pulses_and_latches_on_high_read_until_low_read() {
        let mut c = Cia::new();
        c.tod = 0x0001_FFFF;
        assert_eq!(c.read(reg::TODHI), 0x01);
        c.tod_pulse();
        assert_eq!(c.read(reg::TODMID), 0xFF, "still the latched time");
        assert_eq!(c.read(reg::TODLO), 0xFF);
        assert_eq!(c.read(reg::TODLO), 0x00, "latch released by the low read");
        assert_eq!(c.read(reg::TODMID), 0x00);
    }

    #[test]
    fn tod_alarm_sets_the_alarm_interrupt() {
        let mut c = Cia::new();
        c.write(reg::CRB, CRB_ALARM);
        c.write(reg::TODHI, 0);
        c.write(reg::TODMID, 0);
        c.write(reg::TODLO, 2);
        c.write(reg::CRB, 0);
        c.tod_pulse();
        assert_eq!(c.icr_data & icr::ALARM, 0);
        c.tod_pulse();
        assert_eq!(c.icr_data & icr::ALARM, icr::ALARM);
    }

    #[test]
    fn reading_tod_ignores_the_alarm_select_bit() {
        let mut c = Cia::new();
        c.tod = 0x0000_0007;
        c.write(reg::CRB, CRB_ALARM);
        assert_eq!(c.read(reg::TODLO), 7);
    }

    #[test]
    fn writing_the_time_stops_the_clock_until_the_low_byte() {
        let mut c = Cia::new();
        c.write(reg::TODHI, 0);
        c.tod_pulse();
        assert_eq!(c.tod, 0);
        c.write(reg::TODLO, 5);
        c.tod_pulse();
        assert_eq!(c.tod, 6);
    }

    #[test]
    fn serial_input_shifts_eight_bits_on_cnt_and_interrupts() {
        let mut c = Cia::new();
        for bit in [true, false, true, true, false, false, true, false] {
            c.cnt_edge(bit);
        }
        assert_eq!(c.read(reg::SDR), 0b1011_0010);
        assert_eq!(c.icr_data & icr::SP, icr::SP);
    }

    #[test]
    fn serial_output_takes_sixteen_timer_a_underflows_then_interrupts() {
        let mut c = Cia::new();
        c.write(reg::TALO, 0);
        c.write(reg::TAHI, 0);
        c.write(reg::CRA, START | CRA_SPMODE_OUT);
        c.write(reg::SDR, 0xA5);
        for i in 0..15 {
            c.tick(1);
            assert_eq!(c.icr_data & icr::SP, 0, "after {} underflows", i + 1);
        }
        c.tick(1);
        assert_eq!(c.icr_data & icr::SP, icr::SP);
    }

    #[test]
    fn negative_edge_on_flag_sets_the_flag_bit() {
        let mut c = Cia::new();
        c.set_flag(false);
        assert_eq!(c.icr_data & icr::FLAG, icr::FLAG);
        c.icr_data = 0;
        c.set_flag(false);
        assert_eq!(c.icr_data & icr::FLAG, 0, "no edge, no interrupt");
    }

    #[test]
    fn timer_output_overrides_port_b_bit_6() {
        let mut c = started(PBON | OUTMODE_TOGGLE, 0);
        let (level, driven) = c.port_b_output();
        assert_eq!(driven & 0x40, 0x40);
        assert_eq!(
            level & 0x40,
            0x40,
            "toggle output is set high when the timer starts"
        );
        c.tick(1);
        assert_eq!(c.port_b_output().0 & 0x40, 0);
    }
}
