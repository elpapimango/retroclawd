//! MOS 6526 CIA (Complex Interface Adapter) -- full chip model: Timer A
//! (the original milestone -- CIA1's own IRQ drives the KERNAL's jiffy
//! clock), **Timer B**, the **Time-of-Day (TOD) clock** (with its real
//! alarm-compare and read/write latch mechanism), the **serial shift
//! register** (output/CNT-clocked mode only -- see its own doc comment),
//! and full port A/B storage (a real key-matrix/joystick/VIC-bank-select
//! consumer reads/writes these through this same generic register file,
//! same "chip stays generic, host wires the chip-specific bits" split
//! `c64::bus::C64Bus` already established for Port B/keyboard).
//!
//! Shared chip crate (`cia6526`): extracted from `c64::cia` once a second
//! machine needed it -- the 1570/1571/1581 drives carry a 6526 of their own
//! (fast-serial shift register, 1581 port lines), and the C128 reuses it.
//!
//! Timer/ICR semantics (start/stop bit, one-shot vs continuous run mode,
//! force-load as a self-clearing strobe bit, the latch-vs-live-counter
//! split between `TA_HI`/`TB_HI` writes while running vs stopped, and the
//! ICR's set/clear-mask write protocol) are the 6526's own well-documented,
//! widely-published register behavior -- same "how the chip works" trusted-
//! reference epistemic tier as `ay-3-8910`'s own entry in `CREDITS.md`, not
//! independently verified against a datasheet scan in this session.
//!
//! The serial port works by whole bytes: `take_sent` gives what the shifter
//! (clocked by Timer A, `clock_shifter`) has put on SP, `receive` is a byte
//! clocked in from outside. The CNT pin itself is not modeled, so the timer
//! input modes that count its edges never advance.
//!
//! **The FLAG pin is now wired** (`set_flag`, below) -- CIA1's own FLAG
//! input is the real cassette READ line on actual hardware (see
//! `c64::bus::C64Bus`'s own cassette wiring), confirmed against VICE's
//! own real `ciacore.c`/`cia.h` this session (`ciacore_set_flag`/
//! `CIA_IM_FLG = 0x10`, see `CREDITS.md`): a real, dedicated,
//! always-negative-edge-triggered interrupt input, unlike `via6522::Via`'s
//! own configurable-edge `CA1`/`CB1` -- there is no real bit anywhere on
//! the 6526 that selects FLAG's edge polarity.

const ICR_TIMER_A: u8 = 0x01;
const ICR_TIMER_B: u8 = 0x02;
const ICR_TOD_ALARM: u8 = 0x04;
const ICR_SP: u8 = 0x08;
/// Real `CIA_IM_FLG` value (confirmed against VICE's own `cia.h` this
/// session, see `CREDITS.md`) -- the FLAG pin's own ICR bit.
const ICR_FLAG: u8 = 0x10;
const ICR_ALL_SOURCES: u8 = 0x1F;

const CRA_START: u8 = 0x01;
const CRA_ONE_SHOT: u8 = 0x08;
const CRA_FORCE_LOAD: u8 = 0x10;
const CRA_SP_OUTPUT: u8 = 0x40;

const CRB_START: u8 = 0x01;
const CRB_ONE_SHOT: u8 = 0x08;
const CRB_FORCE_LOAD: u8 = 0x10;
/// `CRB` bits 6:5 -- Timer B's own input-mode select (a 2-bit field,
/// unlike Timer A's single CNT/phi2 bit, since Timer B can additionally
/// count Timer A's own underflows -- real hardware's way of chaining the
/// two timers into an effective 32-bit timer).
const CRB_TB_INMODE_MASK: u8 = 0x60;
const CRB_TB_INMODE_PHI2: u8 = 0x00;
const CRB_TB_INMODE_TIMER_A: u8 = 0x40;
const CRB_ALARM_SELECT: u8 = 0x80;

/// CRA bit 7, `TODIN`: the TOD clock's mains input is 50 Hz (set) or 60 Hz
/// (clear). The chip divides the mains pulses by 5 or 6 to make its tenths.
const CRA_TODIN_50HZ: u8 = 0x80;

/// The phi2 clock the chip runs from (mirrors `c64::bus::PAL_CLOCK_HZ`;
/// this crate has no dependency on the machine).
const CIA_CLOCK_HZ: u32 = 985_248;
/// The NTSC machine's phi2 clock.
const NTSC_CIA_CLOCK_HZ: u32 = 1_022_727;
/// The mains frequency the C64's power supply feeds the TOD pin: 50 Hz on a
/// PAL machine, 60 Hz on an NTSC one. A real 6526 counts these pulses and
/// makes a tenth every 5 (`TODIN` set) or 6 (`TODIN` clear) of them, so a
/// program that leaves `TODIN` clear on a PAL machine (the dead test does;
/// the KERNAL sets it to match) sees its clock run at 5/6 speed -- VICE does
/// the same. The pulses are derived from phi2 with an exact fractional
/// accumulator (no long-run drift).
const PAL_MAINS_HZ: u32 = 50;
const NTSC_MAINS_HZ: u32 = 60;

