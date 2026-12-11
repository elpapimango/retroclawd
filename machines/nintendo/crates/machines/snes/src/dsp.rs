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

/// The S-DSP's interpolation table: entries 000h-1FFh as listed in the public hardware reference (Fullsnes, "SNES APU DSP
/// Gaussian Table"). Each four entries `[i]`, `[FFh-i]`, `[100h+i]`, `[1FFh-i]` sum to 7FFh..801h.
const GAUSS: [i16; 512] = [
    0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000,
    0x000, 0x000, 0x000, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001,
    0x001, 0x002, 0x002, 0x002, 0x002, 0x002, 0x002, 0x002, 0x003, 0x003, 0x003, 0x003, 0x003,
    0x004, 0x004, 0x004, 0x004, 0x004, 0x005, 0x005, 0x005, 0x005, 0x006, 0x006, 0x006, 0x006,
    0x007, 0x007, 0x007, 0x008, 0x008, 0x008, 0x009, 0x009, 0x009, 0x00A, 0x00A, 0x00A, 0x00B,
    0x00B, 0x00B, 0x00C, 0x00C, 0x00D, 0x00D, 0x00E, 0x00E, 0x00F, 0x00F, 0x00F, 0x010, 0x010,
    0x011, 0x011, 0x012, 0x013, 0x013, 0x014, 0x014, 0x015, 0x015, 0x016, 0x017, 0x017, 0x018,
    0x018, 0x019, 0x01A, 0x01B, 0x01B, 0x01C, 0x01D, 0x01D, 0x01E, 0x01F, 0x020, 0x020, 0x021,
    0x022, 0x023, 0x024, 0x024, 0x025, 0x026, 0x027, 0x028, 0x029, 0x02A, 0x02B, 0x02C, 0x02D,
    0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035, 0x036, 0x037, 0x038, 0x03A, 0x03B,
    0x03C, 0x03D, 0x03E, 0x040, 0x041, 0x042, 0x043, 0x045, 0x046, 0x047, 0x049, 0x04A, 0x04C,
    0x04D, 0x04E, 0x050, 0x051, 0x053, 0x054, 0x056, 0x057, 0x059, 0x05A, 0x05C, 0x05E, 0x05F,
    0x061, 0x063, 0x064, 0x066, 0x068, 0x06A, 0x06B, 0x06D, 0x06F, 0x071, 0x073, 0x075, 0x076,
    0x078, 0x07A, 0x07C, 0x07E, 0x080, 0x082, 0x084, 0x086, 0x089, 0x08B, 0x08D, 0x08F, 0x091,
    0x093, 0x096, 0x098, 0x09A, 0x09C, 0x09F, 0x0A1, 0x0A3, 0x0A6, 0x0A8, 0x0AB, 0x0AD, 0x0AF,
    0x0B2, 0x0B4, 0x0B7, 0x0BA, 0x0BC, 0x0BF, 0x0C1, 0x0C4, 0x0C7, 0x0C9, 0x0CC, 0x0CF, 0x0D2,
    0x0D4, 0x0D7, 0x0DA, 0x0DD, 0x0E0, 0x0E3, 0x0E6, 0x0E9, 0x0EC, 0x0EF, 0x0F2, 0x0F5, 0x0F8,
    0x0FB, 0x0FE, 0x101, 0x104, 0x107, 0x10B, 0x10E, 0x111, 0x114, 0x118, 0x11B, 0x11E, 0x122,
    0x125, 0x129, 0x12C, 0x130, 0x133, 0x137, 0x13A, 0x13E, 0x141, 0x145, 0x148, 0x14C, 0x150,
    0x153, 0x157, 0x15B, 0x15F, 0x162, 0x166, 0x16A, 0x16E, 0x172, 0x176, 0x17A, 0x17D, 0x181,
    0x185, 0x189, 0x18D, 0x191, 0x195, 0x19A, 0x19E, 0x1A2, 0x1A6, 0x1AA, 0x1AE, 0x1B2, 0x1B7,
    0x1BB, 0x1BF, 0x1C3, 0x1C8, 0x1CC, 0x1D0, 0x1D5, 0x1D9, 0x1DD, 0x1E2, 0x1E6, 0x1EB, 0x1EF,
    0x1F3, 0x1F8, 0x1FC, 0x201, 0x205, 0x20A, 0x20F, 0x213, 0x218, 0x21C, 0x221, 0x226, 0x22A,
    0x22F, 0x233, 0x238, 0x23D, 0x241, 0x246, 0x24B, 0x250, 0x254, 0x259, 0x25E, 0x263, 0x267,
    0x26C, 0x271, 0x276, 0x27B, 0x280, 0x284, 0x289, 0x28E, 0x293, 0x298, 0x29D, 0x2A2, 0x2A6,
    0x2AB, 0x2B0, 0x2B5, 0x2BA, 0x2BF, 0x2C4, 0x2C9, 0x2CE, 0x2D3, 0x2D8, 0x2DC, 0x2E1, 0x2E6,
    0x2EB, 0x2F0, 0x2F5, 0x2FA, 0x2FF, 0x304, 0x309, 0x30E, 0x313, 0x318, 0x31D, 0x322, 0x326,
    0x32B, 0x330, 0x335, 0x33A, 0x33F, 0x344, 0x349, 0x34E, 0x353, 0x357, 0x35C, 0x361, 0x366,
    0x36B, 0x370, 0x374, 0x379, 0x37E, 0x383, 0x388, 0x38C, 0x391, 0x396, 0x39B, 0x39F, 0x3A4,
    0x3A9, 0x3AD, 0x3B2, 0x3B7, 0x3BB, 0x3C0, 0x3C5, 0x3C9, 0x3CE, 0x3D2, 0x3D7, 0x3DC, 0x3E0,
    0x3E5, 0x3E9, 0x3ED, 0x3F2, 0x3F6, 0x3FB, 0x3FF, 0x403, 0x408, 0x40C, 0x410, 0x415, 0x419,
    0x41D, 0x421, 0x425, 0x42A, 0x42E, 0x432, 0x436, 0x43A, 0x43E, 0x442, 0x446, 0x44A, 0x44E,
    0x452, 0x455, 0x459, 0x45D, 0x461, 0x465, 0x468, 0x46C, 0x470, 0x473, 0x477, 0x47A, 0x47E,
    0x481, 0x485, 0x488, 0x48C, 0x48F, 0x492, 0x496, 0x499, 0x49C, 0x49F, 0x4A2, 0x4A6, 0x4A9,
    0x4AC, 0x4AF, 0x4B2, 0x4B5, 0x4B7, 0x4BA, 0x4BD, 0x4C0, 0x4C3, 0x4C5, 0x4C8, 0x4CB, 0x4CD,
    0x4D0, 0x4D2, 0x4D5, 0x4D7, 0x4D9, 0x4DC, 0x4DE, 0x4E0, 0x4E3, 0x4E5, 0x4E7, 0x4E9, 0x4EB,
    0x4ED, 0x4EF, 0x4F1, 0x4F3, 0x4F5, 0x4F6, 0x4F8, 0x4FA, 0x4FB, 0x4FD, 0x4FF, 0x500, 0x502,
    0x503, 0x504, 0x506, 0x507, 0x508, 0x50A, 0x50B, 0x50C, 0x50D, 0x50E, 0x50F, 0x510, 0x511,
    0x511, 0x512, 0x513, 0x514, 0x514, 0x515, 0x516, 0x516, 0x517, 0x517, 0x517, 0x518, 0x518,
    0x518, 0x518, 0x518, 0x519, 0x519,
];

