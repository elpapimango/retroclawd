//! The sound: two square channels, a wave channel and noise, each on the left, the right or both (facts GA1-GA9).

use serde::{Deserialize, Serialize};

/// The square waves, an eighth a bit.
const DUTY: [u8; 4] = [0b1000_0000, 0b1000_0001, 0b1110_0001, 0b0111_1110];
/// What reads back as 1 in each register from `$FF10`.
const UNREADABLE: [u8; 0x20] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF,
    0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Channel {
    on: bool,
    /// The digital-to-analogue stage: off, the channel is silent and stays off.
    dac: bool,
    length: u16,
    volume: u8,
    envelope: u8,
    timer: u32,
    position: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Apu {
    /// `$FF10-$FF25` as written.
    regs: [u8; 0x20],
    pub wave: [u8; 16],
    power: bool,
    color: bool,
    ch: [Channel; 4],
    sweep_period: u16,
    sweep_timer: u8,
    sweep_on: bool,
    /// A sweep that subtracted since the last start: adding again turns the channel off.
    sweep_down: bool,
    lfsr: u16,
    step: u8,
}

impl Apu {
    pub fn new(color: bool) -> Self {
        Self {
            regs: [0; 0x20],
            wave: [0; 16],
            power: false,
            color,
            ch: [Channel::default(); 4],
            sweep_period: 0,
            sweep_timer: 0,
            sweep_on: false,
            sweep_down: false,
            lfsr: 0,
            step: 0,
        }
    }

    /// The first register of a channel.
    fn base(n: usize) -> usize {
        n * 5
    }

    fn period(&self, n: usize) -> u16 {
        u16::from(self.regs[Self::base(n) + 3]) | u16::from(self.regs[Self::base(n) + 4] & 7) << 8
    }

    /// Clocks until a channel's next step.
    fn reload(&self, n: usize) -> u32 {
        match n {
            0 | 1 => (2048 - u32::from(self.period(n))) * 4,
            2 => (2048 - u32::from(self.period(n))) * 2,
            _ => {
                let r = self.regs[0x12];
                let divisor = if r & 7 == 0 { 8 } else { u32::from(r & 7) * 16 };
                divisor << (r >> 4)
            }
        }
    }

    pub fn read(&self, address: u8) -> u8 {
        match address {
            0x26 => {
                let on = self
                    .ch
                    .iter()
                    .enumerate()
                    .fold(0, |v, (i, c)| v | u8::from(c.on) << i);
                u8::from(self.power) << 7 | 0x70 | on
            }
            0x30..=0x3F => self.wave[usize::from(self.wave_at(address))],
            _ => {
                let r = usize::from(address - 0x10);
                self.regs[r] | UNREADABLE[r]
            }
        }
    }

    /// While the wave channel plays, its memory shows the byte being played.
    fn wave_at(&self, address: u8) -> u8 {
        if self.ch[2].on {
            self.ch[2].position / 2
        } else {
            address & 15
        }
    }

    pub fn write(&mut self, address: u8, value: u8) {
        if address >= 0x30 {
            self.wave[usize::from(self.wave_at(address))] = value;
            return;
        }
        if address == 0x26 {
            let on = value & 0x80 != 0;
            if self.power && !on {
                // the older machine keeps the lengths
                let lengths = self.ch.map(|c| c.length);
                self.regs = [0; 0x20];
                self.ch = [Channel::default(); 4];
                if !self.color {
                    for (c, l) in self.ch.iter_mut().zip(lengths) {
                        c.length = l;
                    }
                }
            } else if !self.power && on {
                self.step = 0;
                for c in &mut self.ch {
                    c.position = 0;
                }
            }
            self.power = on;
            return;
        }
        let r = usize::from(address - 0x10);
        let (n, register) = (r / 5, r % 5);
        let length = |c: &mut Channel| {
            c.length = if n == 2 {
                256 - u16::from(value)
            } else {
                64 - u16::from(value & 63)
            }
        };
        if !self.power {
            if !self.color && register == 1 && n < 4 {
                length(&mut self.ch[n]);
            }
            return;
        }
        let old = self.regs[r];
        self.regs[r] = value;
        if n > 3 {
            return;
        }
        match register {
            0 if n == 0 && old & 8 != 0 && value & 8 == 0 && self.sweep_down => {
                self.ch[0].on = false
            }
            0 if n == 2 => {
                self.ch[2].dac = value & 0x80 != 0;
                self.ch[2].on &= self.ch[2].dac;
            }
            1 => length(&mut self.ch[n]),
            2 if n != 2 => {
                self.ch[n].dac = value & 0xF8 != 0;
                self.ch[n].on &= self.ch[n].dac;
            }
            4 => self.control(n, old, value),
            _ => {}
        }
    }

    fn control(&mut self, n: usize, old: u8, value: u8) {
        // in the half of the sequencer that does not count lengths next, turning the counter on counts once
        let extra = self.step & 1 == 1;
        let full = if n == 2 { 256 } else { 64 };
        let c = &mut self.ch[n];
        if extra && old & 0x40 == 0 && value & 0x40 != 0 && c.length != 0 {
            c.length -= 1;
            if c.length == 0 && value & 0x80 == 0 {
                c.on = false;
            }
        }
        if value & 0x80 == 0 {
            return;
        }
        if c.length == 0 {
            c.length = full - u16::from(extra && value & 0x40 != 0);
        }
        c.on = c.dac;
        let envelope = self.regs[Self::base(n) + 2];
        c.volume = envelope >> 4;
        c.envelope = if envelope & 7 == 0 { 8 } else { envelope & 7 };
        let reload = self.reload(n);
        // the wave channel's first sample comes a little later, and its first step skips nibble 0
        self.ch[n].timer = if n == 2 { reload + 6 } else { reload };
        match n {
            0 => {
                let sweep = self.regs[0];
                self.sweep_period = self.period(0);
                self.sweep_timer = if sweep >> 4 & 7 == 0 {
                    8
                } else {
                    sweep >> 4 & 7
                };
                self.sweep_on = sweep & 0x77 != 0;
                self.sweep_down = false;
                if sweep & 7 != 0 {
                    self.swept();
                }
            }
            2 => self.ch[2].position = 0,
            3 => self.lfsr = 0x7FFF,
            _ => {}
        }
    }

    /// The next period of the sweep; one above the range turns the channel off.
    fn swept(&mut self) -> u16 {
        let sweep = self.regs[0];
        let change = self.sweep_period >> (sweep & 7);
        let next = if sweep & 8 != 0 {
            self.sweep_down = true;
            self.sweep_period - change
        } else {
            self.sweep_period + change
        };
        if next > 2047 {
            self.ch[0].on = false;
        }
        next
    }

    /// The 512 Hz sequencer: lengths every second step, the sweep on 2 and 6, envelopes on 7.
    pub fn sequence(&mut self) {
        if !self.power {
            return;
        }
        let step = self.step;
        self.step = (step + 1) & 7;
        if step & 1 == 0 {
            for n in 0..4 {
                if self.regs[Self::base(n) + 4] & 0x40 != 0 && self.ch[n].length != 0 {
                    self.ch[n].length -= 1;
                    if self.ch[n].length == 0 {
                        self.ch[n].on = false;
                    }
                }
            }
        }
        if step & 3 == 2 {
            self.sweep_timer = self.sweep_timer.saturating_sub(1);
            if self.sweep_timer == 0 {
                let sweep = self.regs[0];
                let pace = sweep >> 4 & 7;
                self.sweep_timer = if pace == 0 { 8 } else { pace };
                if self.sweep_on && pace != 0 {
                    let next = self.swept();
                    if next < 2048 && sweep & 7 != 0 {
                        self.sweep_period = next;
                        self.regs[3] = next as u8;
                        self.regs[4] = self.regs[4] & 0xF8 | (next >> 8) as u8;
                        self.swept();
                    }
                }
            }
        }
        if step == 7 {
            for n in [0, 1, 3] {
                let r = self.regs[Self::base(n) + 2];
                let c = &mut self.ch[n];
                if r & 7 == 0 {
                    continue;
                }
                c.envelope = c.envelope.saturating_sub(1);
                if c.envelope == 0 {
                    c.envelope = r & 7;
                    if r & 8 != 0 && c.volume < 15 {
                        c.volume += 1;
                    } else if r & 8 == 0 && c.volume > 0 {
                        c.volume -= 1;
                    }
                }
            }
        }
    }

    pub fn tick(&mut self, clocks: u32) {
        for n in 0..4 {
            if !self.ch[n].on || n == 3 && self.regs[0x12] >> 4 > 13 {
                continue;
            }
            let mut left = clocks;
            while left >= self.ch[n].timer {
                left -= self.ch[n].timer;
                self.ch[n].timer = self.reload(n);
                if n == 3 {
                    let bit = (self.lfsr ^ self.lfsr >> 1) & 1;
                    self.lfsr = self.lfsr >> 1 | bit << 14;
                    if self.regs[0x12] & 8 != 0 {
                        self.lfsr = self.lfsr & !0x40 | bit << 6;
                    }
                } else {
                    self.ch[n].position = (self.ch[n].position + 1) & if n == 2 { 31 } else { 7 };
                }
            }
            self.ch[n].timer -= left;
        }
    }

    /// What a channel plays now, 0 to 15.
    fn digital(&self, n: usize) -> u8 {
        let c = &self.ch[n];
        if !c.on {
            return 0;
        }
        match n {
            0 | 1 => {
                let duty = DUTY[usize::from(self.regs[Self::base(n) + 1] >> 6)];
                (duty.rotate_left(c.position.into()) & 1) * c.volume
            }
            2 => {
                let byte = self.wave[usize::from(c.position / 2)];
                let sample = if c.position & 1 == 0 {
                    byte >> 4
                } else {
                    byte & 15
                };
                match self.regs[0x0C] >> 5 & 3 {
                    0 => 0,
                    shift => sample >> (shift - 1),
                }
            }
            _ => (!self.lfsr & 1) as u8 * c.volume,
        }
    }

    /// Left and right, each between -1 and 1.
    pub fn output(&self) -> [f32; 2] {
        if !self.power {
            return [0.0; 2];
        }
        let (volume, to) = (self.regs[0x14], self.regs[0x15]);
        let level: [f32; 4] = std::array::from_fn(|n| {
            if self.ch[n].dac {
                f32::from(self.digital(n)) / 7.5 - 1.0
            } else {
                0.0
            }
        });
        let side = |select: u8, volume: u8| {
            let sum: f32 = (0..4)
                .filter(|n| select >> n & 1 != 0)
                .map(|n| level[n])
                .sum();
            sum * f32::from((volume & 7) + 1) / 32.0
        };
        [side(to >> 4, volume >> 4), side(to, volume)]
    }

    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        let mut out = vec![("power", u64::from(self.power)), ("step", self.step.into())];
        for (c, names) in self.ch.iter().zip([
            ["on1", "volume1", "length1"],
            ["on2", "volume2", "length2"],
            ["on3", "volume3", "length3"],
            ["on4", "volume4", "length4"],
        ]) {
            out.extend([
                (names[0], u64::from(c.on)),
                (names[1], c.volume.into()),
                (names[2], c.length.into()),
            ]);
        }
        out
    }

    pub fn check_state(&self) -> Result<(), String> {
        let ok = self.ch.iter().all(|c| {
            c.position < 32 && c.volume < 16 && c.length <= 256 && (c.timer != 0 || !c.on)
        }) && self.step < 8
            && self.sweep_period < 2048
            && self.ch[0].position < 8
            && self.ch[1].position < 8;
        if ok {
            Ok(())
        } else {
            Err("the sound chip's state is out of range".to_string())
        }
    }
}
