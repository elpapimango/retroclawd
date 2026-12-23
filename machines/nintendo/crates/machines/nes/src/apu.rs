//! The 2A03's sound unit: two pulse channels, triangle, noise and DMC, the frame counter, and the non-linear mixer. Written
//! from the nesdev wiki's register and timing descriptions. `tick` runs one CPU cycle.

use serde::{Deserialize, Serialize};

const LENGTHS: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];
const DUTY: [[u8; 8]; 4] = [
    [0, 1, 0, 0, 0, 0, 0, 0],
    [0, 1, 1, 0, 0, 0, 0, 0],
    [0, 1, 1, 1, 1, 0, 0, 0],
    [1, 0, 0, 1, 1, 1, 1, 1],
];
const NOISE_PERIODS: [u16; 16] = [
    4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068,
];
const DMC_RATES: [u16; 16] = [
    428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54,
];
const PAL_NOISE_PERIODS: [u16; 16] = [
    4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778,
];
const PAL_DMC_RATES: [u16; 16] = [
    398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50,
];
/// The frame counter's CPU cycles: the four quarter and half frames of the 4-step mode, then the last of the 5-step mode.
const STEPS: [u32; 5] = [7457, 14913, 22371, 29829, 37281];
const PAL_STEPS: [u32; 5] = [8313, 16627, 24939, 33253, 41565];
const TRIANGLE: [u8; 32] = [
    15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
    13, 14, 15,
];

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
struct Envelope {
    start: bool,
    looping: bool,
    constant: bool,
    period: u8,
    divider: u8,
    decay: u8,
}

