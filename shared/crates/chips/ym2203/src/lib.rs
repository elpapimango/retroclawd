//! Yamaha's YM2203 (OPN): three FM channels, the SSG (a YM2149) and two timers. A sample is made every 72 clocks of the
//! chip, the clock divided as it is after a reset; the prescaler registers `$2D-$2F` are not followed.
#![forbid(unsafe_code)]

use ay_3_8910::{Ay3_8910, Variant};
use opn_fm::OpnFm;
use serde::{Deserialize, Serialize};

/// Clocks of the chip between two samples.
pub const CLOCKS_PER_SAMPLE: u32 = 72;
/// The SSG's own clock runs at half the chip's.
const SSG_CLOCKS: u32 = CLOCKS_PER_SAMPLE / 2;
/// Clocks the busy flag stands after a data write.
const BUSY: u32 = 192;
const REGISTERS: usize = 256;

/// The bits of the status register and, for the timers, of what enables and clears them in the control register `$27`.
const FLAG: [u8; 2] = [0x01, 0x02];
const STATUS_BUSY: u8 = 0x80;
const LOAD: [u8; 2] = [0x01, 0x02];
const ENABLE: [u8; 2] = [0x04, 0x08];
const CLEAR: [u8; 2] = [0x10, 0x20];

/// What the chip puts out at its pins: the sum of the FM channels, 1 for a carrier at full level, and the SSG's three
/// channels from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Output {
    pub fm: f32,
    pub ssg: [f32; 3],
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ym2203 {
    registers: Vec<u8>,
    address: u8,
    /// The variant is not part of the SSG's state.
    #[serde(deserialize_with = "ym2149")]
    ssg: Ay3_8910,
    fm: OpnFm,
    flags: u8,
    /// Samples left until each timer runs out.
    left: [u32; 2],
    /// Samples since the last step of the divider by 16 that timer B counts. It runs whether the timer does or not.
    divider: u32,
    busy: u32,
    /// Clocks since the last sample.
    clocks: u32,
}

fn ym2149<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Ay3_8910, D::Error> {
    let mut ssg = Ay3_8910::deserialize(d)?;
    ssg.set_variant(Variant::Ym2149);
    Ok(ssg)
}

impl Default for Ym2203 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2203 {
    #[must_use]
    pub fn new() -> Self {
        Ym2203 {
            registers: vec![0; REGISTERS],
            address: 0,
            ssg: Ay3_8910::with_variant(Variant::Ym2149),
            fm: OpnFm::new(),
            flags: 0,
            left: [1; 2],
            divider: 0,
            busy: 0,
            clocks: 0,
        }
    }

