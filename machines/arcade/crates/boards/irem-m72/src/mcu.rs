//! The 8751 of an M72 game (facts I43 and I44): it plays samples, and shares 4 KB of RAM with the V30, where it leaves
//! the code the V30 starts with.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::sound::Latch;

/// Size of the shared RAM.
pub(crate) const SHARED: usize = 0x1000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Mcu {
    pub cpu: mcs51::Cpu,
    #[serde(skip)]
    rom: Arc<Vec<u8>>,
    pins: Pins,
}

/// What the 8751 is wired to.
#[derive(Clone, Serialize, Deserialize)]
struct Pins {
    /// The RAM, as the V30's bytes.
    shared: Vec<u8>,
    /// The V30 has written the last word, which interrupts the 8751 until that reads it.
    called: bool,
    /// The number of the sample to play; interrupts until acknowledged.
    command: Latch,
    #[serde(skip)]
    pcm: Arc<Vec<u8>>,
    sample_at: u32,
    /// A sample on its way to the converter, which is on port 1.
    sample: Option<u8>,
}

impl Mcu {
    pub(crate) fn new(rom: Arc<Vec<u8>>, pcm: Arc<Vec<u8>>) -> Self {
        Mcu {
            cpu: mcs51::Cpu::new(),
            rom,
            pins: Pins {
                shared: vec![0; SHARED],
                called: false,
                command: Latch::default(),
                pcm,
                sample_at: 0,
                sample: None,
            },
        }
    }

    pub(crate) fn attach(&mut self, other: &Mcu) {
        self.rom = other.rom.clone();
        self.pins.pcm = other.pins.pcm.clone();
    }

    pub(crate) fn fits(&self) -> bool {
        self.cpu.valid() && self.pins.shared.len() == SHARED
    }

    pub(crate) fn command(&mut self, value: u8) {
        self.pins.command.set(value);
        self.cpu.set_interrupt(1, true);
    }

    /// The shared RAM, as the V30 reads it.
    pub fn shared(&self, at: usize) -> u8 {
        self.pins.shared[at % SHARED]
    }

    pub(crate) fn set_shared(&mut self, at: usize, value: u8) {
        self.pins.shared[at % SHARED] = value;
        if at % SHARED >= SHARED - 2 {
            self.pins.called = true;
            self.cpu.set_interrupt(0, true);
        }
    }

    /// Runs one instruction; returns its machine cycles.
    pub(crate) fn step(&mut self) -> u32 {
        let before = (self.pins.called, self.pins.command.pending);
        let cycles = self.cpu.step(&self.rom, &mut self.pins);
        if before != (self.pins.called, self.pins.command.pending) {
            self.cpu.set_interrupt(0, self.pins.called);
            self.cpu.set_interrupt(1, self.pins.command.pending);
        }
        cycles
    }

    pub(crate) fn take_sample(&mut self) -> Option<u8> {
        self.pins.sample.take()
    }
}

impl mcs51::Bus for Pins {
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000 => {
                let len = self.pcm.len().max(1);
                let sample = self.pcm.get(self.sample_at as usize % len);
                self.sample_at = self.sample_at.wrapping_add(1);
                sample.copied().unwrap_or(0)
            }
            0x0002 => self.command.value,
            0xC000..=0xCFFF => {
                let at = usize::from(addr) - 0xC000;
                if at >= SHARED - 2 {
                    self.called = false;
                }
                self.shared[at]
            }
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        let value32 = u32::from(value);
        match addr {
            // the address counter: bits 5 to 12, which clears those below, and bits 13 on
            0x0000 => self.sample_at = self.sample_at & 0xFF_E000 | value32 << 5,
            0x0001 => self.sample_at = self.sample_at & 0x1FFF | value32 << 13,
            0x0002 => self.command.pending = false,
            0xC000..=0xCFFF => self.shared[usize::from(addr) - 0xC000] = value,
            _ => {}
        }
    }

    fn port_out(&mut self, port: usize, value: u8) {
        if port == 1 {
            self.sample = Some(value);
        }
    }
}