/// The stages between a timer's control register and its counter, one bit each in `Cia::prescaler_and_stages`. All rules
/// here were measured in VICE 3.10 (x64sc) as a black box (`tests::timers_match_the_reference`):
/// a timer counts from the third cycle after the write that starts it and two more cycles after the one that stops it; a
/// force load lands on the second cycle after the write; a counter that reaches 0 while the next cycle would count too is
/// reloaded at once, so 0 is not seen; and the cycle after any load does not count.
/// `*_NEXT`: the counter counts in the cycle after the next one. `*_COUNT`: it counts in the next one.
/// `*_LOAD_NEXT`, `*_LOAD`: the same for a force load.
const A_NEXT: u16 = 0x0100;
const A_COUNT: u16 = 0x0200;
const A_LOAD_NEXT: u16 = 0x0400;
const A_LOAD: u16 = 0x0800;
/// Timer B's four stages are timer A's, shifted up by this many bits.
const B_SHIFT: u32 = 4;
const STAGES: u16 = 0xFF00;

/// One cycle of a timer's counter. `stages` holds this timer's bits at timer A's positions.
/// Returns whether the timer underflowed.
fn clock_timer(counter: &mut u16, latch: u16, stages: &mut u16) -> bool {
    if *stages & A_COUNT != 0 {
        *counter = counter.wrapping_sub(1);
    }
    let underflow = *counter == 0 && *stages & A_NEXT != 0;
    if underflow || *stages & A_LOAD != 0 {
        *counter = latch;
        *stages &= !A_NEXT;
    }
    underflow
}

