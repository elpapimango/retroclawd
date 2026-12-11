//! The S-DSP: eight BRR voices with envelopes, pitch modulation, noise, the echo unit with its FIR filter and the mixer,
//! computing one stereo sample per 32 SPC700 cycles (32 kHz). Written from the public descriptions of the register map and the
//! BRR, envelope and echo algorithms. The Gaussian interpolation kernel is **computed** (a Gaussian whose four taps sum to
//! 2048 at every phase), not the console's table: see docs/decisions/nes-snes.md.

const RATE_PERIODS: [u32; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

fn rate_hit(counter: u32, rate: usize) -> bool {
    let period = RATE_PERIODS[rate];
    if period == 0 {
        return false;
    }
    let offset = if period.is_multiple_of(3) {
        1040
    } else if period.is_multiple_of(5) {
        536
    } else {
        0
    };
    (counter + offset).is_multiple_of(period)
}

use serde::{Deserialize, Serialize};

/// kernel[phase] = the four taps for a fractional position phase/256 between samples 1 and 2
fn gauss_table() -> Vec<[i32; 4]> {
    let sigma = 0.62f64;
    (0..256)
        .map(|p| {
            let f = p as f64 / 256.0;
            let w: Vec<f64> = [1.0 + f, f, 1.0 - f, 2.0 - f]
                .iter()
                .map(|d| (-(d * d) / (2.0 * sigma * sigma)).exp())
                .collect();
            let sum: f64 = w.iter().sum();
            let mut t = [0i32; 4];
            for i in 0..4 {
                t[i] = (w[i] / sum * 2048.0).round() as i32;
            }
            t
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum EnvMode {
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Serialize, Deserialize)]
struct Voice {
    brr_addr: u16,
    brr_pos: u8,
    block_header: u8,
    /// The decoded samples of the current block, the position of the next one, and the last four that entered the filter.
    block: [i16; 16],
    hist: [i16; 4],
    p1: i32,
    p2: i32,
    counter: u16,
    env: i32,
    mode: EnvMode,
    kon_delay: u8,
    started: bool,
    outx: i16,
}

impl Voice {
    fn new() -> Voice {
        Voice {
            brr_addr: 0,
            brr_pos: 0,
            block_header: 0,
            block: [0; 16],
            hist: [0; 4],
            p1: 0,
            p2: 0,
            counter: 0,
            env: 0,
            mode: EnvMode::Release,
            kon_delay: 0,
            started: false,
            outx: 0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Dsp {
    #[serde(with = "crate::state::array")]
    pub regs: [u8; 128],
    voices: [Voice; 8],
    counter: u32,
    noise: i32,
    noise_counter: u32,
    kon_latch: u8,
    koff_latch: u8,
    echo_pos: u32,
    echo_len_left: u32,
    fir_hist: [[i32; 2]; 8],
    fir_pos: usize,
    #[serde(skip, default = "gauss_table")]
    gauss: Vec<[i32; 4]>,
    pub samples: Vec<i16>,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp {
    pub fn new() -> Dsp {
        let mut regs = [0u8; 128];
        regs[0x6C] = 0xE0; // muted, echo writes off, reset
        Dsp {
            regs,
            voices: std::array::from_fn(|_| Voice::new()),
            counter: 0,
            noise: 0x4000,
            noise_counter: 0,
            kon_latch: 0,
            koff_latch: 0,
            echo_pos: 0,
            echo_len_left: 0,
            fir_hist: [[0; 2]; 8],
            fir_pos: 0,
            gauss: gauss_table(),
            samples: Vec::new(),
        }
    }

    /// Whether the fields a saved state sets are inside what the sound code indexes with.
    pub fn check_state(&self) -> Result<(), String> {
        if self.fir_pos >= 8 {
            return Err("the echo filter position is out of range".to_string());
        }
        if self.samples.len() > 1 << 20 {
            return Err("too many unplayed samples".to_string());
        }
        // the longest echo buffer is 15 * 2048 bytes, a tick counter stays under 0x7800, the envelope under 0x800
        if self.echo_pos >= 15 * 2048 || self.counter > 0x77FF || self.noise_counter > 0xFFFF_0000 {
            return Err("a sound counter is out of range".to_string());
        }
        for v in &self.voices {
            if v.brr_pos >= 16 {
                return Err("a voice's sample position is out of range".to_string());
            }
            if !(0..=0x7FF).contains(&v.env) {
                return Err("a voice's envelope is out of range".to_string());
            }
            if !(-32768..=32767).contains(&v.p1) || !(-32768..=32767).contains(&v.p2) {
                return Err("a voice's filter history is out of range".to_string());
            }
        }
        Ok(())
    }

    pub fn read(&self, addr: u8) -> u8 {
        self.regs[(addr & 0x7F) as usize]
    }

    pub fn write(&mut self, addr: u8, v: u8) {
        let a = (addr & 0x7F) as usize;
        match a {
            0x4C => self.kon_latch |= v,
            0x5C => self.koff_latch = v,
            0x7C => self.regs[a] = 0, // ENDX: any write clears it
            _ => self.regs[a] = v,
        }
        if a != 0x7C {
            self.regs[a] = v;
        }
    }

    fn vreg(&self, v: usize, r: usize) -> u8 {
        self.regs[v * 16 + r]
    }

    fn decode_block(&mut self, v: usize, ram: &[u8; 65536]) {
        let addr = self.voices[v].brr_addr as usize;
        let header = ram[addr];
        self.voices[v].block_header = header;
        let range = header >> 4;
        let filter = (header >> 2) & 3;
        let vo = &mut self.voices[v];
        for i in 0..16 {
            let byte = ram[(addr + 1 + i / 2) & 0xFFFF];
            let nib = if i & 1 == 0 { byte >> 4 } else { byte & 15 } as i32;
            let nib = if nib >= 8 { nib - 16 } else { nib };
            let mut s = if range <= 12 {
                (nib << range) >> 1
            } else if nib < 0 {
                -2048
            } else {
                0
            };
            let (v1, v2) = (vo.p1, vo.p2);
            match filter {
                1 => s += v1 + ((-v1) >> 4),
                2 => s += 2 * v1 + ((-3 * v1) >> 5) - v2 + (v2 >> 4),
                3 => s += 2 * v1 + ((-13 * v1) >> 6) - v2 + ((3 * v2) >> 4),
                _ => {}
            }
            let s = s.clamp(-32768, 32767);
            // 15 bits are kept: the value is doubled as a 16-bit wrap, the filters see it halved again
            let stored = (s << 1) as i16;
            vo.block[i] = stored;
            vo.p2 = vo.p1;
            vo.p1 = (stored >> 1) as i32;
        }
    }

    /// One 32 kHz sample. `ram` is the SPC700's memory (BRR data and the echo buffer live there).
    pub fn sample(&mut self, ram: &mut [u8; 65536]) {
        let flg = self.regs[0x6C];
        let dir = (self.regs[0x5D] as usize) << 8;
        let kon = std::mem::take(&mut self.kon_latch);
        let koff = self.koff_latch;
        let (mut left, mut right) = (0i32, 0i32);
        let (mut echo_l, mut echo_r) = (0i32, 0i32);
        let mut prev_out = 0i32;

        // noise
        let noise_rate = (flg & 31) as usize;
        if rate_hit(self.counter, noise_rate) {
            let fb = (self.noise ^ (self.noise >> 1)) & 1;
            self.noise = ((self.noise >> 1) | (fb << 14)) & 0x7FFF;
        }

        for v in 0..8 {
            if kon & (1 << v) != 0 {
                let srcn = self.vreg(v, 4) as usize;
                let entry = dir + srcn * 4;
                let start = ram[entry & 0xFFFF] as u16 | (ram[(entry + 1) & 0xFFFF] as u16) << 8;
                let vo = &mut self.voices[v];
                vo.brr_addr = start;
                vo.brr_pos = 0;
                vo.kon_delay = 5;
                vo.started = false;
                vo.env = 0;
                vo.mode = EnvMode::Attack;
                vo.counter = 0;
                vo.hist = [0; 4];
                vo.p1 = 0;
                vo.p2 = 0;
                self.regs[0x7C] &= !(1 << v);
            }
            if flg & 0x80 != 0 || koff & (1 << v) != 0 {
                self.voices[v].mode = EnvMode::Release;
                if flg & 0x80 != 0 {
                    self.voices[v].env = 0;
                }
            }
            if self.voices[v].kon_delay > 0 {
                self.voices[v].kon_delay -= 1;
                if self.voices[v].kon_delay == 0 {
                    self.decode_block(v, ram);
                    self.voices[v].started = true;
                }
            }
            let mut out = 0i32;
            if self.voices[v].started {
                // pitch (with modulation by the previous voice)
                let mut pitch = self.vreg(v, 2) as i32 | ((self.vreg(v, 3) as i32 & 0x3F) << 8);
                if v > 0 && self.regs[0x2D] & (1 << v) != 0 {
                    pitch += ((prev_out >> 5) * pitch) >> 10;
                }
                let pitch = pitch.clamp(0, 0x3FFF) as u32;
                // interpolate from the four most recent decoded samples
                let phase = ((self.voices[v].counter >> 4) & 0xFF) as usize;
                let k = self.gauss[phase];
                let vo = &self.voices[v];
                let at = |i: usize| vo.hist[i] as i32;
                let interp = ((at(0) * k[0] + at(1) * k[1] + at(2) * k[2] + at(3) * k[3]) >> 11)
                    .clamp(-32768, 32767);
                let mut s = interp;
                if self.regs[0x3D] & (1 << v) != 0 {
                    s = ((self.noise << 1) as i16) as i32;
                }
                // envelope
                self.step_envelope(v);
                let env = self.voices[v].env;
                out = (s * env) >> 11;
                self.voices[v].outx = (out >> 8) as i16;
                self.regs[v * 16 + 8] = (env >> 4) as u8;
                self.regs[v * 16 + 9] = (out >> 8) as u8;
                // advance
                let counter = self.voices[v].counter as u32 + pitch;
                let steps = counter >> 12;
                self.voices[v].counter = (counter & 0xFFF) as u16;
                for _ in 0..steps {
                    let vo = &mut self.voices[v];
                    let s = vo.block[vo.brr_pos as usize];
                    vo.hist = [vo.hist[1], vo.hist[2], vo.hist[3], s];
                    vo.brr_pos += 1;
                    if vo.brr_pos >= 16 {
                        vo.brr_pos = 0;
                        self.next_block(v, ram, dir);
                    }
                }
            }
            prev_out = out;
            let (vl, vr) = (self.vreg(v, 0) as i8 as i32, self.vreg(v, 1) as i8 as i32);
            left += (out * vl) >> 7;
            right += (out * vr) >> 7;
            if self.regs[0x4D] & (1 << v) != 0 {
                echo_l += (out * vl) >> 7;
                echo_r += (out * vr) >> 7;
            }
        }
        left = left.clamp(-32768, 32767);
        right = right.clamp(-32768, 32767);

        // echo
        let esa = (self.regs[0x6D] as u32) << 8;
        let edl = (self.regs[0x7D] & 15) as u32;
        let echo_len = if edl == 0 { 4 } else { edl * 2048 };
        let ea = ((esa + self.echo_pos) & 0xFFFF) as usize;
        let rd = |r: &[u8; 65536], a: usize| -> i32 {
            (r[a & 0xFFFF] as u16 | (r[(a + 1) & 0xFFFF] as u16) << 8) as i16 as i32
        };
        let (el, er) = (rd(ram, ea) >> 1, rd(ram, ea + 2) >> 1);
        self.fir_hist[self.fir_pos] = [el, er];
        let mut fl = 0i32;
        let mut fr = 0i32;
        for t in 0..8 {
            let c = self.regs[t * 16 + 0x0F] as i8 as i32;
            let h = self.fir_hist[(self.fir_pos + 1 + t) & 7];
            fl += h[0] * c;
            fr += h[1] * c;
        }
        self.fir_pos = (self.fir_pos + 7) & 7;
        let (fl, fr) = (
            (fl >> 6).clamp(-32768, 32767),
            (fr >> 6).clamp(-32768, 32767),
        );
        let (mvl, mvr) = (self.regs[0x0C] as i8 as i32, self.regs[0x1C] as i8 as i32);
        let (evl, evr) = (self.regs[0x2C] as i8 as i32, self.regs[0x3C] as i8 as i32);
        let out_l = ((left * mvl) >> 7) + ((fl * evl) >> 7);
        let out_r = ((right * mvr) >> 7) + ((fr * evr) >> 7);
        if flg & 0x20 == 0 {
            let efb = self.regs[0x0D] as i8 as i32;
            let wl = (echo_l + ((fl * efb) >> 7)).clamp(-32768, 32767) as i16 as u16;
            let wr = (echo_r + ((fr * efb) >> 7)).clamp(-32768, 32767) as i16 as u16;
            ram[ea & 0xFFFF] = wl as u8;
            ram[(ea + 1) & 0xFFFF] = (wl >> 8) as u8;
            ram[(ea + 2) & 0xFFFF] = wr as u8;
            ram[(ea + 3) & 0xFFFF] = (wr >> 8) as u8;
        }
        self.echo_pos += 4;
        if self.echo_pos >= echo_len {
            self.echo_pos = 0;
        }
        let _ = self.echo_len_left;
        let (o_l, o_r) = if flg & 0x40 != 0 {
            (0, 0)
        } else {
            (out_l.clamp(-32768, 32767), out_r.clamp(-32768, 32767))
        };
        self.samples.push(o_l as i16);
        self.samples.push(o_r as i16);
        self.counter = self.counter.wrapping_sub(1);
        if self.counter == 0xFFFF_FFFF || self.counter > 0x77FF {
            self.counter = 0x77FF;
        }
        self.koff_latch = koff;
        self.noise_counter += 1;
    }

    fn next_block(&mut self, v: usize, ram: &[u8; 65536], dir: usize) {
        let header = self.voices[v].block_header;
        if header & 1 != 0 {
            // end of the sample: ENDX, then loop or silence
            self.regs[0x7C] |= 1 << v;
            if header & 2 != 0 {
                let srcn = self.vreg(v, 4) as usize;
                let entry = dir + srcn * 4 + 2;
                self.voices[v].brr_addr =
                    ram[entry & 0xFFFF] as u16 | (ram[(entry + 1) & 0xFFFF] as u16) << 8;
            } else {
                self.voices[v].mode = EnvMode::Release;
                self.voices[v].env = 0;
                self.voices[v].started = false;
                return;
            }
        } else {
            self.voices[v].brr_addr = self.voices[v].brr_addr.wrapping_add(9);
        }
        self.decode_block(v, ram);
    }

    fn step_envelope(&mut self, v: usize) {
        let adsr1 = self.vreg(v, 5);
        let adsr2 = self.vreg(v, 6);
        let gain = self.vreg(v, 7);
        let counter = self.counter;
        let vo = &mut self.voices[v];
        if vo.mode == EnvMode::Release {
            vo.env = (vo.env - 8).max(0);
            return;
        }
        if adsr1 & 0x80 != 0 {
            let (rate, kind) = match vo.mode {
                EnvMode::Attack => (((adsr1 & 15) * 2 + 1) as usize, 0),
                EnvMode::Decay => ((((adsr1 >> 4) & 7) * 2 + 16) as usize, 1),
                _ => ((adsr2 & 31) as usize, 1),
            };
            if rate_hit(counter, rate) {
                match kind {
                    0 => vo.env += if rate == 31 { 1024 } else { 32 },
                    _ => vo.env -= ((vo.env - 1) >> 8) + 1,
                }
            }
            vo.env = vo.env.clamp(0, 0x7FF);
            if vo.mode == EnvMode::Attack && vo.env >= 0x7E0 {
                vo.mode = EnvMode::Decay;
            }
            if vo.mode == EnvMode::Decay && (vo.env >> 8) == (adsr2 >> 5) as i32 {
                vo.mode = EnvMode::Sustain;
            }
        } else if gain & 0x80 == 0 {
            vo.env = ((gain & 0x7F) as i32) << 4;
        } else {
            let rate = (gain & 31) as usize;
            if rate_hit(counter, rate) {
                match (gain >> 5) & 3 {
                    0 => vo.env -= 32,
                    1 => vo.env -= ((vo.env - 1) >> 8) + 1,
                    2 => vo.env += 32,
                    _ => vo.env += if vo.env < 0x600 { 32 } else { 8 },
                }
            }
            vo.env = vo.env.clamp(0, 0x7FF);
        }
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;

    #[test]
    fn a_state_with_values_the_code_indexes_with_out_of_range_is_refused() {
        assert!(Dsp::new().check_state().is_ok());
        type Damage = fn(&mut Dsp);
        let cases: [(&str, Damage); 8] = [
            ("fir_pos", |d| d.fir_pos = 8),
            ("brr_pos", |d| d.voices[3].brr_pos = 16),
            ("env", |d| d.voices[0].env = 0x800),
            ("negative env", |d| d.voices[0].env = -1),
            ("p1", |d| d.voices[1].p1 = 40_000),
            ("echo_pos", |d| d.echo_pos = 15 * 2048),
            ("counter", |d| d.counter = 0x7800),
            ("noise_counter", |d| d.noise_counter = u32::MAX),
        ];
        for (name, damage) in cases {
            let mut d = Dsp::new();
            damage(&mut d);
            assert!(d.check_state().is_err(), "{name} was accepted");
        }
    }
}
