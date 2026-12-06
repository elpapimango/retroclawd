//! The Copper: MOVE, WAIT and SKIP, executed one memory access every second colour clock (facts K1-K8).

use serde::{Deserialize, Serialize};

/// Chip memory as the Copper's DMA channel reads it.
pub trait ChipBus {
    fn read_chip(&mut self, addr: u32) -> u16;
}

/// What the Copper did in a colour clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopperAction {
    None,
    /// A MOVE: write `value` to the custom register at byte offset `reg`.
    Write {
        reg: u16,
        value: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    /// Fetch the first instruction word at the next odd colour clock.
    Fetch1,
    Fetch2 {
        ir1: u16,
    },
    /// A WAIT in progress: `ir1`/`ir2` as fetched; the beam is compared at every odd colour clock.
    Wait {
        ir1: u16,
        ir2: u16,
    },
    /// The wake-up slot after a satisfied WAIT.
    WakeUp,
    /// A MOVE to a register the Copper may not write (or the end of the list): stopped until the next restart.
    Halted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Copper {
    lc1: u32,
    lc2: u32,
    pc: u32,
    state: State,
    /// COPCON bit 1: the "danger" bit allowing writes to $40-$7E.
    danger: bool,
    /// A SKIP satisfied: the next MOVE is fetched but not executed.
    skip: bool,
}

impl Default for Copper {
    fn default() -> Self {
        Self::new()
    }
}

impl Copper {
    #[must_use]
    pub fn new() -> Self {
        Self {
            lc1: 0,
            lc2: 0,
            pc: 0,
            state: State::Halted,
            danger: false,
            skip: false,
        }
    }

    /// A write to `COP1LCH`/`COP1LCL` (`hi` selects the high word; the pointer is 21 bits (19 on the OCS chips, which ignore the top two), bit 0 always 0).
    pub fn write_cop1lc(&mut self, hi: bool, v: u16) {
        self.lc1 = Self::merge(self.lc1, hi, v);
    }

    pub fn write_cop2lc(&mut self, hi: bool, v: u16) {
        self.lc2 = Self::merge(self.lc2, hi, v);
    }

    fn merge(old: u32, hi: bool, v: u16) -> u32 {
        if hi {
            (old & 0x0000_FFFF) | (u32::from(v & 0x1F) << 16)
        } else {
            (old & 0x001F_0000) | u32::from(v & 0xFFFE)
        }
    }

    pub fn write_copcon(&mut self, v: u16) {
        self.danger = v & 2 != 0;
    }

    /// `COPJMP1`: restart from `COP1LC`.
    pub fn strobe_cop1(&mut self) {
        self.pc = self.lc1;
        self.state = State::Fetch1;
        self.skip = false;
    }

    pub fn strobe_cop2(&mut self) {
        self.pc = self.lc2;
        self.state = State::Fetch1;
        self.skip = false;
    }

    /// The start of vertical blank: the program counter reloads from `COP1LC` (fact K6).
    pub fn vertical_restart(&mut self) {
        self.strobe_cop1();
    }

    #[must_use]
    pub fn pc(&self) -> u32 {
        self.pc
    }

    #[must_use]
    pub fn halted(&self) -> bool {
        self.state == State::Halted
    }

    /// One colour clock. `vpos`/`hpos` are the beam counters; `dma_on` is COPEN and the master enable.
    pub fn tick(
        &mut self,
        bus: &mut impl ChipBus,
        vpos: u16,
        hpos: u16,
        dma_on: bool,
    ) -> CopperAction {
        // The Copper uses odd colour clocks only (fact K2, HRM chapter 2).
        if !dma_on || hpos & 1 == 0 {
            return CopperAction::None;
        }
        match self.state {
            State::Halted => CopperAction::None,
            State::WakeUp => {
                self.state = State::Fetch1;
                CopperAction::None
            }
            State::Fetch1 => {
                let ir1 = bus.read_chip(self.pc);
                self.pc = (self.pc + 2) & 0x1F_FFFE;
                self.state = State::Fetch2 { ir1 };
                CopperAction::None
            }
            State::Fetch2 { ir1 } => {
                let ir2 = bus.read_chip(self.pc);
                self.pc = (self.pc + 2) & 0x1F_FFFE;
                if ir1 & 1 == 0 {
                    self.state = State::Fetch1;
                    if self.skip {
                        self.skip = false;
                        return CopperAction::None;
                    }
                    let reg = ir1 & 0x1FE;
                    if reg < 0x40 || (reg < 0x80 && !self.danger) {
                        // A write to a register the Copper may not touch halts it until the next restart (fact K5).
                        self.state = State::Halted;
                        return CopperAction::None;
                    }
                    CopperAction::Write { reg, value: ir2 }
                } else if ir2 & 1 == 0 {
                    self.state = State::Wait { ir1, ir2 };
                    self.check_wait(vpos, hpos);
                    CopperAction::None
                } else {
                    // SKIP: the next instruction is skipped when the beam is at or past the position.
                    self.state = State::Fetch1;
                    if Self::beam_reached(ir1, ir2, vpos, hpos) {
                        self.skip = true;
                    }
                    CopperAction::None
                }
            }
            State::Wait { .. } => {
                self.check_wait(vpos, hpos);
                CopperAction::None
            }
        }
    }

    fn beam_reached(ir1: u16, ir2: u16, vpos: u16, hpos: u16) -> bool {
        // V7 is always compared; VE masks V6-V0, HE masks H8-H2 (the horizontal compare uses bits 7-1 of the counter).
        let mask = 0x8000 | (ir2 & 0x7FFE);
        let beam = ((vpos & 0xFF) << 8 | hpos & 0xFE) & mask;
        beam >= (ir1 & 0xFFFE & mask)
    }

    fn check_wait(&mut self, vpos: u16, hpos: u16) {
        if let State::Wait { ir1, ir2 } = self.state
            && Self::beam_reached(ir1, ir2, vpos, hpos)
        {
            self.state = State::WakeUp;
        }
    }
}
