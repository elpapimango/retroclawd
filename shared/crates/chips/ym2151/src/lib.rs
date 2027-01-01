//! Yamaha YM2151 (OPM): eight FM channels of four operators, two timers, a low-frequency oscillator and a noise generator.
//!
//! Written from the YM2151 Application Manual (register map, rates, algorithms, detune and LFO depths) and the envelope and phase
//! arithmetic the OPM shares with Yamaha's other FM chips. One output sample every 64 input clocks (62 500 Hz at the X68000's 4 MHz).
//! The YM3012 converter's floating-point rounding is not modelled.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Input clocks of one output sample.
pub const CLOCKS_PER_SAMPLE: u32 = 64;
/// Clocks the busy flag stays up after a data write (Application Manual: 68 clocks).
const BUSY_CLOCKS: u32 = 68;
const MAX_ATT: u32 = 1023;

struct Tables {
    /// -log2(sin) of a quarter wave, 4.8 fixed point.
    logsin: [u16; 256],
    /// 2^(1 - x/256) mantissa, 11 bits.
    exp: [u16; 256],
    /// Phase steps of octave 2 for each 1/64 semitone from C#.
    freq: [u32; 768],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Tables {
            logsin: [0; 256],
            exp: [0; 256],
            freq: [0; 768],
        };
        for (i, v) in t.logsin.iter_mut().enumerate() {
            let s = ((2 * i + 1) as f64 * std::f64::consts::PI / 1024.0).sin();
            *v = (-s.log2() * 256.0).round() as u16;
        }
        for (i, v) in t.exp.iter_mut().enumerate() {
            *v = (2f64.powf(1.0 - (i as f64 + 1.0) / 256.0) * 1024.0).round() as u16;
        }
        // Key code $4A is A4, 440 Hz with a 3.579545 MHz clock; C# is note 0 of its octave, eight semitones below it.
        let c_sharp_2 = 110.0 * 2f64.powf(-8.0 / 12.0) * f64::from(1 << 20) * 64.0 / 3_579_545.0;
        for (i, v) in t.freq.iter_mut().enumerate() {
            *v = (c_sharp_2 * 2f64.powf(i as f64 / 768.0)).round() as u32;
        }
        t
    })
}

/// Detune 1 in phase steps by key code (Application Manual, "DT1").
const DT1: [[u8; 32]; 4] = [
    [0; 32],
    [
        0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8,
        8, 8,
    ],
    [
        1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14,
        16, 16, 16, 16,
    ],
    [
        2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19,
        20, 22, 22, 22, 22,
    ],
];
/// Detune 2 in 1/64 semitones: 0, 600, 781 and 950 cents.
const DT2: [i32; 4] = [0, 384, 500, 608];

