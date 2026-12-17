//! The sound unit's side of the bus: the SPC700's 64 KB, the four I/O ports to the main CPU, three timers, the DSP window and
//! the 64-byte boot ROM (the documented IPL: it waits for the main CPU's upload handshake at ports 0-3).

use crate::dsp::Dsp;
use serde::{Deserialize, Serialize};

/// The IPL boot ROM, as documented in the public hardware references.
pub const IPL: [u8; 64] = [
    0xCD, 0xEF, 0xBD, 0xE8, 0x00, 0xC6, 0x1D, 0xD0, 0xFC, 0x8F, 0xAA, 0xF4, 0x8F, 0xBB, 0xF5, 0x78,
    0xCC, 0xF4, 0xD0, 0xFB, 0x2F, 0x19, 0xEB, 0xF4, 0xD0, 0xFC, 0x7E, 0xF4, 0xD0, 0x0B, 0xE4, 0xF5,
    0xCB, 0xF4, 0xD7, 0x00, 0xFC, 0xD0, 0xF3, 0xAB, 0x01, 0x10, 0xEF, 0x7E, 0xF4, 0x10, 0xEB, 0xBA,
    0xF6, 0xDA, 0x00, 0xBA, 0xF4, 0xC4, 0xF4, 0xDD, 0x5D, 0xD0, 0xDB, 0x1F, 0x00, 0x00, 0xC0, 0xFF,
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Apu {
    #[serde(with = "crate::state::boxed")]
    pub ram: Box<[u8; 65536]>,
    pub dsp: Dsp,
    pub cpu_to_apu: [u8; 4],
    pub apu_to_cpu: [u8; 4],
    boot: bool,
    dsp_addr: u8,
    ctrl: u8,
    target: [u8; 3],
    counter: [u8; 3],
    out: [u8; 3],
    acc: [u32; 3],
    dsp_acc: u32,
    /// Dev aid: when set, every access to the four ports is appended to `port_log` as `(who, port, value)` with `who` one of
    /// `W` (main CPU wrote), `R` (main CPU read), `w` (sound CPU wrote), `r` (sound CPU read).
    #[serde(skip)]
    pub trace_ports: bool,
    #[serde(skip)]
    pub port_log: Vec<(char, u8, u8)>,
}

impl Apu {
    /// Whether the fields a saved state sets are inside what the sound unit indexes with.
    pub fn check_state(&self) -> Result<(), String> {
        // between two ticks an accumulator is below its timer's period (128, 128, 16 cycles) and the DSP's below 32
        if self.dsp_acc >= 32 || self.acc[0] >= 128 || self.acc[1] >= 128 || self.acc[2] >= 16 {
            return Err("a sound timer is out of range".to_string());
        }
        self.dsp.check_state()
    }

    pub fn new() -> Apu {
        Apu {
            ram: Box::new([0; 65536]),
            dsp: Dsp::new(),
            cpu_to_apu: [0; 4],
            apu_to_cpu: [0; 4],
            boot: true,
            dsp_addr: 0,
            ctrl: 0x80,
            target: [0; 3],
            counter: [0; 3],
            out: [0; 3],
            acc: [0; 3],
            dsp_acc: 0,
            trace_ports: false,
            port_log: Vec::new(),
        }
    }

    /// Advance timers and the DSP by `cycles` SPC700 cycles.
    pub fn tick(&mut self, cycles: u32) {
        for t in 0..3 {
            if self.ctrl & (1 << t) == 0 {
                continue;
            }
            self.acc[t] += cycles;
            let period = if t == 2 { 16 } else { 128 };
            while self.acc[t] >= period {
                self.acc[t] -= period;
                self.counter[t] = self.counter[t].wrapping_add(1);
                if self.counter[t] == self.target[t] {
                    self.counter[t] = 0;
                    self.out[t] = (self.out[t] + 1) & 15;
                }
            }
        }
        self.dsp_acc += cycles;
        while self.dsp_acc >= 32 {
            self.dsp_acc -= 32;
            self.dsp.sample(&mut self.ram);
        }
    }
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl spc700::Bus for Apu {
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0xF2 => self.dsp_addr,
            0xF3 => self.dsp.read(self.dsp_addr),
            0xF4..=0xF7 => {
                let v = self.cpu_to_apu[(addr - 0xF4) as usize];
                if self.trace_ports {
                    self.port_log.push(('r', (addr - 0xF4) as u8, v));
                }
                v
            }
            0xFD..=0xFF => {
                let t = (addr - 0xFD) as usize;
                std::mem::take(&mut self.out[t])
            }
            0xF0 | 0xF1 | 0xFA..=0xFC => 0,
            0xFFC0..=0xFFFF if self.boot => IPL[(addr - 0xFFC0) as usize],
            _ => self.ram[addr as usize],
        }
    }

    fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0xF1 => {
                for t in 0..3 {
                    if v & (1 << t) != 0 && self.ctrl & (1 << t) == 0 {
                        self.counter[t] = 0;
                        self.out[t] = 0;
                        self.acc[t] = 0;
                    }
                }
                if v & 0x10 != 0 {
                    self.cpu_to_apu[0] = 0;
                    self.cpu_to_apu[1] = 0;
                }
                if v & 0x20 != 0 {
                    self.cpu_to_apu[2] = 0;
                    self.cpu_to_apu[3] = 0;
                }
                self.ctrl = v;
                self.boot = v & 0x80 != 0;
            }
            0xF2 => self.dsp_addr = v,
            0xF3 => {
                if self.dsp_addr < 0x80 {
                    self.dsp.write(self.dsp_addr, v);
                }
            }
            0xF4..=0xF7 => {
                self.apu_to_cpu[(addr - 0xF4) as usize] = v;
                if self.trace_ports {
                    self.port_log.push(('w', (addr - 0xF4) as u8, v));
                }
            }
            0xFA..=0xFC => self.target[(addr - 0xFA) as usize] = v,
            _ => {}
        }
        self.ram[addr as usize] = v;
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;

    #[test]
    fn timer_accumulators_at_or_above_their_period_are_refused() {
        assert!(Apu::new().check_state().is_ok());
        type Damage = fn(&mut Apu);
        let cases: [(&str, Damage); 4] = [
            ("dsp_acc", |a| a.dsp_acc = 32),
            ("timer 0", |a| a.acc[0] = 128),
            ("timer 1", |a| a.acc[1] = 128),
            ("timer 2", |a| a.acc[2] = 16),
        ];
        for (name, damage) in cases {
            let mut a = Apu::new();
            damage(&mut a);
            assert!(a.check_state().is_err(), "{name} was accepted");
        }
    }
}