impl Envelope {
    fn clock(&mut self) {
        if self.start {
            self.start = false;
            self.decay = 15;
            self.divider = self.period;
        } else if self.divider == 0 {
            self.divider = self.period;
            if self.decay > 0 {
                self.decay -= 1;
            } else if self.looping {
                self.decay = 15;
            }
        } else {
            self.divider -= 1;
        }
    }
    fn volume(&self) -> u8 {
        if self.constant {
            self.period
        } else {
            self.decay
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Pulse {
    ones_complement: bool,
    enabled: bool,
    duty: u8,
    step: u8,
    timer: u16,
    period: u16,
    length: u8,
    halt: bool,
    env: Envelope,
    sweep_enable: bool,
    sweep_period: u8,
    sweep_negate: bool,
    sweep_shift: u8,
    sweep_divider: u8,
    sweep_reload: bool,
}

impl Pulse {
    fn target(&self) -> u16 {
        let delta = self.period >> self.sweep_shift;
        if self.sweep_negate {
            self.period
                .wrapping_sub(delta)
                .wrapping_sub(if self.ones_complement { 1 } else { 0 })
        } else {
            self.period + delta
        }
    }
    fn muted(&self) -> bool {
        self.period < 8 || (!self.sweep_negate && self.target() > 0x7FF)
    }
    fn clock_sweep(&mut self) {
        if self.sweep_divider == 0 && self.sweep_enable && self.sweep_shift != 0 && !self.muted() {
            self.period = self.target() & 0x7FF;
        }
        if self.sweep_divider == 0 || self.sweep_reload {
            self.sweep_divider = self.sweep_period;
            self.sweep_reload = false;
        } else {
            self.sweep_divider -= 1;
        }
    }
    pub(crate) fn clock_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            self.step = (self.step + 1) & 7;
        } else {
            self.timer -= 1;
        }
    }
    /// `$4000`/`$4002`/`$4003` and their counterparts (register 0, 2 or 3); the sweep register is the 2A03's alone.
    pub(crate) fn write(&mut self, reg: u16, v: u8) {
        match reg {
            0 => {
                self.duty = v >> 6;
                self.halt = v & 0x20 != 0;
                self.env.looping = self.halt;
                self.env.constant = v & 0x10 != 0;
                self.env.period = v & 15;
            }
            2 => self.period = (self.period & 0x700) | u16::from(v),
            3 => {
                self.period = (self.period & 0xFF) | ((u16::from(v) & 7) << 8);
                if self.enabled {
                    self.length = LENGTHS[usize::from(v >> 3)];
                }
                self.step = 0;
                self.env.start = true;
            }
            _ => {}
        }
    }
    pub(crate) fn enable(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.length = 0;
        }
    }
    /// Whether a saved channel's duty and step are inside what they index.
    pub(crate) fn in_range(&self) -> bool {
        self.duty < 4 && self.step < 8
    }
    pub(crate) fn playing(&self) -> bool {
        self.length > 0
    }
    pub(crate) fn clock_envelope(&mut self) {
        self.env.clock();
    }
    pub(crate) fn clock_length(&mut self) {
        if !self.halt && self.length > 0 {
            self.length -= 1;
        }
    }
    /// The output of a channel without a sweep unit (the MMC5's), which no period mutes.
    pub(crate) fn unswept_output(&self) -> u8 {
        if !self.enabled
            || self.length == 0
            || DUTY[usize::from(self.duty & 3)][usize::from(self.step & 7)] == 0
        {
            0
        } else {
            self.env.volume()
        }
    }
    fn output(&self) -> u8 {
        if !self.enabled
            || self.length == 0
            || self.muted()
            || DUTY[self.duty as usize][self.step as usize] == 0
        {
            0
        } else {
            self.env.volume()
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Triangle {
    enabled: bool,
    control: bool,
    linear_reload_value: u8,
    linear: u8,
    linear_reload: bool,
    period: u16,
    timer: u16,
    step: u8,
    length: u8,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Noise {
    enabled: bool,
    env: Envelope,
    halt: bool,
    mode: bool,
    period: u16,
    timer: u16,
    shift: u16,
    length: u8,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Dmc {
    irq_enable: bool,
    irq: bool,
    looping: bool,
    rate: u16,
    timer: u16,
    output: u8,
    sample_addr: u16,
    sample_len: u16,
    addr: u16,
    remaining: u16,
    buffer: Option<u8>,
    shift: u8,
    bits: u8,
    silent: bool,
    /// A sample byte the CPU must fetch: the address, taken by the system (it stalls the CPU).
    pub dma_request: Option<u16>,
}

/// Mixer output (0..1 for all channels at full volume) to 16-bit samples. 51200 puts the level of the music in the games on the
/// reference's (Mesen's output was 1.23-1.26 times ours at the earlier 64000, with the same envelope).
const OUTPUT_GAIN: f64 = 51200.0;

#[derive(Clone, Serialize, Deserialize)]
pub struct Apu {
    p1: Pulse,
    p2: Pulse,
    tri: Triangle,
    noise: Noise,
    dmc: Dmc,
    cycle: u64,
    frame_cycle: u32,
    five_step: bool,
    irq_inhibit: bool,
    frame_irq: bool,
    reset_delay: u8,
    pending_mode: Option<bool>,
    // resampling
    sample_acc: f64,
    sample_n: u32,
    sample_phase: f64,
    hp: f64,
    hp_prev_in: f64,
    pub samples: Vec<i16>,
    pub sample_rate: f64,
    pub clock_hz: f64,
    /// The last `mix` inputs (pulses, triangle, noise, DMC) and what they gave: the channels change a few times in a hundred
    /// cycles, the mixer's divisions ran every cycle (profile of 2026-12-12: 19 % of the NES). Not saved.
    #[serde(skip)]
    mix_memo: Option<([u8; 4], f64)>,
    /// The PAL sound unit (2A07): its own noise, DMC and frame counter numbers. Set from the machine, not from a state.
    #[serde(skip)]
    pub(crate) pal: bool,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    /// Channel and frame counter state (the registers cannot be read back), for the debugger's dumps.
    pub(crate) fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("triangle_period", self.tri.period.into()),
            ("triangle_length", self.tri.length.into()),
            ("noise_period", self.noise.period.into()),
            ("noise_length", self.noise.length.into()),
            ("noise_volume", self.noise.env.period.into()),
            ("dmc_rate", self.dmc.rate.into()),
            ("dmc_address", self.dmc.addr.into()),
            ("dmc_remaining", self.dmc.remaining.into()),
            ("dmc_output", self.dmc.output.into()),
            ("five_step", self.five_step.into()),
            ("irq_inhibit", self.irq_inhibit.into()),
            ("frame_irq", self.frame_irq.into()),
        ]
    }

    /// Whether the fields a saved state sets are inside what the channels index with.
    pub fn check_state(&self) -> Result<(), String> {
        if !self.p1.in_range() || !self.p2.in_range() {
            return Err("a pulse channel's duty or step is out of range".to_string());
        }
        if self.tri.step >= 32 {
            return Err("the triangle's step is out of range".to_string());
        }
        if self.samples.len() > 1 << 20 {
            return Err("too many unplayed samples".to_string());
        }
        Ok(())
    }

    pub fn new_tv(tv: crate::Tv) -> Apu {
        let mut a = Apu::new();
        if tv == crate::Tv::Pal {
            a.pal = true;
            a.noise.period = PAL_NOISE_PERIODS[0];
            a.dmc.rate = PAL_DMC_RATES[0];
        }
        a
    }

    pub fn new() -> Apu {
        let mut a = Apu {
            pal: false,
            p1: Pulse {
                ones_complement: true,
                ..Pulse::default()
            },
            p2: Pulse::default(),
            tri: Triangle::default(),
            noise: Noise {
                shift: 1,
                period: NOISE_PERIODS[0],
                ..Noise::default()
            },
            dmc: Dmc {
                rate: DMC_RATES[0],
                silent: true,
                ..Dmc::default()
            },
            cycle: 0,
            frame_cycle: 0,
            five_step: false,
            irq_inhibit: false,
            frame_irq: false,
            reset_delay: 0,
            pending_mode: None,
            sample_acc: 0.0,
            sample_n: 0,
            sample_phase: 0.0,
            hp: 0.0,
            hp_prev_in: 0.0,
            mix_memo: None,
            samples: Vec::new(),
            sample_rate: 48000.0,
            clock_hz: 1_789_773.0,
        };
        a.dmc.bits = 8;
        a
    }

    pub fn irq(&self) -> bool {
        self.frame_irq || self.dmc.irq
    }

    pub fn read_status(&mut self) -> u8 {
        let mut s = 0;
        if self.p1.length > 0 {
            s |= 1;
        }
        if self.p2.length > 0 {
            s |= 2;
        }
        if self.tri.length > 0 {
            s |= 4;
        }
        if self.noise.length > 0 {
            s |= 8;
        }
        if self.dmc.remaining > 0 {
            s |= 0x10;
        }
        if self.frame_irq {
            s |= 0x40;
        }
        if self.dmc.irq {
            s |= 0x80;
        }
        self.frame_irq = false;
        s
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0x4000 | 0x4004 => {
                let p = if addr == 0x4000 {
                    &mut self.p1
                } else {
                    &mut self.p2
                };
                p.write(0, v);
            }
            0x4001 | 0x4005 => {
                let p = if addr == 0x4001 {
                    &mut self.p1
                } else {
                    &mut self.p2
                };
                p.sweep_enable = v & 0x80 != 0;
                p.sweep_period = (v >> 4) & 7;
                p.sweep_negate = v & 8 != 0;
                p.sweep_shift = v & 7;
                p.sweep_reload = true;
            }
            0x4002 | 0x4006 => {
                let p = if addr == 0x4002 {
                    &mut self.p1
                } else {
                    &mut self.p2
                };
                p.write(2, v);
            }
            0x4003 | 0x4007 => {
                let p = if addr == 0x4003 {
                    &mut self.p1
                } else {
                    &mut self.p2
                };
                p.write(3, v);
            }
            0x4008 => {
                self.tri.control = v & 0x80 != 0;
                self.tri.linear_reload_value = v & 0x7F;
            }
            0x400A => self.tri.period = (self.tri.period & 0x700) | v as u16,
            0x400B => {
                self.tri.period = (self.tri.period & 0xFF) | ((v as u16 & 7) << 8);
                if self.tri.enabled {
                    self.tri.length = LENGTHS[(v >> 3) as usize];
                }
                self.tri.linear_reload = true;
            }
            0x400C => {
                self.noise.halt = v & 0x20 != 0;
                self.noise.env.looping = self.noise.halt;
                self.noise.env.constant = v & 0x10 != 0;
                self.noise.env.period = v & 15;
            }
            0x400E => {
                self.noise.mode = v & 0x80 != 0;
                let periods = if self.pal {
                    &PAL_NOISE_PERIODS
                } else {
                    &NOISE_PERIODS
                };
                self.noise.period = periods[(v & 15) as usize];
            }
            0x400F => {
                if self.noise.enabled {
                    self.noise.length = LENGTHS[(v >> 3) as usize];
                }
                self.noise.env.start = true;
            }
            0x4010 => {
                self.dmc.irq_enable = v & 0x80 != 0;
                if !self.dmc.irq_enable {
                    self.dmc.irq = false;
                }
                self.dmc.looping = v & 0x40 != 0;
                self.dmc.rate =
                    (if self.pal { &PAL_DMC_RATES } else { &DMC_RATES })[(v & 15) as usize];
            }
            0x4011 => self.dmc.output = v & 0x7F,
            0x4012 => self.dmc.sample_addr = 0xC000 | (v as u16) << 6,
            0x4013 => self.dmc.sample_len = (v as u16) << 4 | 1,
            0x4015 => {
                self.p1.enabled = v & 1 != 0;
                self.p2.enabled = v & 2 != 0;
                self.tri.enabled = v & 4 != 0;
                self.noise.enabled = v & 8 != 0;
                if !self.p1.enabled {
                    self.p1.length = 0;
                }
                if !self.p2.enabled {
                    self.p2.length = 0;
                }
                if !self.tri.enabled {
                    self.tri.length = 0;
                }
                if !self.noise.enabled {
                    self.noise.length = 0;
                }
                self.dmc.irq = false;
                if v & 0x10 == 0 {
                    self.dmc.remaining = 0;
                } else if self.dmc.remaining == 0 {
                    self.dmc.addr = self.dmc.sample_addr;
                    self.dmc.remaining = self.dmc.sample_len;
                    self.dmc_fill();
                }
            }
            0x4017 => {
                self.irq_inhibit = v & 0x40 != 0;
                if self.irq_inhibit {
                    self.frame_irq = false;
                }
                // The new mode takes effect 3 or 4 cycles later, depending on the cycle parity of the write.
                self.pending_mode = Some(v & 0x80 != 0);
                self.reset_delay = if self.cycle & 1 == 0 { 3 } else { 4 };
            }
            _ => {}
        }
    }

    fn dmc_fill(&mut self) {
        if self.dmc.buffer.is_none() && self.dmc.remaining > 0 && self.dmc.dma_request.is_none() {
            self.dmc.dma_request = Some(self.dmc.addr);
        }
    }

    /// The system fetched the DMC sample byte it asked for.
    pub fn dmc_dma_done(&mut self, byte: u8) {
        self.dmc.dma_request = None;
        self.dmc.buffer = Some(byte);
        self.dmc.addr = if self.dmc.addr == 0xFFFF {
            0x8000
        } else {
            self.dmc.addr + 1
        };
        self.dmc.remaining -= 1;
        if self.dmc.remaining == 0 {
            if self.dmc.looping {
                self.dmc.addr = self.dmc.sample_addr;
                self.dmc.remaining = self.dmc.sample_len;
            } else if self.dmc.irq_enable {
                self.dmc.irq = true;
            }
        }
    }

    pub fn dmc_request(&self) -> Option<u16> {
        self.dmc.dma_request
    }

    fn quarter(&mut self) {
        self.p1.env.clock();
        self.p2.env.clock();
        self.noise.env.clock();
        if self.tri.linear_reload {
            self.tri.linear = self.tri.linear_reload_value;
        } else if self.tri.linear > 0 {
            self.tri.linear -= 1;
        }
        if !self.tri.control {
            self.tri.linear_reload = false;
        }
    }

    fn half(&mut self) {
        for p in [&mut self.p1, &mut self.p2] {
            if !p.halt && p.length > 0 {
                p.length -= 1;
            }
            p.clock_sweep();
        }
        if !self.tri.control && self.tri.length > 0 {
            self.tri.length -= 1;
        }
        if !self.noise.halt && self.noise.length > 0 {
            self.noise.length -= 1;
        }
    }

    fn frame_step(&mut self) {
        let c = self.frame_cycle;
        let [first, second, third, fourth, fifth] = if self.pal { PAL_STEPS } else { STEPS };
        if c == first || c == third {
            self.quarter();
        } else if c == second || (!self.five_step && c == fourth) || (self.five_step && c == fifth)
        {
            self.quarter();
            self.half();
        }
        // the frame interrupt stands for the cycle before the 4-step mode's last step, that step and the one after it
        if !self.five_step && (fourth - 1..=fourth + 1).contains(&c) && !self.irq_inhibit {
            self.frame_irq = true;
        }
        if (!self.five_step && c == fourth + 1) || (self.five_step && c == fifth + 1) {
            self.frame_cycle = 1; // this cycle is cycle 0 of the next frame
            return;
        }
        self.frame_cycle += 1;
    }

    /// One CPU cycle. `external` is what the cartridge's own sound channels put on the line, on the mixer's scale.
    pub fn tick(&mut self, external: f64) {
        self.cycle += 1;
        if self.reset_delay > 0 {
            self.reset_delay -= 1;
            if self.reset_delay == 0
                && let Some(mode) = self.pending_mode.take()
            {
                self.five_step = mode;
                self.frame_cycle = 0;
                if mode {
                    self.quarter();
                    self.half();
                }
            }
        }
        self.frame_step();

        // triangle: every CPU cycle
        if self.tri.timer == 0 {
            self.tri.timer = self.tri.period;
            if self.tri.length > 0 && self.tri.linear > 0 {
                self.tri.step = (self.tri.step + 1) & 31;
            }
        } else {
            self.tri.timer -= 1;
        }
        // pulses: every second CPU cycle
        if self.cycle & 1 == 0 {
            self.p1.clock_timer();
            self.p2.clock_timer();
        }
        // noise
        if self.noise.timer == 0 {
            self.noise.timer = self.noise.period - 1;
            let n = &mut self.noise;
            let fb = (n.shift & 1) ^ ((n.shift >> if n.mode { 6 } else { 1 }) & 1);
            n.shift = (n.shift >> 1) | (fb << 14);
        } else {
            self.noise.timer -= 1;
        }
        // DMC
        self.clock_dmc();

        let mix = self.mix() + external;
        self.resample(mix);
    }

    fn clock_dmc(&mut self) {
        let d = &mut self.dmc;
        if d.timer == 0 {
            d.timer = d.rate - 1;
            if !d.silent {
                if d.shift & 1 != 0 {
                    if d.output <= 125 {
                        d.output += 2;
                    }
                } else if d.output >= 2 {
                    d.output -= 2;
                }
                d.shift >>= 1;
            }
            d.bits -= 1;
            if d.bits == 0 {
                d.bits = 8;
                match d.buffer.take() {
                    Some(b) => {
                        d.shift = b;
                        d.silent = false;
                    }
                    None => d.silent = true,
                }
                self.dmc_fill();
            }
        } else {
            d.timer -= 1;
        }
    }

    fn mix(&mut self) -> f64 {
        let p = self.p1.output() + self.p2.output();
        let t = TRIANGLE[self.tri.step as usize];
        let n = if self.noise.length > 0 && self.noise.shift & 1 == 0 {
            self.noise.env.volume()
        } else {
            0
        };
        let key = [p, t, n, self.dmc.output];
        if let Some((last, value)) = self.mix_memo
            && last == key
        {
            return value;
        }
        let value = Self::mix_of(key);
        self.mix_memo = Some((key, value));
        value
    }

    /// What two pulse channels of the given total level and a sample channel (0-127) add to the mixer's output.
    pub(crate) fn external_mix(pulses: u8, sample: u8) -> f64 {
        Self::mix_of([pulses, 0, 0, sample])
    }

    /// The nonlinear mixer's formulas for the channel levels `[pulses, triangle, noise, DMC]`.
    fn mix_of([p, t, n, d]: [u8; 4]) -> f64 {
        let (p, t, n, d) = (f64::from(p), f64::from(t), f64::from(n), f64::from(d));
        let pulse_out = if p == 0.0 {
            0.0
        } else {
            95.88 / (8128.0 / p + 100.0)
        };
        let tnd = t / 8227.0 + n / 12241.0 + d / 22638.0;
        let tnd_out = if tnd == 0.0 {
            0.0
        } else {
            159.79 / (1.0 / tnd + 100.0)
        };
        pulse_out + tnd_out
    }

    fn resample(&mut self, x: f64) {
        self.sample_acc += x;
        self.sample_n += 1;
        self.sample_phase += self.sample_rate;
        if self.sample_phase >= self.clock_hz {
            self.sample_phase -= self.clock_hz;
            let avg = self.sample_acc / self.sample_n as f64;
            self.sample_acc = 0.0;
            self.sample_n = 0;
            // first-order high-pass (about 37 Hz) takes out the mixer's DC offset
            let r = 0.9952;
            self.hp = r * (self.hp + avg - self.hp_prev_in);
            self.hp_prev_in = avg;
            let s = (self.hp * OUTPUT_GAIN).clamp(-32768.0, 32767.0) as i16;
            self.samples.push(s);
            self.samples.push(s);
        }
    }

    pub fn reset(&mut self) {
        self.write(0x4015, 0);
        self.frame_irq = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mix_memo_returns_what_the_formulas_give_for_the_inputs_in_any_order() {
        let mut apu = Apu::new();
        // (triangle step, noise level, DMC level): repeats and returns to an earlier input, which the memo must not confuse
        let inputs: [(u8, u8, u8); 7] = [
            (0, 0, 0),
            (7, 9, 3),
            (7, 9, 3),
            (15, 0, 64),
            (31, 15, 127),
            (7, 9, 3),
            (0, 0, 0),
        ];
        for (round, (step, noise, dmc)) in inputs.into_iter().enumerate() {
            apu.tri.step = step;
            apu.noise.length = 1;
            apu.noise.shift = 0;
            apu.noise.env.constant = true;
            apu.noise.env.period = noise;
            apu.dmc.output = dmc;
            let key = [
                apu.p1.output() + apu.p2.output(),
                TRIANGLE[usize::from(step)],
                noise,
                dmc,
            ];
            assert_eq!(
                apu.mix().to_bits(),
                Apu::mix_of(key).to_bits(),
                "round {round}"
            );
        }
        assert!(apu.mix_memo.is_some());
    }
}