    /// Whether a deserialized chip is one it could have become.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.registers.len() == REGISTERS
            && self.ssg.check_state().is_ok()
            && self.fm.check_state().is_ok()
            && self.left.iter().all(|left| (1..=4096).contains(left))
            && self.divider < 16
            && self.busy <= BUSY
            && self.clocks < CLOCKS_PER_SAMPLE
    }

    /// The registers as last written.
    #[must_use]
    pub fn registers(&self) -> &[u8] {
        &self.registers
    }

    pub fn write_address(&mut self, value: u8) {
        self.address = value;
    }

    pub fn write_data(&mut self, value: u8) {
        let register = self.address;
        let old = std::mem::replace(&mut self.registers[usize::from(register)], value);
        self.busy = BUSY;
        if register < 0x10 {
            self.ssg.select_register(register);
            self.ssg.write(value);
        } else if register == 0x27 {
            self.control(old, value);
        } else {
            self.fm.write(0, register, value);
        }
    }

    fn control(&mut self, old: u8, value: u8) {
        self.fm.set_mode(value);
        for timer in 0..2 {
            if value & !old & LOAD[timer] != 0 {
                // timer B's first step comes with the divider's next
                let passed = if timer == 1 { self.divider } else { 0 };
                self.left[timer] = self.period(timer) - passed;
            }
            if value & CLEAR[timer] != 0 {
                self.flags &= !FLAG[timer];
            }
        }
    }

    /// Samples in a period of timer A (0) or B (1).
    fn period(&self, timer: usize) -> u32 {
        let [high, low, b] = [0x24, 0x25, 0x26].map(|r| u32::from(self.registers[r]));
        if timer == 0 {
            1024 - (high << 2 | low & 3)
        } else {
            16 * (256 - b)
        }
    }

    /// The status register: the timers' flags and the busy flag.
    #[must_use]
    pub fn status(&self) -> u8 {
        self.flags | if self.busy > 0 { STATUS_BUSY } else { 0 }
    }

    /// What the data port reads: an SSG register when one is addressed.
    #[must_use]
    pub fn data(&self) -> u8 {
        if self.address < 0x10 {
            self.ssg.read_register(self.address)
        } else {
            0
        }
    }

    /// The interrupt output, active.
    #[must_use]
    pub fn irq(&self) -> bool {
        let control = self.registers[0x27];
        (0..2).any(|timer| self.flags & FLAG[timer] != 0 && control & ENABLE[timer] != 0)
    }

    /// Clocks until a timer that runs next runs out.
    #[must_use]
    pub fn next_timeout(&self) -> Option<u32> {
        (0..2)
            .filter(|&timer| self.registers[0x27] & LOAD[timer] != 0)
            .map(|timer| self.left[timer] * CLOCKS_PER_SAMPLE - self.clocks)
            .min()
    }

    /// Lets the chip run for `clocks` of its clock and hands over each sample it makes.
    pub fn tick(&mut self, clocks: u32, mut out: impl FnMut(Output)) {
        self.busy = self.busy.saturating_sub(clocks);
        self.clocks += clocks;
        while self.clocks >= CLOCKS_PER_SAMPLE {
            self.clocks -= CLOCKS_PER_SAMPLE;
            out(self.sample());
        }
    }

    fn sample(&mut self) -> Output {
        self.divider = (self.divider + 1) % 16;
        for timer in 0..2 {
            if self.registers[0x27] & LOAD[timer] == 0 {
                continue;
            }
            self.left[timer] -= 1;
            if self.left[timer] == 0 {
                self.left[timer] = self.period(timer);
                // the flag is set only while its timer may interrupt
                if self.registers[0x27] & ENABLE[timer] != 0 {
                    self.flags |= FLAG[timer];
                }
                if timer == 0 {
                    self.fm.csm_key_on();
                }
            }
        }
        self.ssg.tick(SSG_CLOCKS);
        Output {
            fm: self.fm.sample().0,
            ssg: self.ssg.channel_levels(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(chip: &mut Ym2203, register: u8, value: u8) {
        chip.write_address(register);
        chip.write_data(value);
    }

    fn samples(chip: &mut Ym2203, count: u32) -> Vec<Output> {
        let mut all = Vec::new();
        chip.tick(count * CLOCKS_PER_SAMPLE, |s| all.push(s));
        all
    }

    /// The divider's steps come every 16 samples from power-on.
    #[test]
    fn timer_b_starts_with_the_divider_wherever_it_is() {
        let mut chip = Ym2203::new();
        samples(&mut chip, 21);
        write(&mut chip, 0x26, 254);
        write(&mut chip, 0x27, 0x0A);
        assert_eq!(chip.next_timeout(), Some((32 - 5) * CLOCKS_PER_SAMPLE));
        samples(&mut chip, 27);
        assert!(chip.irq());
        // the periods after the first are whole
        assert_eq!(chip.next_timeout(), Some(32 * CLOCKS_PER_SAMPLE));
    }

    /// Timer B at 255 runs out after 16 samples, interrupts while it is enabled and counts on.
    #[test]
    fn a_timer_interrupts_until_its_flag_is_cleared() {
        let mut chip = Ym2203::new();
        write(&mut chip, 0x26, 255);
        write(&mut chip, 0x27, 0x0A);
        assert_eq!(chip.next_timeout(), Some(16 * CLOCKS_PER_SAMPLE));
        samples(&mut chip, 15);
        assert!(!chip.irq());
        assert_eq!(chip.next_timeout(), Some(CLOCKS_PER_SAMPLE));
        samples(&mut chip, 1);
        assert!(chip.irq());
        assert_eq!(chip.status(), 0x02);
        write(&mut chip, 0x27, 0x2A);
        assert!(!chip.irq());
        samples(&mut chip, 16);
        assert!(chip.irq());
    }

    #[test]
    fn the_busy_flag_follows_a_data_write() {
        let mut chip = Ym2203::new();
        chip.write_address(0x30);
        assert_eq!(chip.status(), 0);
        write(&mut chip, 0x30, 1);
        assert_eq!(chip.status(), STATUS_BUSY);
        chip.tick(BUSY, |_| {});
        assert_eq!(chip.status(), 0);
    }

    /// Frequency number 1024 in block 4 is 1024 * 2^4 / 2^21 cycles a sample: 1/128.
    #[test]
    fn each_of_the_three_channels_plays_its_pitch() {
        for channel in 0..3u8 {
            let mut chip = Ym2203::new();
            write(&mut chip, 0xB0 + channel, 7);
            for operator in 0..4u8 {
                let at = operator * 4 + channel;
                let level = if operator == 0 { 0 } else { 127 };
                for (register, value) in [(0x30, 1), (0x40, level), (0x50, 31), (0x80, 15)] {
                    write(&mut chip, register + at, value);
                }
            }
            write(&mut chip, 0xA4 + channel, 4 << 3 | 4);
            write(&mut chip, 0xA0 + channel, 0);
            write(&mut chip, 0x28, 0xF0 | channel);
            let wave = samples(&mut chip, 128 * 50);
            let cycles = wave
                .windows(2)
                .filter(|w| w[0].fm < 0.0 && w[1].fm >= 0.0)
                .count();
            assert!((49..=50).contains(&cycles), "channel {channel}: {cycles}");
        }
    }

    /// The SSG's tone is its clock, half the chip's, by 16 times the period.
    #[test]
    fn the_ssg_runs_at_half_the_clock() {
        let mut chip = Ym2203::new();
        for (register, value) in [(0, 36), (7, 0x3E), (8, 15)] {
            write(&mut chip, register, value);
        }
        let rises = samples(&mut chip, 16 * 100)
            .windows(2)
            .filter(|w| w[0].ssg[0] < 0.5 && w[1].ssg[0] >= 0.5)
            .count();
        assert!((99..=100).contains(&rises), "{rises}");
    }
}
