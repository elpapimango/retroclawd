//! The machine: the 68000 on the bus, the CIAs' clock and the stop report.

use crate::bus::Bus;
use crate::config::{Config, Region};
use mc68000::Cpu;

/// 68000 clocks in a PAL frame: 312 lines of 227.5 colour clocks, two CPU clocks to the colour clock (fact T1, [H], HRM chapter 1).
const PAL_FRAME_CLOCKS: u64 = 141_960;
const NTSC_FRAME_CLOCKS: u64 = 262 * 455;
const LINE_CLOCKS: u64 = 455;

pub struct Amiga {
    pub(crate) cpu: Cpu,
    pub(crate) bus: Bus,
    region: Region,
    clocks: u64,
    e_acc: u32,
    frame_acc: u64,
    line_acc: u64,
    frames: u64,
}

impl Amiga {
    /// # Errors
    /// The configuration's refusal message.
    pub fn new(cfg: Config) -> Result<Self, String> {
        let mut bus = Bus::new(&cfg)?;
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        Ok(Self { cpu, bus, region: cfg.region, clocks: 0, e_acc: 0, frame_acc: 0, line_acc: 0, frames: 0 })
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
        // TOD inputs: CIA-A counts vertical syncs, CIA-B horizontal syncs (fact C8); a stub until Agnus owns the beam (fact T1).
        self.line_acc += u64::from(c);
        while self.line_acc >= LINE_CLOCKS {
            self.line_acc -= LINE_CLOCKS;
            self.bus.cia_b.tod_pulse();
        }
        self.frame_acc += u64::from(c);
        let frame = if self.region == Region::Pal { PAL_FRAME_CLOCKS } else { NTSC_FRAME_CLOCKS };
        while self.frame_acc >= frame {
            self.frame_acc -= frame;
            self.frames += 1;
            self.bus.cia_a.tod_pulse();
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