const EG_STEP: [[u8; 8]; 4] = [
    [0, 1, 0, 1, 0, 1, 0, 1],
    [0, 1, 0, 1, 1, 1, 0, 1],
    [0, 1, 1, 1, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 1],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Op {
    dt1: u8,
    mul: u8,
    tl: u8,
    ks: u8,
    ar: u8,
    am: bool,
    d1r: u8,
    dt2: u8,
    d2r: u8,
    d1l: u8,
    rr: u8,
    key: bool,
    stage: Stage,
    att: u32,
    phase: u32,
}

impl Op {
    fn rate(&self, ksv: u32) -> u32 {
        let r = match self.stage {
            Stage::Attack => u32::from(self.ar),
            Stage::Decay => u32::from(self.d1r),
            Stage::Sustain => u32::from(self.d2r),
            Stage::Release => u32::from(self.rr) * 2 + 1,
        };
        if r == 0 { 0 } else { (r * 2 + ksv).min(63) }
    }

    fn set_key(&mut self, on: bool, ksv: u32) {
        if on && !self.key {
            self.stage = Stage::Attack;
            self.phase = 0;
            if self.rate(ksv) >= 62 {
                self.att = 0;
                self.stage = Stage::Decay;
            }
        } else if !on && self.key {
            self.stage = Stage::Release;
        }
        self.key = on;
    }

    fn envelope(&mut self, counter: u32, ksv: u32) {
        if self.stage == Stage::Attack && self.att == 0 {
            self.stage = Stage::Decay;
        }
        let sustain = if self.d1l == 15 {
            31
        } else {
            u32::from(self.d1l)
        } * 32;
        if self.stage == Stage::Decay && self.att >= sustain {
            self.stage = Stage::Sustain;
        }
        let rate = self.rate(ksv);
        if rate < 2 {
            return;
        }
        let group = rate >> 2;
        let step = if group < 12 {
            let shift = 11 - group;
            if counter & ((1 << shift) - 1) != 0 {
                return;
            }
            u32::from(EG_STEP[(rate & 3) as usize][(counter >> shift & 7) as usize])
        } else if group == 15 {
            8
        } else {
            (1 + u32::from(
                rate & 3 != 0 && EG_STEP_HIGH[(rate & 3) as usize][(counter & 7) as usize],
            )) << (group - 12)
        };
        if self.stage == Stage::Attack {
            if rate < 62 {
                self.att -= ((self.att + 1) * step + 15) >> 4;
            }
        } else {
            self.att = (self.att + step).min(MAX_ATT);
        }
    }
}

/// Rates 48 to 59 step by one or two (times a power of two).
const EG_STEP_HIGH: [[bool; 8]; 4] = [
    [false; 8],
    [false, false, false, true, false, false, false, true],
    [false, true, false, true, false, true, false, true],
    [false, true, true, true, false, true, true, true],
];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Channel {
    left: bool,
    right: bool,
    fb: u8,
    con: u8,
    kc: u8,
    kf: u8,
    pms: u8,
    ams: u8,
    /// The last two outputs of M1, for the feedback.
    hist: [i32; 2],
    /// The operators' phase steps and the vibrato they were worked out with, until a register of the channel is written.
    #[serde(skip)]
    steps: Option<(i32, [u32; 4])>,
}

/// Slot order of the registers: M1, M2, C1, C2.
const M1: usize = 0;
const M2: usize = 1;
const C1: usize = 2;
const C2: usize = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ym2151 {
    regs: Vec<u8>,
    address: u8,
    ch: [Channel; 8],
    op: [[Op; 4]; 8],
    eg_counter: u32,
    eg_div: u8,
    lfo: u64,
    lfo_noise: u8,
    noise: u32,
    noise_count: u32,
    pmd: u8,
    amd: u8,
    timer_a: u32,
    timer_b: u32,
    status: u8,
    busy: u32,
    csm_off: bool,
    clocks: u32,
}

impl Default for Ym2151 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2151 {
    /// Whether every field of a deserialized chip is one its registers could have set.
    #[must_use]
    pub fn valid(&self) -> bool {
        let channel = |c: &Channel| {
            c.fb < 8
                && c.con < 8
                && c.kc < 128
                && c.kf < 64
                && c.pms < 8
                && c.ams < 4
                && c.hist.iter().all(|h| h.unsigned_abs() < 1 << 20)
        };
        let op = |o: &Op| {
            o.dt1 < 8
                && o.mul < 16
                && o.tl < 128
                && o.ks < 4
                && o.ar < 32
                && o.d1r < 32
                && o.dt2 < 4
                && o.d2r < 32
                && o.d1l < 16
                && o.rr < 16
                && o.att <= MAX_ATT
                && o.phase < 1 << 20
        };
        self.regs.len() == Self::new().regs.len()
            && self.eg_div < 3
            && self.pmd < 128
            && self.amd < 128
            && self.ch.iter().all(channel)
            && self.op.iter().flatten().all(op)
    }

    #[must_use]
    pub fn new() -> Self {
        let mut c = Self {
            regs: vec![0; 256],
            address: 0,
            ch: Default::default(),
            op: Default::default(),
            eg_counter: 0,
            eg_div: 0,
            lfo: 0,
            lfo_noise: 0,
            noise: 0x1_FFFF,
            noise_count: 0,
            pmd: 0,
            amd: 0,
            timer_a: 0,
            timer_b: 0,
            status: 0,
            busy: 0,
            csm_off: false,
            clocks: 0,
        };
        c.reset();
        c
    }

    /// The IC pin: every register 0, every operator silent.
    pub fn reset(&mut self) {
        for r in 0..=255u8 {
            self.set_register(r, 0);
        }
        for op in self.op.iter_mut().flatten() {
            op.att = MAX_ATT;
            op.stage = Stage::Release;
            op.key = false;
        }
        self.timer_a = self.period_a();
        self.timer_b = self.period_b();
        self.status = 0;
        self.busy = 0;
    }

    pub fn write_address(&mut self, v: u8) {
        self.address = v;
    }

    pub fn write_data(&mut self, v: u8) {
        self.busy = BUSY_CLOCKS;
        self.set_register(self.address, v);
    }

    /// Busy, timer B and timer A flags.
    #[must_use]
    pub fn status(&self) -> u8 {
        self.status | if self.busy > 0 { 0x80 } else { 0 }
    }

    #[must_use]
    pub fn registers(&self) -> &[u8] {
        &self.regs
    }

    /// The IRQ output, active.
    #[must_use]
    pub fn irq(&self) -> bool {
        let en = self.regs[0x14] >> 2;
        self.status & en & 3 != 0
    }

    /// The control output CT1 (register $1B bit 6) or CT2 (bit 7).
    #[must_use]
    pub fn ct(&self, n: u8) -> bool {
        self.regs[0x1B] >> (5 + n) & 1 != 0
    }

    fn period_a(&self) -> u32 {
        1024 - (u32::from(self.regs[0x10]) << 2 | u32::from(self.regs[0x11] & 3))
    }

    fn period_b(&self) -> u32 {
        16 * (256 - u32::from(self.regs[0x12]))
    }

    /// Timer B's first period: it counts a divider by 16 that runs all the time, so its first step comes with the divider's
    /// next (MAME's `ymfm_fm.ipp`). The samples since power-on are the envelope's steps of three.
    fn first_period_b(&self) -> u32 {
        let samples = self
            .eg_counter
            .wrapping_mul(3)
            .wrapping_add(u32::from(self.eg_div));
        self.period_b() - samples % 16
    }

    fn ksv(ch: &Channel, op: &Op) -> u32 {
        u32::from(ch.kc >> 2) >> (3 - op.ks)
    }

    pub fn set_register(&mut self, r: u8, v: u8) {
        let old = self.regs[usize::from(r)];
        self.regs[usize::from(r)] = v;
        let c = usize::from(r & 7);
        let slot = usize::from(r >> 3 & 3);
        // every register from $20 up is a channel's or one of its operators'
        if r >= 0x20 {
            self.ch[c].steps = None;
        }
        match r {
            0x01 if v & 2 != 0 => self.lfo = 0,
            0x08 => {
                let c = usize::from(v & 7);
                for (slot, bit) in [(M1, 3), (C1, 4), (M2, 5), (C2, 6)] {
                    let ksv = Self::ksv(&self.ch[c], &self.op[c][slot]);
                    self.op[c][slot].set_key(v >> bit & 1 != 0, ksv);
                }
            }
            0x14 => {
                if v & 0x10 != 0 {
                    self.status &= !1;
                }
                if v & 0x20 != 0 {
                    self.status &= !2;
                }
                if v & 1 != 0 && old & 1 == 0 {
                    self.timer_a = self.period_a();
                }
                if v & 2 != 0 && old & 2 == 0 {
                    self.timer_b = self.first_period_b();
                }
            }
            0x19 => {
                if v & 0x80 != 0 {
                    self.pmd = v & 0x7F;
                } else {
                    self.amd = v;
                }
            }
            0x20..=0x27 => {
                let ch = &mut self.ch[c];
                ch.left = v & 0x40 != 0;
                ch.right = v & 0x80 != 0;
                ch.fb = v >> 3 & 7;
                ch.con = v & 7;
            }
            0x28..=0x2F => self.ch[c].kc = v & 0x7F,
            0x30..=0x37 => self.ch[c].kf = v >> 2,
            0x38..=0x3F => {
                self.ch[c].pms = v >> 4 & 7;
                self.ch[c].ams = v & 3;
            }
            0x40..=0x5F => {
                self.op[c][slot].dt1 = v >> 4 & 7;
                self.op[c][slot].mul = v & 15;
            }
            0x60..=0x7F => self.op[c][slot].tl = v & 0x7F,
            0x80..=0x9F => {
                self.op[c][slot].ks = v >> 6;
                self.op[c][slot].ar = v & 31;
            }
            0xA0..=0xBF => {
                self.op[c][slot].am = v & 0x80 != 0;
                self.op[c][slot].d1r = v & 31;
            }
            0xC0..=0xDF => {
                self.op[c][slot].dt2 = v >> 6;
                self.op[c][slot].d2r = v & 31;
            }
            0xE0..=0xFF => {
                self.op[c][slot].d1l = v >> 4;
                self.op[c][slot].rr = v & 15;
            }
            _ => {}
        }
    }

    /// Input clocks until a timer that runs next overflows.
    #[must_use]
    pub fn next_timeout(&self) -> Option<u32> {
        let a = (self.regs[0x14] & 1 != 0).then_some(self.timer_a);
        let b = (self.regs[0x14] & 2 != 0).then_some(self.timer_b);
        [a, b]
            .into_iter()
            .flatten()
            .min()
            .map(|n| (n * CLOCKS_PER_SAMPLE).saturating_sub(self.clocks).max(1))
    }

    /// Lets `clocks` input clocks pass; each finished stereo sample goes to `out`.
    pub fn tick(&mut self, clocks: u32, mut out: impl FnMut(i32, i32)) {
        self.busy = self.busy.saturating_sub(clocks);
        self.clocks += clocks;
        while self.clocks >= CLOCKS_PER_SAMPLE {
            self.clocks -= CLOCKS_PER_SAMPLE;
            let (l, r) = self.sample();
            out(l, r);
        }
    }

    fn timers(&mut self) {
        let ctl = self.regs[0x14];
        if self.csm_off {
            self.csm_off = false;
            self.key_all(false);
        }
        if ctl & 1 != 0 {
            self.timer_a -= 1;
            if self.timer_a == 0 {
                self.timer_a = self.period_a();
                self.status |= 1;
                if ctl & 0x80 != 0 {
                    self.key_all(true);
                    self.csm_off = true;
                }
            }
        }
        if ctl & 2 != 0 {
            self.timer_b -= 1;
            if self.timer_b == 0 {
                self.timer_b = self.period_b();
                self.status |= 2;
            }
        }
    }

    /// CSM: timer A keys every operator on and off again.
    fn key_all(&mut self, on: bool) {
        for (ch, ops) in self.ch.iter().zip(&mut self.op) {
            for op in ops {
                let ksv = Self::ksv(ch, op);
                op.set_key(on, ksv);
            }
        }
    }

    /// The LFO's amplitude (0-255 times AMD) and pitch (-128 to 127 times PMD) now.
    fn lfo_values(&mut self) -> (u32, i32) {
        let before = self.lfo >> 28;
        let rate = self.regs[0x18];
        self.lfo = (self.lfo + ((16 + u64::from(rate & 15)) << (rate >> 4)) * 64) & ((1 << 36) - 1);
        let p = (self.lfo >> 28) as u32;
        let (am, pm): (u32, i32) = match self.regs[0x1B] & 3 {
            0 => (255 - p, if p < 128 { p as i32 } else { p as i32 - 256 }),
            1 => {
                if p < 128 {
                    (255, 127)
                } else {
                    (0, -128)
                }
            }
            2 => (
                if p < 128 { 255 - 2 * p } else { 2 * p - 256 },
                match p {
                    0..=63 => 2 * p as i32,
                    64..=191 => 255 - 2 * p as i32,
                    _ => 2 * p as i32 - 512,
                },
            ),
            _ => {
                if u64::from(p) != before {
                    self.lfo_noise = self.noise as u8;
                }
                (u32::from(self.lfo_noise), i32::from(self.lfo_noise as i8))
            }
        };
        (
            (am * u32::from(self.amd)) >> 7,
            (pm * i32::from(self.pmd)) >> 7,
        )
    }

    /// How far the LFO moves a channel's pitch, in 1/64 semitones.
    fn vibrato(ch: &Channel, pm: i32) -> i32 {
        match ch.pms {
            0 => 0,
            n @ 1..=5 => pm >> (6 - n),
            n => pm << (n - 5),
        }
    }

    fn phase_step(ch: &Channel, op: &Op, vib: i32) -> u32 {
        let note = i32::from(ch.kc & 15);
        let semitone = note - (note >> 2);
        let x = (i32::from(ch.kc >> 4) * 768
            + semitone * 64
            + i32::from(ch.kf)
            + vib
            + DT2[usize::from(op.dt2)])
        .clamp(0, 8 * 768 - 1) as usize;
        let mut step = (tables().freq[x % 768] << (x / 768)) >> 2;
        let detune = u32::from(DT1[usize::from(op.dt1 & 3)][usize::from(ch.kc >> 2)]);
        step = if op.dt1 & 4 != 0 {
            step.wrapping_sub(detune)
        } else {
            step + detune
        } & 0xF_FFFF;
        if op.mul == 0 {
            step >> 1
        } else {
            step * u32::from(op.mul)
        }
    }

    #[inline(always)]
    fn wave(t: &Tables, phase: u32, modulation: i32, att: u32) -> i32 {
        let p = ((phase >> 10) as i32 + modulation) as u32 & 0x3FF;
        let i = if p & 0x100 != 0 { !p & 0xFF } else { p & 0xFF };
        let l = u32::from(t.logsin[i as usize]) + (att << 2);
        let shift = l >> 8;
        let v = if shift > 12 {
            0
        } else {
            (i32::from(t.exp[(l & 0xFF) as usize]) << 2) >> shift
        };
        if p & 0x200 != 0 { -v } else { v }
    }

    fn sample(&mut self) -> (i32, i32) {
        self.timers();
        // the noise shift register runs at the clock over 32 times (32 - NFRQ)
        let nfrq = u32::from(self.regs[0x0F] & 31);
        self.noise_count += 2;
        while self.noise_count >= (32 - nfrq).max(1) {
            self.noise_count -= (32 - nfrq).max(1);
            let bit = (self.noise ^ self.noise >> 3) & 1;
            self.noise = self.noise >> 1 | bit << 16;
        }
        let (am, pm) = self.lfo_values();
        self.eg_div += 1;
        let eg = self.eg_div == 3;
        if eg {
            self.eg_div = 0;
            self.eg_counter = self.eg_counter.wrapping_add(1);
        }
        let waves = tables();
        let (mut left, mut right) = (0, 0);
        for (n, (ch, ops)) in self.ch.iter_mut().zip(&mut self.op).enumerate() {
            let vib = Self::vibrato(ch, pm);
            let steps = match ch.steps {
                Some((of, steps)) if of == vib => steps,
                _ => {
                    let steps = std::array::from_fn(|i| Self::phase_step(ch, &ops[i], vib));
                    ch.steps = Some((vib, steps));
                    steps
                }
            };
            let mut silent = true;
            for (op, step) in ops.iter_mut().zip(steps) {
                if eg {
                    let ksv = Self::ksv(ch, op);
                    op.envelope(self.eg_counter, ksv);
                }
                op.phase = op.phase.wrapping_add(step) & 0xF_FFFF;
                silent &= op.att >= MAX_ATT;
            }
            if silent {
                ch.hist = [0; 2];
                continue;
            }
            let am_shift = if ch.ams == 0 { 0 } else { am << (ch.ams - 1) };
            let run = |slot: usize, modulation: i32| {
                let op: &Op = &ops[slot];
                let att = op.att + (u32::from(op.tl) << 3) + if op.am { am_shift } else { 0 };
                if att >= MAX_ATT {
                    0
                } else {
                    Self::wave(waves, op.phase, modulation, att)
                }
            };
            let fb = if ch.fb == 0 {
                0
            } else {
                (ch.hist[0] + ch.hist[1]) >> (10 - ch.fb)
            };
            let m1 = run(M1, fb);
            ch.hist = [ch.hist[1], m1];
            let c2 = |modulation: i32| {
                if n == 7 && self.regs[0x0F] & 0x80 != 0 {
                    let op = &ops[C2];
                    let att = (op.att + (u32::from(op.tl) << 3)).min(MAX_ATT);
                    let v = ((MAX_ATT - att) << 3) as i32;
                    if self.noise & 1 != 0 { v } else { -v }
                } else {
                    run(C2, modulation)
                }
            };
            let v = match ch.con {
                0 => c2(run(M2, run(C1, m1 >> 1) >> 1) >> 1),
                1 => c2(run(M2, (m1 + run(C1, 0)) >> 1) >> 1),
                2 => c2((m1 + run(M2, run(C1, 0) >> 1)) >> 1),
                3 => c2((run(C1, m1 >> 1) + run(M2, 0)) >> 1),
                4 => run(C1, m1 >> 1) + c2(run(M2, 0) >> 1),
                5 => run(C1, m1 >> 1) + run(M2, m1 >> 1) + c2(m1 >> 1),
                6 => run(C1, m1 >> 1) + run(M2, 0) + c2(0),
                _ => m1 + run(C1, 0) + run(M2, 0) + c2(0),
            };
            if ch.left {
                left += v;
            }
            if ch.right {
                right += v;
            }
        }
        (left.clamp(-32768, 32767), right.clamp(-32768, 32767))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(c: &mut Ym2151, r: u8, v: u8) {
        c.write_address(r);
        c.write_data(v);
    }

    /// Channel 0, algorithm 7, only C2 heard, key code `kc`.
    fn tone(kc: u8) -> Ym2151 {
        let mut c = Ym2151::new();
        write(&mut c, 0x20, 0xC7);
        write(&mut c, 0x28, kc);
        for s in [0u8, 8, 16, 24] {
            write(&mut c, 0x40 + s, 1);
            write(&mut c, 0x60 + s, if s == 24 { 0 } else { 127 });
            write(&mut c, 0x80 + s, 31);
            write(&mut c, 0xE0 + s, 0x0F);
        }
        write(&mut c, 0x08, 0x78);
        c
    }

    fn run(c: &mut Ym2151, samples: usize) -> Vec<i32> {
        let mut v = Vec::new();
        c.tick(samples as u32 * 64, |l, _| v.push(l));
        v
    }

    fn frequency(v: &[i32], rate: f64) -> f64 {
        let ups: Vec<usize> = (1..v.len())
            .filter(|&i| v[i - 1] < 0 && v[i] >= 0)
            .collect();
        (ups.len() - 1) as f64 * rate / (ups[ups.len() - 1] - ups[0]) as f64
    }

    #[test]
    fn key_code_4a_is_a4_at_the_tv_clock_and_higher_at_4_mhz() {
        let v = run(&mut tone(0x4A), 60_000);
        let f = frequency(&v, 3_579_545.0 / 64.0);
        assert!((f - 440.0).abs() < 0.5, "{f}");
        let f = frequency(&v, 62_500.0);
        assert!((f - 491.7).abs() < 0.6, "{f}");
    }

    #[test]
    fn a_loud_operator_reaches_the_full_14_bit_range() {
        let v = run(&mut tone(0x4A), 2000);
        let peak = v.iter().max().unwrap();
        assert!((8000..=8192).contains(peak), "{peak}");
    }

    #[test]
    fn a_total_level_step_is_three_quarters_of_a_decibel() {
        let peak = |tl| {
            let mut c = tone(0x4A);
            write(&mut c, 0x78, tl);
            f64::from(*run(&mut c, 4000).iter().max().unwrap())
        };
        let db = 20.0 * (peak(0) / peak(8)).log10();
        assert!((db - 6.0).abs() < 0.1, "{db}");
    }

    #[test]
    fn key_off_releases_to_silence() {
        let mut c = tone(0x4A);
        run(&mut c, 1000);
        write(&mut c, 0x08, 0);
        run(&mut c, 20_000);
        assert!(run(&mut c, 100).iter().all(|&v| v == 0));
    }

    #[test]
    fn timer_a_sets_its_flag_and_interrupts_after_its_period() {
        let mut c = Ym2151::new();
        write(&mut c, 0x10, 0xFF);
        write(&mut c, 0x11, 0); // 1020: four samples
        write(&mut c, 0x14, 0x05);
        assert_eq!(c.next_timeout(), Some(256));
        run(&mut c, 3);
        assert!(!c.irq());
        run(&mut c, 1);
        assert!(c.irq() && c.status() & 1 != 0);
        write(&mut c, 0x14, 0x15);
        assert!(!c.irq());
    }

    #[test]
    fn timer_b_starts_with_the_divider_wherever_it_is() {
        for before in [0, 5, 16, 47] {
            let mut c = Ym2151::new();
            run(&mut c, before);
            write(&mut c, 0x12, 0xFF); // one step of the divider
            write(&mut c, 0x14, 0x0A);
            let first = 16 - before % 16;
            run(&mut c, first - 1);
            assert!(!c.irq(), "{before}");
            run(&mut c, 1);
            assert!(c.irq() && c.status() & 2 != 0, "{before}");
            // and whole periods from there
            write(&mut c, 0x14, 0x2A);
            run(&mut c, 15);
            assert!(!c.irq(), "{before}");
            run(&mut c, 1);
            assert!(c.irq(), "{before}");
        }
    }

    #[test]
    fn the_busy_flag_falls_after_68_clocks() {
        let mut c = Ym2151::new();
        write(&mut c, 0x20, 0);
        assert_eq!(c.status() & 0x80, 0x80);
        c.tick(68, |_, _| {});
        assert_eq!(c.status() & 0x80, 0);
    }

    #[test]
    fn a_slow_decay_takes_longer_than_a_fast_one() {
        let level = |d1r| {
            let mut c = tone(0x4A);
            write(&mut c, 0xB8, d1r);
            write(&mut c, 0xF8, 0xFF);
            write(&mut c, 0x08, 0);
            run(&mut c, 9000);
            write(&mut c, 0x08, 0x78);
            run(&mut c, 6000);
            *run(&mut c, 400).iter().max().unwrap()
        };
        assert!(
            level(10) > level(16) && level(16) > level(22),
            "{} {} {}",
            level(10),
            level(16),
            level(22)
        );
    }
}
