//! The sound CPU, its address space and the two AY-3-8910s (A10, A11).

use ay_3_8910::Ay3_8910;
use std::sync::Arc;

/// The rate of the board's sound output.
pub const RATE: u32 = 48_000;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Sound {
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    pub ram: Vec<u8>,
    pub latches: [u8; 2],
    pub ay: [Ay3_8910; 2],
    irq: bool,
    /// Main CPU clocks the sound CPU has run to.
    pub(crate) clock: u64,
    /// Clocks owed to the chips (they run at half the CPU's).
    ay_clocks: u64,
    sample_phase: u64,
    /// The writes of this side to the chips; the board merges its two.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub(crate) write_log: write_log::ClockLog,
    #[serde(skip)]
    pub(crate) samples: Vec<f32>,
}

/// The most samples kept when nothing drains them: a second.
const MAX_SAMPLES: usize = RATE as usize;

impl Sound {
    pub(crate) fn new(rom: Arc<Vec<u8>>) -> Sound {
        Sound {
            rom,
            ram: vec![0; 0x800],
            latches: [0; 2],
            ay: [Ay3_8910::new(), Ay3_8910::new()],
            irq: false,
            clock: 0,
            ay_clocks: 0,
            sample_phase: 0,
            #[cfg(feature = "debug")]
            write_log: Default::default(),
            samples: Vec::new(),
        }
    }

    /// Takes the ROM of `other`; a loaded state has none.
    pub(crate) fn attach(&mut self, other: &Sound) {
        self.rom = other.rom.clone();
        #[cfg(feature = "debug")]
        {
            self.write_log = other.write_log.clone();
        }
    }

    /// Whether the counters of a loaded state are ones the board can be in at main clock `clock`: a sound CPU far behind
    /// would run for ever.
    pub(crate) fn owes(&self, clock: u64, hz: u64) -> bool {
        self.clock.abs_diff(clock) < 64 && self.ay_clocks < 2 && self.sample_phase < hz
    }

    pub(crate) fn raise_irq(&mut self) {
        self.irq = true;
    }

    pub(crate) fn peek(&self, addr: u16) -> u8 {
        let at = usize::from(addr);
        match addr {
            0x0000..=0x3FFF => self.rom[at],
            0x4000..=0x47FF => self.ram[at - 0x4000],
            0x6000..=0x6001 => self.latches[at - 0x6000],
            _ => 0xFF,
        }
    }

    /// Runs the CPU (unless it is held in reset) and the chips up to the main CPU's clock.
    pub(crate) fn run_to(&mut self, cpu: &mut z80::Cpu, clock: u64, held: bool) {
        while self.clock < clock {
            let cycles = if held {
                *cpu = z80::Cpu::new();
                clock - self.clock
            } else {
                if self.irq {
                    cpu.request_interrupt();
                }
                u64::from(cpu.step(self))
            };
            self.clock += cycles;
            self.advance_chips(cycles);
        }
    }

    fn advance_chips(&mut self, cycles: u64) {
        self.ay_clocks += cycles;
        let ticks = (self.ay_clocks / 2) as u32;
        self.ay_clocks %= 2;
        for ay in &mut self.ay {
            ay.tick(ticks);
        }
        self.sample_phase += cycles * u64::from(RATE);
        while self.sample_phase >= crate::MASTER_HZ {
            self.sample_phase -= crate::MASTER_HZ;
            if self.samples.len() < MAX_SAMPLES {
                self.samples
                    .push((self.ay[0].output() + self.ay[1].output()) / 2.0);
            }
        }
    }
}

impl machine::Bus for Sound {
    fn read(&mut self, addr: u16) -> u8 {
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, val: u8) {
        #[cfg(feature = "debug")]
        if let 0x8000 | 0x8001 | 0xC000 | 0xC001 = addr {
            let chip = crate::LOG_AY1 + u8::from(addr >= 0xC000);
            self.write_log
                .push(chip, self.clock, addr.into(), val.into());
        }
        match addr {
            0x4000..=0x47FF => self.ram[usize::from(addr - 0x4000)] = val,
            0x8000 => self.ay[0].select_register(val),
            0x8001 => self.ay[0].write(val),
            0xC000 => self.ay[1].select_register(val),
            0xC001 => self.ay[1].write(val),
            _ => {}
        }
    }

    fn interrupt_acknowledged(&mut self) {
        self.irq = false;
    }
}