/// Moves a timer's stages on by one cycle; `feed` is whether its input counts now.
fn shift_stages(stages: u16, feed: bool) -> u16 {
    (stages & A_NEXT) << 1 | (stages & A_LOAD_NEXT) << 1 | if feed { A_NEXT } else { 0 }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Cia {
    /// NTSC machine clock (1.022727 MHz) for the TOD tenths divider.
    #[serde(default)]
    ntsc: bool,
    pub port_a: u8,
    pub port_b: u8,
    pub ddr_a: u8,
    pub ddr_b: u8,

    timer_a_latch: u16,
    timer_a_counter: u16,
    cra: u8,

    timer_b_latch: u16,
    timer_b_counter: u16,
    crb: u8,

    /// Enabled interrupt sources (written via the ICR's set/clear-mask
    /// protocol, bits `TA`/`TB`/`TOD alarm`/`SP`/`FLG`).
    icr_mask: u8,
    /// Interrupt sources that have actually occurred since the ICR was
    /// last read (reading clears this, real hardware behavior).
    icr_data: u8,

    tod_tenths: u8,
    tod_seconds: u8,
    tod_minutes: u8,
    /// Bit 7 = PM, bits 4:0 = BCD hour `1..=12`.
    tod_hours: u8,
    tod_alarm_tenths: u8,
    tod_alarm_seconds: u8,
    tod_alarm_minutes: u8,
    tod_alarm_hours: u8,
    /// Real hardware: writing the hour register (clock, not alarm) halts
    /// TOD counting until tenths is written back -- guarantees software
    /// reading/writing all 4 registers can't race a live rollover
    /// mid-write. See `write`'s own `0x0B`/`0x08` arms.
    tod_halted: bool,
    /// Real hardware: reading the hour register (clock) latches all 4
    /// TOD registers so a multi-byte read can't race a live rollover
    /// either; reading tenths (the last register in the real read order)
    /// releases the latch. `None` = live (unlatched) registers.
    tod_latch: Option<[u8; 4]>,
    /// phi2 cycles times the mains frequency since the last mains pulse; a
    /// pulse falls due when it reaches the phi2 clock rate.
    tod_cycle_accumulator: u32,
    /// Low byte: mains pulses since the last tenth (the chip's /5 or /6 prescaler, `0..=5`). High byte: the timers' stages
    /// (`A_NEXT`...). One field because bincode writes a `u16` below 251 as the single byte the prescaler used to be, so
    /// save states from before the stages existed still load.
    #[serde(default)]
    prescaler_and_stages: u16,

    sdr: u8,
    /// The serial register's shifter in output mode, packed as the `SR_` constants say. One field because bincode writes
    /// a value below 251 as the single byte the bit count used to be.
    shifter: u32,

    /// The FLAG pin's own last known external level, for edge detection in
    /// `set_flag` -- mirrors `via6522::Via`'s own `ca1_level` field
    /// exactly, just fixed to negative-edge-only instead of `PCR`-selected.
    flag_level: bool,
}

/// `Cia::shifter`: changes of CNT left (0-17).
const SR_TOGGLES: u32 = 0x1F;
/// SDR was written while a byte was under way: it follows.
const SR_NEXT: u32 = 0x20;
/// The port was turned to input with CNT low.
const SR_CUT: u32 = 0x40;
/// Bits 16-23 hold a byte that went out (bits 8-15 the one going out).
const SR_SENT: u32 = 0x80;
/// Stages: a timer A underflow on its way to CNT, and CNT's last change on its way to the interrupt.
const SR_TOGGLE: u32 = 1 << 24;
const SR_TOGGLE_LAST: u32 = 1 << 25;
const SR_IRQ: u32 = 1 << 26;
const SR_IRQ_LAST: u32 = 1 << 27;
const SR_IRQ_STAGES: u32 = 3 << 26;
/// CNT has just gone high.
const SR_HIGH: u32 = 1 << 28;
const SR_HIGH_LAST: u32 = 1 << 29;
const SR_STAGES: u32 = 0x3F << 24;

impl Cia {
    pub fn new() -> Self {
        Self::default()
    }

    fn timer_a_running(&self) -> bool {
        self.cra & CRA_START != 0
    }
    fn timer_a_one_shot(&self) -> bool {
        self.cra & CRA_ONE_SHOT != 0
    }
    fn timer_b_running(&self) -> bool {
        self.crb & CRB_START != 0
    }
    fn timer_b_one_shot(&self) -> bool {
        self.crb & CRB_ONE_SHOT != 0
    }

    /// The real *effective* Port A value: bits driven as output (`ddr_a`
    /// bit set) reflect whatever was written to `port_a`; bits left as
    /// input float high (`1`) -- same "undriven pin reads 1" convention
    /// `C64Bus::port01`/`keyboard_port_b` already use for the 6510's own
    /// I/O port and CIA1's own Port A read-back. Public so the host bus
    /// can decode CIA2's Port A for real VIC bank selection (`$DD00` bits
    /// 0-1) without reaching into this struct's private fields.
    pub fn effective_port_a(&self) -> u8 {
        self.port_a | !self.ddr_a
    }

    /// Reflects a real external level change on the FLAG pin -- sets
    /// `ICR_FLAG` only on a genuine negative (high-to-low) edge, real
    /// hardware's own fixed, non-configurable polarity for this pin (see
    /// this module's own top-level doc comment). The host (`c64::bus::
    /// C64Bus`, wiring the real cassette READ line to CIA1's FLAG this
    /// way) is expected to seed this with the tape's own idle level once,
    /// same "construction-time seed, not a per-call default" precedent
    /// `c1541::bus::C1541Bus::new`'s own `via1.set_ca1(true)` already
    /// established for an analogous idle-high assumption.
    pub fn set_flag(&mut self, level: bool) {
        if self.flag_level && !level {
            self.icr_data |= ICR_FLAG;
        }
        self.flag_level = level;
    }

    fn bcd_inc_60(v: u8) -> (u8, bool) {
        let mut ones = (v & 0x0F) + 1;
        let mut tens = (v >> 4) & 0x0F;
        if ones > 9 {
            ones = 0;
            tens += 1;
        }
        if tens > 5 {
            (0, true)
        } else {
            ((tens << 4) | ones, false)
        }
    }

    /// Real 6526 hour register: BCD `1..=12` in bits 4:0, PM flag in bit
    /// 7. AM/PM toggles exactly at the 11->12 rollover (in either
    /// direction -- both "11:59:59 AM -> 12:00:00 PM" and "11:59:59 PM ->
    /// 12:00:00 AM" pass through this same transition). The real,
    /// documented MOS6526 erratum around this exact rollover (a handful of
    /// silicon revisions handle the 12:00:00 boundary inconsistently) is
    /// not reproduced -- this always does the straightforwardly-intended
    /// thing, same "trusted reference, not a claim of one universal real-
    /// chip result" tier as `mos6502`'s own unstable-illegal-opcode group.
    fn tod_inc_hour(&mut self) {
        let pm = self.tod_hours & 0x80;
        let hour = ((self.tod_hours >> 4) & 0x01) * 10 + (self.tod_hours & 0x0F);
        let next_hour = if hour >= 12 { 1 } else { hour + 1 };
        let next_pm = if next_hour == 12 { pm ^ 0x80 } else { pm };
        self.tod_hours = next_pm | ((next_hour / 10) << 4) | (next_hour % 10);
    }

    /// One phi2 cycle of the TOD input: a mains pulse when due, and a tenth
    /// every 5 or 6 pulses (`TODIN`).
    fn tick_tod_input(&mut self) {
        let (clock, mains) = if self.ntsc {
            (NTSC_CIA_CLOCK_HZ, NTSC_MAINS_HZ)
        } else {
            (CIA_CLOCK_HZ, PAL_MAINS_HZ)
        };
        self.tod_cycle_accumulator += mains;
        if self.tod_cycle_accumulator < clock {
            return;
        }
        self.tod_cycle_accumulator -= clock;
        self.prescaler_and_stages += 1;
        let divide = if self.cra & CRA_TODIN_50HZ != 0 { 5 } else { 6 };
        if self.prescaler_and_stages & !STAGES >= divide {
            self.prescaler_and_stages &= STAGES;
            self.tod_tick();
        }
    }

    fn tod_tick(&mut self) {
        if self.tod_halted {
            return;
        }
        let mut tenths = self.tod_tenths + 1;
        let mut carry = false;
        if tenths > 9 {
            tenths = 0;
            carry = true;
        }
        self.tod_tenths = tenths;
        if carry {
            let (secs, carry_min) = Self::bcd_inc_60(self.tod_seconds);
            self.tod_seconds = secs;
            if carry_min {
                let (mins, carry_hr) = Self::bcd_inc_60(self.tod_minutes);
                self.tod_minutes = mins;
                if carry_hr {
                    self.tod_inc_hour();
                }
            }
        }
        if self.tod_tenths == self.tod_alarm_tenths
            && self.tod_seconds == self.tod_alarm_seconds
            && self.tod_minutes == self.tod_alarm_minutes
            && self.tod_hours == self.tod_alarm_hours
        {
            self.icr_data |= ICR_TOD_ALARM;
        }
    }

    /// Advances Timer A, Timer B, the output-mode serial shift register,
    /// and the TOD clock by `cycles` real clock cycles. Returns `true` if
    /// the CIA's IRQ line is *currently* asserted (any enabled source has
    /// an unacknowledged pending flag in `icr_data`) -- real hardware's
    /// IRQ/NMI output is level-triggered and stays asserted until the ICR
    /// is read, so this (correctly) keeps reporting `true` on every later
    /// call too, not just the exact cycle a new source fires; the caller
    /// (`C64::step`) turning a `true` return into a fresh
    /// `request_irq()`/`request_nmi()` call every time is harmless, same
    /// "request now, take at the next instruction boundary if not already
    /// pending" shape `mos6502::Cpu`'s own pending-flag already has.
    ///
    /// The timers run one cycle at a time, through the stages described at
    /// `A_NEXT`.
    pub fn tick(&mut self, cycles: u8) -> bool {
        for _ in 0..cycles {
            let mut a = self.prescaler_and_stages & STAGES;
            let mut b = a >> B_SHIFT;
            let ta_underflowed = clock_timer(&mut self.timer_a_counter, self.timer_a_latch, &mut a);
            if ta_underflowed {
                self.icr_data |= ICR_TIMER_A;
                if self.timer_a_one_shot() {
                    self.cra &= !CRA_START;
                }
            }
            if clock_timer(&mut self.timer_b_counter, self.timer_b_latch, &mut b) {
                self.icr_data |= ICR_TIMER_B;
                if self.timer_b_one_shot() {
                    self.crb &= !CRB_START;
                }
            }
            let feed_b = self.timer_b_running()
                && match self.crb & CRB_TB_INMODE_MASK {
                    CRB_TB_INMODE_PHI2 => true,
                    CRB_TB_INMODE_TIMER_A => ta_underflowed,
                    // The two CNT-gated modes (`0x20`/`0x60`) need a real
                    // CNT pin this project doesn't wire to either CIA yet
                    // -- see this module's own top-level doc comment.
                    _ => false,
                };
            self.prescaler_and_stages = self.prescaler_and_stages & !STAGES
                | shift_stages(a, self.timer_a_running())
                | shift_stages(b, feed_b) << B_SHIFT;

            if self.shifter != 0 {
                self.clock_shifter(ta_underflowed);
            }

            self.tick_tod_input();
        }
        self.icr_data & self.icr_mask != 0
    }

    /// Puts SDR in the shifter: eight bits are sixteen changes of the CNT line.
    fn load_shifter(&mut self) {
        let left = (self.shifter & SR_TOGGLES) + 16;
        self.shifter =
            self.shifter & !(SR_TOGGLES | SR_NEXT | 0xFF00) | left | u32::from(self.sdr) << 8;
    }

    fn clock_shifter(&mut self, underflow: bool) {
        let stages = self.shifter & SR_STAGES;
        self.shifter = self.shifter & !SR_STAGES
            | (stages << 1) & (SR_TOGGLE_LAST | SR_IRQ_LAST | SR_HIGH_LAST);
        if stages & SR_IRQ_LAST != 0 {
            self.icr_data |= ICR_SP;
        }
        if stages & SR_TOGGLE_LAST != 0 && self.shifter & SR_TOGGLES != 0 {
            self.shifter -= 1;
            if self.shifter & 1 == 0 {
                self.shifter |= SR_HIGH;
            }
            if self.shifter & SR_TOGGLES == 1 {
                // The last bit is on the line: the byte is out.
                self.shifter =
                    self.shifter & !0xFF_0000 | SR_SENT | SR_IRQ | (self.shifter & 0xFF00) << 8;
                if self.shifter & SR_NEXT != 0 {
                    self.load_shifter();
                }
            }
        }
        if underflow && self.cra & CRA_SP_OUTPUT != 0 && self.shifter & SR_TOGGLES != 0 {
            self.shifter |= SR_TOGGLE;
        }
    }

    /// CRA bit 6 changes. The chip clocks its shifter from the CNT line, which goes high now: a byte under way is cut short
    /// with its interrupt, and one left with the line low interrupts when the port next turns to output (as VICE has it).
    fn turn_serial_port(&mut self, output: bool) {
        let left = self.shifter & SR_TOGGLES;
        let mut kept = self.shifter & (SR_SENT | 0xFF_0000 | SR_IRQ_STAGES);
        if (2..=15).contains(&left) || output && self.shifter & SR_CUT != 0 {
            kept |= SR_IRQ;
        }
        if !output && (left & 1 != 0 || self.shifter & (SR_HIGH | SR_HIGH_LAST) != 0) {
            kept |= SR_CUT;
        }
        self.shifter = kept;
    }

    /// The last byte the serial port has shifted out, once.
    pub fn take_sent(&mut self) -> Option<u8> {
        let sent = self.shifter & SR_SENT != 0;
        self.shifter &= !SR_SENT;
        sent.then_some((self.shifter >> 16) as u8)
    }

    /// A whole byte arrives on SP, clocked by CNT; heard only while the port is an input.
    pub fn receive(&mut self, byte: u8) {
        if self.cra & CRA_SP_OUTPUT == 0 {
            self.sdr = byte;
            self.icr_data |= ICR_SP;
        }
    }

    /// Whether the interrupt output is currently asserted: any enabled
    /// source is pending in the ICR. A level, held until the CPU reads the
    /// ICR (`tick` returns the same value).
    pub fn interrupt_asserted(&self) -> bool {
        self.icr_data & self.icr_mask != 0
    }

    /// Selects the NTSC machine clock for the TOD clock's 10 Hz divider.
    pub fn set_ntsc(&mut self, ntsc: bool) {
        self.ntsc = ntsc;
    }

    /// `reg` already decoded to `0..0x10` by the host bus (CIA1/CIA2's
    /// real register block mirrors across its whole page, same division
    /// of labor as `vic_ii::Vic::read`/`write`). Reading the ICR (`$0D`)
    /// clears its pending flags; reading the hour register (`$0B`)
    /// latches all 4 TOD registers; reading tenths (`$08`) releases that
    /// latch -- all real, load-bearing side effects.
    pub fn read(&mut self, reg: u8) -> u8 {
        let val = self.peek(reg);
        match reg & 0x0F {
            0x0D => self.icr_data = 0,
            0x0B => {
                if self.tod_latch.is_none() {
                    self.tod_latch = Some([
                        self.tod_tenths,
                        self.tod_seconds,
                        self.tod_minutes,
                        self.tod_hours,
                    ]);
                }
            }
            0x08 => self.tod_latch = None,
            _ => {}
        }
        val
    }

    /// Pure read with no side effects -- doesn't clear the ICR's pending
    /// flags or touch the TOD latch. For `Machine::read_memory`'s "for
    /// display purposes" contract, same role `C64Bus::peek` plays at the
    /// bus level.
    /// What the registers do not read back, for the debugger's dumps.
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("timer_a", self.timer_a_counter.into()),
            ("latch_a", self.timer_a_latch.into()),
            ("timer_b", self.timer_b_counter.into()),
            ("latch_b", self.timer_b_latch.into()),
            ("irq_mask", self.icr_mask.into()),
            ("irq_data", self.icr_data.into()),
        ]
    }

    pub fn peek(&self, reg: u8) -> u8 {
        match reg & 0x0F {
            0x00 => self.port_a,
            0x01 => self.port_b,
            0x02 => self.ddr_a,
            0x03 => self.ddr_b,
            0x04 => self.timer_a_counter as u8,
            0x05 => (self.timer_a_counter >> 8) as u8,
            0x06 => self.timer_b_counter as u8,
            0x07 => (self.timer_b_counter >> 8) as u8,
            0x08 => self.tod_latch.map_or(self.tod_tenths, |l| l[0]),
            0x09 => self.tod_latch.map_or(self.tod_seconds, |l| l[1]),
            0x0A => self.tod_latch.map_or(self.tod_minutes, |l| l[2]),
            0x0B => self.tod_latch.map_or(self.tod_hours, |l| l[3]),
            0x0C => self.sdr,
            0x0D => {
                let active = self.icr_data & self.icr_mask;
                self.icr_data | if active != 0 { 0x80 } else { 0 }
            }
            0x0E => self.cra,
            0x0F => self.crb,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        match reg & 0x0F {
            0x00 => self.port_a = val,
            0x01 => self.port_b = val,
            0x02 => self.ddr_a = val,
            0x03 => self.ddr_b = val,
            0x04 => self.timer_a_latch = (self.timer_a_latch & 0xFF00) | val as u16,
            0x05 => {
                self.timer_a_latch = (self.timer_a_latch & 0x00FF) | ((val as u16) << 8);
                if !self.timer_a_running() {
                    self.timer_a_counter = self.timer_a_latch;
                }
            }
            0x06 => self.timer_b_latch = (self.timer_b_latch & 0xFF00) | val as u16,
            0x07 => {
                self.timer_b_latch = (self.timer_b_latch & 0x00FF) | ((val as u16) << 8);
                if !self.timer_b_running() {
                    self.timer_b_counter = self.timer_b_latch;
                }
            }
            0x08 => {
                if self.crb & CRB_ALARM_SELECT != 0 {
                    self.tod_alarm_tenths = val & 0x0F;
                } else {
                    self.tod_tenths = val & 0x0F;
                    self.tod_halted = false;
                }
            }
            0x09 => {
                if self.crb & CRB_ALARM_SELECT != 0 {
                    self.tod_alarm_seconds = val & 0x7F;
                } else {
                    self.tod_seconds = val & 0x7F;
                }
            }
            0x0A => {
                if self.crb & CRB_ALARM_SELECT != 0 {
                    self.tod_alarm_minutes = val & 0x7F;
                } else {
                    self.tod_minutes = val & 0x7F;
                }
            }
            0x0B => {
                if self.crb & CRB_ALARM_SELECT != 0 {
                    self.tod_alarm_hours = val & 0x9F;
                } else {
                    self.tod_hours = val & 0x9F;
                    self.tod_halted = true;
                }
            }
            0x0C => {
                self.sdr = val;
                if self.cra & CRA_SP_OUTPUT != 0 {
                    match self.shifter & SR_TOGGLES {
                        0 | 1 => self.load_shifter(),
                        _ => self.shifter |= SR_NEXT,
                    }
                }
            }
            0x0D => {
                let bits = val & ICR_ALL_SOURCES;
                if val & 0x80 != 0 {
                    self.icr_mask |= bits;
                } else {
                    self.icr_mask &= !bits;
                }
            }
            0x0E => {
                if (val ^ self.cra) & CRA_SP_OUTPUT != 0 {
                    self.turn_serial_port(val & CRA_SP_OUTPUT != 0);
                }
                self.cra = val & !CRA_FORCE_LOAD;
                if val & CRA_FORCE_LOAD != 0 {
                    self.prescaler_and_stages |= A_LOAD_NEXT;
                }
            }
            0x0F => {
                self.crb = val & !CRB_FORCE_LOAD;
                if val & CRB_FORCE_LOAD != 0 {
                    self.prescaler_and_stages |= A_LOAD_NEXT << B_SHIFT;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// phi2 cycles to the first tenth on a PAL machine with `TODIN` set: 5
    /// mains pulses of 985248/50 = 19704.96 cycles, due on cycle 98525.
    const TOD_TENTH_CYCLES: u32 = 98_525;

    /// A PAL CIA with `TODIN` set (50 Hz), as the KERNAL leaves it.
    fn pal_tod_50hz() -> Cia {
        let mut cia = Cia::new();
        cia.write(0x0E, CRA_TODIN_50HZ);
        cia
    }

    fn cycles_to_first_tenth(mut cia: Cia) -> u32 {
        cia.write(0x08, 0x00);
        let mut n = 0;
        while cia.peek(0x08) == 0 {
            cia.tick(1);
            n += 1;
            assert!(n < 1_000_000, "TOD never advanced");
        }
        n
    }

    /// The TOD clock counts mains pulses (50 Hz PAL, 60 Hz NTSC) and makes a
    /// tenth every 5 (`TODIN` set) or 6 (clear) of them: a PAL machine whose
    /// program leaves `TODIN` clear sees its clock run at 5/6 speed.
    #[test]
    fn tod_divides_the_mains_pulses_by_five_or_six_as_todin_says() {
        assert_eq!(cycles_to_first_tenth(pal_tod_50hz()), TOD_TENTH_CYCLES);
        // PAL, TODIN clear: 6 x 19704.96 = 118229.76.
        assert_eq!(cycles_to_first_tenth(Cia::new()), 118_230);
        let mut ntsc = Cia::new();
        ntsc.set_ntsc(true);
        // NTSC, TODIN clear (the right setting there): 6 x 1022727/60 = 102272.7.
        assert_eq!(cycles_to_first_tenth(ntsc.clone()), 102_273);
        ntsc.write(0x0E, CRA_TODIN_50HZ);
        // NTSC, TODIN set: 5 x 17045.45 = 85227.25.
        assert_eq!(cycles_to_first_tenth(ntsc), 85_228);
    }

    fn timer_a_underflows_reloads_and_reports_irq_when_enabled() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x02); // latch low = 2
        cia.write(0x05, 0x00); // latch high = 0 -> latch = 2, counter loads since stopped
        cia.write(0x0D, 0x81); // enable Timer A interrupt (set bit0, bit7=set)
        cia.write(0x0E, 0x01); // start, continuous mode
        assert!(!cia.tick(2), "the start takes two cycles");

        assert!(!cia.tick(1), "counter 2 -> 1, no underflow yet");
        assert!(cia.tick(1), "counter 1 -> 0, underflows and reloads");
        assert_eq!(cia.peek(0x04), 2);
    }

    fn timer_a_irq_only_reported_when_enabled_in_icr_mask() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x01);
        cia.write(0x05, 0x00);
        cia.write(0x0E, 0x01); // start, but ICR mask never enabled
        assert!(!cia.tick(3)); // counter 1 -> 0
        assert_eq!(cia.icr_data, ICR_TIMER_A, "it did underflow");
    }

    fn one_shot_mode_stops_after_first_underflow() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x01);
        cia.write(0x05, 0x00);
        cia.write(0x0E, 0x01 | 0x08); // start, one-shot
        cia.tick(3); // underflow, one-shot stops
        assert_eq!(cia.read(0x0D), ICR_TIMER_A);
        assert_eq!(cia.peek(0x0E) & CRA_START, 0);
        cia.tick(20);
        assert_eq!(cia.icr_data, 0, "timer should have stopped itself");
    }
    /// Merged (every check kept): `timer_a_underflows_reloads_and_reports_irq_when_enabled`, `timer_a_irq_only_reported_when_enabled_in_icr_mask`, `one_shot_mode_stops_after_first_underflow`.
    #[test]
    fn timer_a_cases() {
        timer_a_underflows_reloads_and_reports_irq_when_enabled();
        timer_a_irq_only_reported_when_enabled_in_icr_mask();
        one_shot_mode_stops_after_first_underflow();
    }

    /// Starts a CIA with latch `ta` (timer B: 3) by writing `writes`, and reads register `reg` 4 cycles after the last write
    /// and every cycle from there, as `LDA $DC0x` after `STA $DC0x` and a delay does.
    fn series(ta: u8, writes: &[(u8, u8)], reg: u8, n: usize) -> Vec<u8> {
        (0..n)
            .map(|delay| {
                let mut cia = Cia::new();
                cia.write(0x04, ta);
                cia.write(0x05, 0);
                cia.write(0x06, 3);
                cia.write(0x07, 0);
                for (i, &(r, v)) in writes.iter().enumerate() {
                    cia.tick(if i == 0 { 1 } else { 6 });
                    cia.write(r, v);
                }
                cia.tick(4 + delay as u8);
                cia.peek(reg)
            })
            .collect()
    }

    /// What VICE 3.10 (x64sc, PAL C64) reads in the same programs.
    #[test]
    fn timers_match_the_reference() {
        let start = [(0x0E, 0x11)];
        assert_eq!(
            series(10, &start, 0x04, 14),
            [9, 8, 7, 6, 5, 4, 3, 2, 1, 10, 10, 9, 8, 7]
        );
        assert_eq!(
            series(10, &start, 0x0D, 11),
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1]
        );
        assert_eq!(
            series(10, &[(0x0E, 0x01)], 0x04, 12),
            [8, 7, 6, 5, 4, 3, 2, 1, 10, 10, 9, 8]
        );
        let one_shot = [(0x0E, 0x19)];
        assert_eq!(series(10, &one_shot, 0x04, 13)[7..], [2, 1, 10, 10, 10, 10]);
        assert_eq!(series(10, &one_shot, 0x0E, 11)[7..], [9, 9, 8, 8]);
        // Stopped 6 cycles after the start: two more counts.
        assert_eq!(series(10, &[(0x0E, 0x11), (0x0E, 0)], 0x04, 5), [5; 5]);
        assert_eq!(
            series(10, &[(0x0E, 0x11), (0x0E, 0x11)], 0x04, 3),
            [9, 8, 7]
        );
        assert_eq!(series(0, &start, 0x04, 8), [0; 8]);
        assert_eq!(series(1, &start, 0x04, 8), [1; 8]);
        assert_eq!(
            series(9, &[(0x0F, 0x11)], 0x06, 9),
            [2, 1, 3, 3, 2, 1, 3, 3, 2]
        );
        // Timer B counting timer A's underflows; it does show 0.
        let cascade = [(0x0F, 0x51), (0x0E, 0x11)];
        let b = series(4, &cascade, 0x06, 31);
        let expect = [(3, 5), (2, 5), (1, 5), (0, 4), (3, 6), (2, 5), (1, 1)];
        assert_eq!(
            b,
            expect
                .iter()
                .flat_map(|&(v, n)| vec![v; n])
                .collect::<Vec<u8>>()
        );
    }

    #[test]
    fn reading_icr_clears_the_pending_flags() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x01);
        cia.write(0x05, 0x00);
        cia.write(0x0D, 0x81);
        cia.write(0x0E, 0x01);
        cia.tick(3); // underflow, sets icr_data bit0
        let first = cia.read(0x0D);
        assert_eq!(first & 0x81, 0x81, "bit0 set, bit7 (IRQ summary) set");
        let second = cia.read(0x0D);
        assert_eq!(second, 0x00, "reading should have cleared the flags");
    }

    #[test]
    fn force_load_is_a_strobe_that_never_reads_back_set() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x05);
        cia.write(0x05, 0x00); // latch = 5, counter loads since stopped
        cia.write(0x0E, 0x10); // force-load strobe, timer not started
        cia.tick(2);
        assert_eq!(
            cia.peek(0x04),
            5,
            "force-load should have reloaded from the latch"
        );
        assert_eq!(
            cia.peek(0x0E) & 0x10,
            0,
            "the strobe bit itself must never read back set"
        );
    }

    fn timer_b_counts_phi2_cycles_independently_of_timer_a() {
        let mut cia = Cia::new();
        cia.write(0x06, 0x02);
        cia.write(0x07, 0x00); // TB latch = 2
        cia.write(0x0D, 0x82); // enable Timer B interrupt
        cia.write(0x0F, 0x01); // start Timer B, phi2 mode (inmode bits clear)

        assert!(!cia.tick(3));
        assert!(cia.tick(1), "Timer B should underflow and report its IRQ");
    }

    fn timer_b_linked_mode_counts_timer_a_underflows_not_cycles() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x03);
        cia.write(0x05, 0x00); // TA latch = 3 -> underflows every four cycles
        cia.write(0x06, 0x02);
        cia.write(0x07, 0x00); // TB latch = 2 -> reloads on the third pulse
        cia.write(0x0D, 0x82); // enable Timer B interrupt
        cia.write(0x0F, 0x01 | 0x40); // start Timer B, INMODE = count TA underflows
        cia.write(0x0E, 0x01); // start Timer A, phi2 mode

        // TA underflows on ticks 5, 9 and 13; TB sees the third one a cycle later.
        for tick in 1..14 {
            assert!(!cia.tick(1), "tick {tick}");
        }
        assert!(cia.tick(1), "TB underflows after TA's third underflow");
    }

    fn timer_b_cnt_gated_modes_never_advance_without_a_real_cnt_pin() {
        let mut cia = Cia::new();
        cia.write(0x06, 0x01);
        cia.write(0x07, 0x00);
        cia.write(0x0D, 0x82);
        cia.write(0x0F, 0x01 | 0x20); // start, INMODE = count CNT edges

        for _ in 0..100 {
            assert!(
                !cia.tick(1),
                "no CNT pin is wired here, Timer B must stay inert"
            );
        }
        assert_eq!(
            cia.peek(0x06),
            1,
            "counter should still read its untouched latch value"
        );
    }
    /// Merged (every check kept): `timer_b_counts_phi2_cycles_independently_of_timer_a`, `timer_b_linked_mode_counts_timer_a_underflows_not_cycles`, `timer_b_cnt_gated_modes_never_advance_without_a_real_cnt_pin`.
    #[test]
    fn timer_b_cases() {
        timer_b_counts_phi2_cycles_independently_of_timer_a();
        timer_b_linked_mode_counts_timer_a_underflows_not_cycles();
        timer_b_cnt_gated_modes_never_advance_without_a_real_cnt_pin();
    }

    fn tod_tenths_advance_in_real_time_and_roll_into_seconds() {
        let mut cia = pal_tod_50hz();
        cia.write(0x08, 0x09); // clock tenths = 9 (also un-halts TOD)
        for _ in 0..(TOD_TENTH_CYCLES - 1) {
            cia.tick(1);
        }
        assert_eq!(cia.peek(0x08), 9, "not quite a full tenth-second yet");
        cia.tick(1);
        assert_eq!(cia.peek(0x08), 0, "tenths rolled over");
        assert_eq!(cia.peek(0x09), 0x01, "carried into seconds (BCD 01)");
    }

    fn writing_the_hour_register_halts_tod_until_tenths_is_written() {
        let mut cia = pal_tod_50hz();
        cia.write(0x0B, 0x12); // write clock hours -> halts TOD
        for _ in 0..(TOD_TENTH_CYCLES * 3) {
            cia.tick(1);
        }
        assert_eq!(
            cia.peek(0x08),
            0,
            "TOD must stay frozen with no tenths written yet"
        );
        cia.write(0x08, 0x00); // writing tenths releases the halt
        for _ in 0..TOD_TENTH_CYCLES {
            cia.tick(1);
        }
        assert_eq!(cia.peek(0x08), 1, "TOD resumes advancing once released");
    }

    fn reading_the_hour_register_latches_all_four_tod_registers() {
        let mut cia = pal_tod_50hz();
        cia.write(0x08, 0x00); // un-halt, start from 00:00:00.0
        let hours_snapshot = cia.read(0x0B); // latches
        for _ in 0..(TOD_TENTH_CYCLES * 15) {
            cia.tick(1); // real clock keeps advancing underneath the latch
        }
        assert_eq!(
            cia.read(0x0A),
            0,
            "minutes read through the latch should still show the snapshot, not live time"
        );
        assert_eq!(cia.peek(0x0B), hours_snapshot);
        // The tenths read that releases the latch still returns the frozen
        // snapshot value, not live time -- that's the whole point of the
        // latch (a guaranteed-atomic 4-byte read), not merely "the last
        // register happens to update last".
        let unlatched_tenths = cia.read(0x08);
        assert_eq!(
            unlatched_tenths, 0,
            "still the frozen snapshot, not live time"
        );
        assert_eq!(
            cia.peek(0x08),
            5,
            "now unlatched, a later read sees live time"
        );
    }

    fn tod_alarm_match_sets_the_icr_bit_when_enabled() {
        let mut cia = pal_tod_50hz();
        cia.write(0x0D, 0x84); // enable TOD alarm interrupt
        cia.write(0x0F, 0x80); // CRB ALARM select -> $08-$0B now target the alarm regs
        cia.write(0x08, 0x01); // alarm tenths = 1 (seconds/minutes/hours stay 0, matching clock's own start)
        cia.write(0x0F, 0x00); // back to clock registers

        for _ in 0..(TOD_TENTH_CYCLES - 1) {
            assert!(!cia.tick(1), "no match yet");
        }
        assert!(
            cia.tick(1),
            "clock tenths just reached 1, matching the alarm -> IRQ"
        );
    }
    /// Merged (every check kept): `writing_the_hour_register_halts_tod_until_tenths_is_written`, `reading_the_hour_register_latches_all_four_tod_registers`, `tod_alarm_match_sets_the_icr_bit_when_enabled`.
    #[test]
    fn tod_registers() {
        writing_the_hour_register_halts_tod_until_tenths_is_written();
        reading_the_hour_register_latches_all_four_tod_registers();
        tod_alarm_match_sets_the_icr_bit_when_enabled();
    }

    fn hour_rollover_toggles_am_pm_at_the_eleven_to_twelve_transition() {
        let mut cia = Cia::new();
        cia.write(0x0B, 0x11); // clock hour = 11 AM
        cia.write(0x08, 0x00); // release the write-halt
        cia.tod_inc_hour();
        assert_eq!(cia.peek(0x0B), 0x80 | 0x12, "11 AM -> 12 PM, PM bit set");
        cia.tod_inc_hour();
        assert_eq!(
            cia.peek(0x0B),
            0x80 | 0x01,
            "12 PM -> 1 PM, PM bit unchanged"
        );
    }
    /// Merged (every check kept): `tod_tenths_advance_in_real_time_and_roll_into_seconds`, `hour_rollover_toggles_am_pm_at_the_eleven_to_twelve_transition`.
    #[test]
    fn tod_counting() {
        tod_tenths_advance_in_real_time_and_roll_into_seconds();
        hour_rollover_toggles_am_pm_at_the_eleven_to_twelve_transition();
    }

    #[test]
    fn flag_pin_fires_only_on_a_real_negative_edge_when_enabled() {
        let mut cia = Cia::new();
        cia.write(0x0D, 0x80 | ICR_FLAG); // enable FLAG interrupt

        cia.set_flag(true); // idle-high seed, no edge yet (flag_level starts false)
        assert_eq!(
            cia.peek(0x0D) & ICR_FLAG,
            0,
            "the very first seed to high is not itself a falling edge"
        );

        cia.set_flag(true); // no change at all
        assert_eq!(cia.peek(0x0D) & ICR_FLAG, 0, "no edge on a repeated level");

        cia.set_flag(false); // real negative edge
        assert_eq!(
            cia.peek(0x0D) & ICR_FLAG,
            ICR_FLAG,
            "high-to-low transition must set the FLAG interrupt"
        );

        cia.read(0x0D); // ack
        cia.set_flag(true); // positive edge -- FLAG is negative-edge-only
        assert_eq!(
            cia.peek(0x0D) & ICR_FLAG,
            0,
            "a rising edge must never set FLAG on real hardware"
        );
    }

    #[test]
    fn serial_output_mode_shifts_a_byte_out_over_sixteen_timer_a_underflows() {
        let mut cia = Cia::new();
        cia.write(0x04, 0x01);
        cia.write(0x05, 0x00); // TA latch = 1 -> underflows every other tick
        cia.write(0x0D, 0x88); // enable SP interrupt
        cia.write(0x0E, 0x01 | 0x40); // start Timer A, SP output mode
        cia.write(0x0C, 0xAA); // write SDR -> queues an 8-bit shift

        let mut fired = false;
        for _ in 0..40 {
            if cia.tick(1) {
                fired = true;
                break;
            }
        }
        assert!(fired, "SDR should report its IRQ once fully shifted out");
        assert_eq!((cia.take_sent(), cia.take_sent()), (Some(0xAA), None));
        cia.receive(0x55);
        assert_eq!(cia.peek(0x0C), 0xAA, "an output hears nothing");
    }
}
