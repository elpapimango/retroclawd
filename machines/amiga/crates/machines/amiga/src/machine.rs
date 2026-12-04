//! The machine: the 68000 on the bus, the CIAs' clock and the stop report.

use crate::bus::Bus;
use crate::config::Config;
use mc68000::Cpu;

pub struct Amiga {
    pub(crate) cpu: Cpu,
    pub(crate) bus: Bus,
    clocks: u64,
    e_acc: u32,
    cc_acc: u32,
    frames: u64,
}

impl Amiga {
    /// # Errors
    /// The configuration's refusal message.
    pub fn new(cfg: Config) -> Result<Self, String> {
        let mut bus = Bus::new(&cfg)?;
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        Ok(Self { cpu, bus, clocks: 0, e_acc: 0, cc_acc: 0, frames: 0 })
    }

    /// Runs one instruction; returns the 68000 clocks it took (0 when the machine is stopped).
    pub fn step(&mut self) -> u32 {
        if self.bus.stop.is_some() {
            return 0;
        }
        self.cpu.set_ipl(self.bus.ints.level());
        let pc0 = self.cpu.pc;
        let c = self.cpu.step(&mut self.bus);
        self.advance(c);
        if self.bus.stop.is_some() && self.bus.pc_hint == 0 {
            self.bus.pc_hint = pc0;
        }
        c
    }

    fn advance(&mut self, c: u32) {
        self.clocks += u64::from(c);
        // The E clock is a tenth of the 68000 clock (fact C0, [H]).
        self.e_acc += c;
        let e = self.e_acc / 10;
        self.e_acc %= 10;
        if e > 0 {
            self.bus.cia_a.tick(e);
            self.bus.cia_b.tick(e);
        }
        // The beam: two 68000 clocks to the colour clock (fact B5, [H]). CIA-A's TOD counts vertical syncs, CIA-B's horizontal syncs (fact C8);
        // VERTB is requested at the start of line 0 (fact P4).
        self.cc_acc += c;
        let cc = self.cc_acc / 2;
        self.cc_acc %= 2;
        let ev = self.bus.beam.advance(cc);
        for _ in 0..ev.new_line {
            self.bus.cia_b.tod_pulse();
        }
        for _ in 0..ev.frame_start {
            self.frames += 1;
            self.bus.cia_a.tod_pulse();
            self.bus.ints.raise(paula::bit::VERTB);
        }
        // The CIA interrupt pins are level sensitive: INT2 (CIA-A) and INT6 (CIA-B) (fact C18).
        if self.bus.cia_a.irq() {
            self.bus.ints.raise(paula::bit::PORTS);
        }
        if self.bus.cia_b.irq() {
            self.bus.ints.raise(paula::bit::EXTER);
        }
    }

    /// Runs until the next frame boundary (or the machine stops).
    pub fn run_frame(&mut self) {
        let target = self.frames + 1;
        while self.frames < target && self.bus.stop.is_none() {
            if self.step() == 0 {
                break;
            }
        }
    }

    #[must_use]
    pub fn chip_ram(&self) -> &[u8] {
        &self.bus.chip
    }

    #[must_use]
    pub fn pc(&self) -> u32 {
        self.cpu.pc
    }

    /// Development aid: log unknown custom register accesses instead of stopping.
    pub fn set_lax(&mut self) {
        self.bus.lax = Some(std::collections::BTreeMap::new());
    }

    /// The accesses logged in lax mode: `(register, is_write) -> (count, last value written)`.
    #[must_use]
    pub fn lax_log(&self) -> Option<&std::collections::BTreeMap<(u16, bool), (u64, u16)>> {
        self.bus.lax.as_ref()
    }

    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    #[must_use]
    pub fn stopped(&self) -> Option<&str> {
        self.bus.stop.as_deref()
    }

    /// A bounded report for the stop, if any.
    #[must_use]
    pub fn take_stop_report(&mut self) -> Option<String> {
        let what = self.bus.stop.clone()?;
        Some(format!(
            "amiga stopped: {what}\n  pc ${:06X} (the instruction that stopped it), frame {}, cpu clocks {}\n  unmapped reads {}, writes {}\n  INTENA ${:04X} INTREQ ${:04X} overlay {}",
            self.bus.pc_hint,
            self.frames,
            self.clocks,
            self.bus.unmapped_reads,
            self.bus.unmapped_writes,
            self.bus.ints.intenar(),
            self.bus.ints.intreqr(),
            self.bus.overlay()
        ))
    }
}
