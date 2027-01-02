//! General Instrument SP0256 "Narrator" speech processor: a microsequencer that runs a program from its speech ROM, a
//! pulse and noise source, and six second-order digital filter stages.
//!
//! Source: the description of the chip in Martin Korth's ZX documentation (problemkaputt.de, "Spectrum Sound Speech SP0256";
//! the opcodes were reverse engineered by Joe Zbiciak and Frank Palazzolo). Its table of allophone lengths, calculated from
//! the pitch and repeat values in the AL2 ROM, is the check on the instruction decoding (`tests/al2.rs`). Where the
//! description says the hardware is unknown (the noise generator) or is silent, a comment says what was chosen.

/// Oscillator clocks a sample: the 7-bit PWM takes 156 steps of two clocks.
pub const CLOCKS_PER_SAMPLE: u32 = 312;
/// The speech ROM's first address.
const ROM_BASE: u16 = 0x1000;
/// Samples in a period of noise or silence.
const NOISE_PERIOD: u32 = 64;
/// The register-to-coefficient table, for registers 0 to 127; negative ones mirror it.
const QUANT: [i16; 128] = quant();

const fn quant() -> [i16; 128] {
    let mut table = [0i16; 128];
    let mut i = 1;
    while i < 128 {
        table[i] = match i {
            1 => 9,
            2..=37 => table[i - 1] + 8,
            38..=69 => table[i - 1] + 4,
            70..=97 => table[i - 1] + 2,
            _ => table[i - 1] + 1,
        };
        i += 1;
    }
    table
}

fn coefficient(register: u8) -> i32 {
    let value = register as i8;
    let size = i32::from(QUANT[usize::from(value.unsigned_abs().min(127))]);
    if value < 0 { -size } else { size }
}

/// Bit layout of one field of an instruction: its width and the register bit its lowest bit lands on.
type Field = (u8, u8);

/// A coefficient pair's fields for the small and the big WIDTH.
struct Pair {
    b: [Field; 2],
    f: [Field; 2],
}

const LOAD: [Pair; 5] = [
    Pair {
        b: [(3, 4), (6, 1)],
        f: [(5, 3), (6, 2)],
    },
    Pair {
        b: [(3, 4), (6, 1)],
        f: [(5, 3), (6, 2)],
    },
    Pair {
        b: [(3, 4), (6, 1)],
        f: [(5, 3), (6, 2)],
    },
    Pair {
        b: [(4, 3), (6, 1)],
        f: [(6, 2), (7, 1)],
    },
    Pair {
        b: [(7, 1), (8, 0)],
        f: [(6, 2), (8, 0)],
    },
];

const DELTA: [Pair; 5] = [
    Pair {
        b: [(3, 4), (4, 1)],
        f: [(3, 3), (4, 2)],
    },
    Pair {
        b: [(3, 4), (4, 1)],
        f: [(3, 3), (4, 2)],
    },
    Pair {
        b: [(3, 4), (4, 1)],
        f: [(3, 3), (4, 2)],
    },
    Pair {
        b: [(3, 3), (4, 1)],
        f: [(4, 2), (5, 1)],
    },
    Pair {
        b: [(4, 2), (5, 0)],
        f: [(4, 2), (5, 0)],
    },
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Voice {
    amplitude: u8,
    pitch: u8,
    b: [u8; 6],
    f: [u8; 6],
    /// Added to the amplitude and the pitch after every period.
    amplitude_step: u8,
    pitch_step: u8,
}

/// Everything but the ROM.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct State {
    /// Bit address of the next instruction.
    pc: u32,
    page: u8,
    stack: Option<u16>,
    halted: bool,
    /// The byte the host wrote and the sequencer has not taken yet.
    latch: Option<u8>,
    wide: bool,
    extra: bool,
    repeat_high: u8,
    voice: Voice,
    /// Periods left of the current instruction, and samples into the current period.
    repeats: u32,
    sample: u32,
    period: u32,
    filters: [(i32, i32); 6],
    noise: u16,
    output: i32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            pc: u32::from(ROM_BASE) * 8,
            page: 1,
            stack: None,
            halted: true,
            latch: None,
            wide: false,
            extra: false,
            repeat_high: 0,
            voice: Voice::default(),
            repeats: 0,
            sample: 0,
            period: NOISE_PERIOD,
            filters: [(0, 0); 6],
            noise: 1,
            output: 0,
        }
    }
}

pub struct Sp0256 {
    rom: Vec<u8>,
    state: State,
}

impl Sp0256 {
    /// `rom` sits at address 0x1000 of the chip's memory; the SP0256-AL2's is 2 KB.
    pub fn new(rom: Vec<u8>) -> Self {
        Self {
            rom,
            state: State::default(),
        }
    }

    pub fn reset(&mut self) {
        self.state = State::default();
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The sequencer and the voice, for the debugger's dumps. The program counter counts bits.
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        let s = &self.state;
        vec![
            ("pc_bits", s.pc.into()),
            ("page", s.page.into()),
            ("halted", s.halted.into()),
            ("busy", self.busy().into()),
            ("latch", s.latch.unwrap_or(0).into()),
            ("amplitude", s.voice.amplitude.into()),
            ("pitch", s.voice.pitch.into()),
            ("periods_left", s.repeats.into()),
        ]
    }