/// The four-point interpolation of the four most recent samples (`hist`: oldest first, each the 15-bit value doubled) at the
/// pitch counter's bits 4-11 (`phase`, 0-255), as the reference describes it: each product is shifted right 10, the sum with
/// the older sample cannot overflow, the one with the old sample wraps at 16 bits (the table's known quirk) and the last
/// saturates. The result is a 16-bit value of which
/// the lowest bit is dropped (the reference converts to 15 bits).
fn interpolate(hist: [i16; 4], phase: usize) -> i32 {
    let at = |i: usize| i32::from(hist[i] >> 1);
    let term = |g: usize, s: i32| (i32::from(GAUSS[g]) * s) >> 10;
    let mut out = term(0xFF - phase, at(0));
    out += term(0x1FF - phase, at(1));
    out = i32::from((out + term(0x100 + phase, at(2))) as i16);
    out = (out + term(phase, at(3))).clamp(-32768, 32767);
    (out >> 1) << 1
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
                let mut s = interpolate(self.voices[v].hist, phase);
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

#[cfg(test)]
mod gauss_tests {
    use super::*;

    #[test]
    fn the_table_is_the_documented_one() {
        // the ends of each half and a few entries, as listed in the hardware reference
        for (at, want) in [
            (0x000, 0x000),
            (0x00F, 0x000),
            (0x010, 0x001),
            (0x022, 0x003),
            (0x080, 0x03A),
            (0x0FF, 0x172),
            (0x100, 0x176),
            (0x110, 0x1B7),
            (0x1FA, 0x518),
            (0x1FF, 0x519),
        ] {
            assert_eq!(i32::from(GAUSS[at]), want, "entry {at:#X}");
        }
    }

    #[test]
    fn every_four_entries_that_belong_together_sum_to_about_800h() {
        for i in 0..256 {
            let sum = i32::from(GAUSS[i])
                + i32::from(GAUSS[0xFF - i])
                + i32::from(GAUSS[0x100 + i])
                + i32::from(GAUSS[0x1FF - i]);
            assert!(
                (0x7FF..=0x801).contains(&sum),
                "phase {i:#X} sums to {sum:#X}"
            );
        }
    }

    #[test]
    fn a_steady_signal_comes_out_steady() {
        // the 15-bit value 0x2000, doubled as the voices keep it
        for phase in [0, 1, 0x40, 0x80, 0xC0, 0xFF] {
            let out = interpolate([0x4000; 4], phase);
            assert!(
                (0x3FF0..=0x4010).contains(&out),
                "phase {phase:#X}: {out:#X}"
            );
        }
        assert_eq!(interpolate([0; 4], 0x80), 0);
    }

    #[test]
    fn each_sample_is_weighted_by_its_own_table_entry() {
        // a 15-bit value of 0x2000 (stored doubled) is weighted by `entry * 8` after the shift by 10
        let one = |slot: usize, phase: usize| {
            let mut hist = [0i16; 4];
            hist[slot] = 0x4000;
            interpolate(hist, phase)
        };
        // the oldest sample by entry FFh-i, the older by 1FFh-i, the old by 100h+i, the newest by i
        assert_eq!(one(0, 0), 8 * i32::from(GAUSS[0xFF]));
        assert_eq!(one(1, 0), 8 * i32::from(GAUSS[0x1FF]));
        assert_eq!(one(2, 0), 8 * i32::from(GAUSS[0x100]));
        assert_eq!(one(3, 0), 0);
        assert_eq!(one(3, 0xFF), 8 * i32::from(GAUSS[0xFF]));
        assert_eq!(one(2, 0xFF), 8 * i32::from(GAUSS[0x1FF]));
    }

    #[test]
    fn the_known_overflow_of_the_table_shows_with_the_most_negative_sample() {
        // three or more steady "-8 shl 12" samples (-4000h as 15 bits) give +3FF8h instead of -4000h at the phases whose four
        // entries sum to 801h (the reference's note)
        let phase = (0..256)
            .find(|&i| {
                i32::from(GAUSS[i])
                    + i32::from(GAUSS[0xFF - i])
                    + i32::from(GAUSS[0x100 + i])
                    + i32::from(GAUSS[0x1FF - i])
                    == 0x801
            })
            .expect("a phase sums to 801h");
        let out = interpolate([-0x8000; 4], phase);
        assert!(out > 0, "phase {phase:#X}: {out:#X}");
        assert_eq!(interpolate([-0x8000; 4], 0xFF), -0x8000);
    }
}