    /// Takes a state of the same ROM back. The program counter is free to be anywhere: outside the ROM it reads zeros.
    pub fn restore(&mut self, state: State) {
        self.state = state;
        self.state.period = self.state.period.clamp(1, 256);
        for (a, b) in &mut self.state.filters {
            *a = limit(*a);
            *b = limit(*b);
        }
    }

    /// /ALD: latches the entry point (allophone) to run next. A byte written while the latch is full replaces it.
    pub fn write(&mut self, address: u8) {
        self.state.latch = Some(address);
    }

    /// /LRQ: the latch holds a byte that was not taken yet.
    pub fn busy(&self) -> bool {
        self.state.latch.is_some()
    }

    /// Whether the last program ended; its last sound goes on.
    pub fn halted(&self) -> bool {
        self.state.halted
    }

    /// The level now, -1 to 1.
    pub fn output(&self) -> f32 {
        // The PWM has seven bits; the filters are wider and the largest sounds of the AL2 stay below 2^13.
        (self.state.output >> 6).clamp(-128, 127) as f32 / 128.0
    }

    /// One sample (`CLOCKS_PER_SAMPLE` oscillator clocks).
    pub fn sample(&mut self) {
        if self.state.sample == 0 {
            self.next_period();
        }
        let s = &mut self.state;
        let amplitude = i32::from(s.voice.amplitude & 0x1F) << (s.voice.amplitude >> 5);
        let mut level = if s.voice.pitch == 0 {
            // The hardware's random source is unknown: a 15-bit shift register (x^15 + x^14 + 1) here.
            let bit = (s.noise ^ s.noise >> 1) & 1;
            s.noise = s.noise >> 1 | bit << 14;
            if bit != 0 { amplitude } else { -amplitude }
        } else if s.sample == 0 {
            amplitude
        } else {
            0
        };
        for (i, (old, older)) in s.filters.iter_mut().enumerate() {
            level -= (coefficient(s.voice.f[i]) * *old) >> 8;
            level -= (coefficient(s.voice.b[i]) * *older) >> 9;
            level = limit(level);
            *older = *old;
            *old = level;
        }
        s.output = level;
        s.sample += 1;
        if s.sample >= s.period {
            s.sample = 0;
        }
    }

    fn next_period(&mut self) {
        if self.state.repeats > 0 {
            self.state.repeats -= 1;
        }
        if self.state.repeats == 0 {
            self.run();
        } else {
            let v = &mut self.state.voice;
            v.amplitude = v.amplitude.wrapping_add(v.amplitude_step);
            v.pitch = v.pitch.wrapping_add(v.pitch_step);
        }
        self.state.period = match self.state.voice.pitch {
            0 => NOISE_PERIOD,
            pitch => u32::from(pitch),
        };
    }

    /// Runs instructions until one of them sounds or the program has ended.
    fn run(&mut self) {
        // A program that never sounds would hang the machine: give up for this period.
        for _ in 0..256 {
            if self.state.halted {
                let Some(entry) = self.state.latch.take() else {
                    // The last sound goes on, without its steps.
                    return;
                };
                self.state.pc = (u32::from(ROM_BASE) + u32::from(entry) * 2) * 8;
                self.state.halted = false;
            }
            if self.instruction() {
                return;
            }
        }
    }

    fn bits(&mut self, count: u8) -> u8 {
        let mut value = 0;
        for i in 0..count {
            let byte = (self.state.pc / 8) as usize & 0xFFFF;
            let data = byte
                .checked_sub(usize::from(ROM_BASE))
                .and_then(|at| self.rom.get(at))
                .copied()
                .unwrap_or(0);
            value |= (data >> (self.state.pc % 8) & 1) << i;
            self.state.pc = (self.state.pc + 1) & 0x7_FFFF;
        }
        value
    }

    /// A field as it goes into its register. Unsigned and signed fields are the same bits here: a signed one's top bit is
    /// the register's bit 7.
    fn field(&mut self, (width, shift): Field) -> u8 {
        self.bits(width) << shift
    }

    fn signed(&mut self, (width, shift): Field) -> u8 {
        let value = self.bits(width);
        ((value << (8 - width)) as i8 >> (8 - width) << shift) as u8
    }

    /// One instruction; true when it sounds.
    fn instruction(&mut self) -> bool {
        let operand = self.bits(4);
        let opcode = self.bits(4);
        let wide = usize::from(self.state.wide);
        let extra = self.state.extra;
        match opcode {
            0b0000 => {
                if operand != 0 {
                    self.state.page = operand.reverse_bits() >> 4;
                } else if let Some(back) = self.state.stack.take() {
                    self.state.pc = u32::from(back) * 8;
                } else {
                    self.state.halted = true;
                }
                return false;
            }
            0b0001 => {
                self.state.repeat_high = operand & 3;
                self.state.wide = operand & 4 != 0;
                self.state.extra = operand & 8 != 0;
                return false;
            }
            0b1101 | 0b1110 => {
                let low = self.bits(8).reverse_bits();
                if opcode == 0b1101 {
                    self.state.stack = Some((self.state.pc.div_ceil(8)) as u16);
                }
                let target = u32::from(self.state.page) << 12
                    | u32::from(operand.reverse_bits() >> 4) << 8
                    | u32::from(low);
                self.state.pc = target * 8;
                return false;
            }
            _ => {}
        }
        let repeats = u32::from(self.state.repeat_high) << 4 | u32::from(operand);
        self.state.repeat_high = 0;
        if repeats == 0 {
            // "causes the instruction to not execute"; the parameters are taken as not fetched.
            return false;
        }
        self.state.repeats = repeats;

        let mut v = self.state.voice;
        v.amplitude_step = 0;
        v.pitch_step = 0;
        match opcode {
            0b1111 => {
                v = Voice::default();
                self.state.filters = [(0, 0); 6];
            }
            0b0111 => {
                v.amplitude = self.field((6, 2));
                v.pitch = self.bits(8);
            }
            0b1000 => {
                v.amplitude = self.bits(8);
                v.pitch = self.bits(8);
                for i in 0..6 {
                    v.b[i] = self.bits(8);
                    v.f[i] = self.bits(8);
                }
                if extra {
                    v.amplitude_step = self.bits(8);
                    v.pitch_step = self.bits(8);
                }
            }
            0b0010..=0b0100 => {
                v = Voice::default();
                v.amplitude = self.field((6, 2));
                v.pitch = self.bits(8);
                let first = if opcode == 0b0010 { 3 } else { 0 };
                for (i, pair) in LOAD.iter().enumerate().skip(first) {
                    v.b[i] = self.field(pair.b[wide]);
                    v.f[i] = self.field(pair.f[wide]);
                }
                if extra {
                    v.b[5] = self.bits(8);
                    v.f[5] = self.bits(8);
                }
                if opcode == 0b0100 {
                    v.amplitude_step = self.bits(5);
                    v.pitch_step = self.bits(5);
                }
            }
            0b0101 | 0b0110 | 0b1010 | 0b1100 => {
                v.amplitude = self.field((6, 2));
                if opcode == 0b1010 {
                    v.pitch = self.bits(8);
                }
                let set = if opcode == 0b0110 { 3..5 } else { 0..3 };
                for i in set {
                    let field = LOAD[i].f[wide];
                    v.f[i] = v.f[i] & ((1 << field.1) - 1) | self.field(field);
                }
                if opcode == 0b0110 {
                    if extra {
                        v.f[5] = self.bits(8);
                    } else {
                        v.f[5] = 0;
                        v.b[5] = 0;
                    }
                }
                if opcode == 0b1100 {
                    v.amplitude_step = self.bits(5);
                    v.pitch_step = self.bits(5);
                }
            }
            _ => {
                // 1001 and 1011: small steps added once to the registers.
                v.amplitude = v.amplitude.wrapping_add(self.signed((4, 2)));
                v.pitch = v.pitch.wrapping_add(self.signed((5, 0)));
                let first = if opcode == 0b1011 { 3 } else { 0 };
                for (i, pair) in DELTA.iter().enumerate().skip(first) {
                    let mut b = pair.b[wide];
                    if opcode == 0b1011 && i == 4 && wide == 0 {
                        b.1 = 1;
                    }
                    v.b[i] = v.b[i].wrapping_add(self.signed(b));
                    v.f[i] = v.f[i].wrapping_add(self.signed(pair.f[wide]));
                }
                if extra {
                    v.b[5] = v.b[5].wrapping_add(self.signed((5, 0)));
                    v.f[5] = v.f[5].wrapping_add(self.signed((5, 0)));
                }
            }
        }
        self.state.voice = v;
        true
    }
}

/// Keeps a filter that runs away inside sixteen bits (the hardware's overflow is not described).
fn limit(level: i32) -> i32 {
    level.clamp(-32768, 32767)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coefficient_table_has_the_published_corner_values() {
        for (i, v) in [
            (0, 0),
            (1, 9),
            (32, 257),
            (37, 297),
            (48, 341),
            (69, 425),
            (70, 427),
            (97, 481),
            (98, 482),
            (127, 511),
        ] {
            assert_eq!(QUANT[i], v, "entry {i}");
        }
    }

    /// A program that jumps to itself or runs off the ROM must not hang.
    #[test]
    fn any_rom_and_any_byte_runs() {
        let mut seed = 0x1234_5678u32;
        for _ in 0..200 {
            let rom = (0..2048)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect();
            let mut chip = Sp0256::new(rom);
            for entry in 0..8 {
                chip.write(entry * 31);
                for _ in 0..500 {
                    chip.sample();
                    assert!(chip.output().abs() <= 1.0);
                }
            }
        }
    }
}
