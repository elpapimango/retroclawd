//! Mikey's timers, sound, interrupt latch, serial port and display registers.
//! Source: <http://www.monlynx.de/lynx/hardware.html> (register map), `lynx7.html` (sound), `lynx10.html` (timers
//! and interrupts) and `lynx5.html` (display).
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Ticks of the 16 MHz clock in the shortest timer period, one microsecond.
pub const MICROSECOND: u32 = 16;

const ENABLE_COUNT: u8 = 0x08;
const ENABLE_RELOAD: u8 = 0x10;
const RESET_DONE: u8 = 0x40;
const LINKED: u8 = 7;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Timer {
    pub backup: u8,
    pub control: u8,
    pub count: u8,
    pub done: bool,
}

impl Timer {
    /// One source clock. Returns whether the timer borrowed.
    fn clock(&mut self) -> bool {
        // a one-shot timer stays stopped until its done flag is cleared
        if self.control & ENABLE_COUNT == 0 || (self.done && self.control & ENABLE_RELOAD == 0) {
            return false;
        }
        if self.count > 0 {
            self.count -= 1;
            return false;
        }
        self.done = true;
        if self.control & ENABLE_RELOAD != 0 {
            self.count = self.backup;
        }
        true
    }

    fn set_control(&mut self, value: u8) {
        self.control = value;
        if value & RESET_DONE != 0 {
            self.done = false;
        }
    }

    fn source(&self) -> u8 {
        self.control & 7
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Voice {
    pub volume: u8,
    feedback: u8,
    pub output: u8,
    pub timer: Timer,
    shift: u16,
}

impl Voice {
    fn advance(&mut self) {
        // taps: bits 0-5 and 10, 11 from the feedback register, bit 7 from the control register
        let mut taps = u16::from(self.feedback & 0x3f) | u16::from(self.feedback >> 6) << 10;
        taps |= u16::from(self.timer.control & 0x80);
        let bit = (self.shift & taps).count_ones() & 1 == 0;
        self.shift = (self.shift << 1 | u16::from(bit)) & 0xfff;
        let volume = i16::from(self.volume as i8);
        let signed = if bit { volume } else { -volume };
        let level = if self.timer.control & 0x20 != 0 {
            (i16::from(self.output as i8) + signed).clamp(-128, 127)
        } else {
            signed.clamp(-128, 127)
        };
        self.output = level as u8;
    }
}

/// What a timer's borrow tells the machine.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Events {
    /// Timer 0: a display line has ended.
    pub line: bool,
    /// Timer 2: a frame has ended.
    pub frame: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Mikey {
    pub timers: [Timer; 8],
    pub voices: [Voice; 4],
    /// Microseconds since reset.
    time: u64,
    pending: u8,
    /// Channels cut off from the ears.
    stereo: u8,
    serial_control: u8,
    received: u8,
    receive_full: bool,
    transmit: u8,
    /// Timer 4 borrows left until the byte on the wire has arrived.
    sending: u16,
    pub display_control: u8,
    pub display_address: u16,
    /// Green of each pen, then blue and red.
    pub green: [u8; 16],
    pub blue_red: [u8; 16],
}

impl Default for Mikey {
    fn default() -> Self {
        Self {
            timers: [Timer::default(); 8],
            voices: [Voice::default(); 4],
            time: 0,
            pending: 0,
            stereo: 0,
            serial_control: 0,
            received: 0,
            receive_full: false,
            transmit: 0,
            sending: 0,
            display_control: 0,
            display_address: 0,
            green: [0; 16],
            blue_red: [0; 16],
        }
    }
}

/// Eight bits, start, parity and stop, at an eighth of timer 4's rate.
const SERIAL_PERIODS: u16 = 11 * 8;

impl Mikey {
    /// Runs one microsecond.
    pub fn tick(&mut self) -> Events {
        self.time += 1;
        let mut events = Events::default();
        for first in [0, 2, 4, 6, 1, 3, 5, 7] {
            let source = self.timers[first].source();
            if source != LINKED && self.time & ((1 << source) - 1) == 0 {
                self.clock_timer(first, &mut events);
            }
        }
        for voice in 0..4 {
            let source = self.voices[voice].timer.source();
            if source != LINKED && self.time & ((1 << source) - 1) == 0 {
                self.clock_voice(voice, &mut events);
            }
        }
        events
    }

    /// A clock into timer `n`, and into what hangs on it.
    fn clock_timer(&mut self, n: usize, events: &mut Events) {
        if !self.timers[n].clock() {
            return;
        }
        match n {
            0 => events.line = true,
            2 => events.frame = true,
            4 => self.serial_clock(),
            _ => {}
        }
        if n != 4 && self.timers[n].control & 0x80 != 0 {
            self.pending |= 1 << n;
        }
        let next = match n {
            0 => Some(2),
            2 => Some(4),
            1 => Some(3),
            3 => Some(5),
            5 => Some(7),
            _ => None,
        };
        if let Some(next) = next {
            if self.timers[next].source() == LINKED {
                self.clock_timer(next, events);
            }
        }
        if n == 7 && self.voices[0].timer.source() == LINKED {
            self.clock_voice(0, events);
        }
    }

    fn clock_voice(&mut self, n: usize, events: &mut Events) {
        if !self.voices[n].timer.clock() {
            return;
        }
        self.voices[n].advance();
        if n < 3 {
            if self.voices[n + 1].timer.source() == LINKED {
                self.clock_voice(n + 1, events);
            }
        } else if self.timers[1].source() == LINKED {
            self.clock_timer(1, events);
        }
    }

    fn serial_clock(&mut self) {
        if self.sending > 0 {
            self.sending -= 1;
            if self.sending == 0 {
                // one wire carries both directions, so the console hears itself
                self.received = self.transmit;
                self.receive_full = true;
            }
        }
    }

    fn serial_interrupt(&self) -> bool {
        (self.serial_control & 0x80 != 0 && self.sending == 0)
            || (self.serial_control & 0x40 != 0 && self.receive_full)
    }

    fn latch(&self) -> u8 {
        self.pending | u8::from(self.serial_interrupt()) << 4
    }

    /// The interrupt line to the CPU.
    pub fn irq(&self) -> bool {
        self.latch() != 0
    }

    pub fn read(&mut self, address: u8) -> u8 {
        if address == 0x8d {
            self.receive_full = false;
        }
        self.peek(address)
    }

    pub fn peek(&self, address: u8) -> u8 {
        match address {
            0x00..=0x1f => {
                let timer = &self.timers[usize::from(address >> 2)];
                match address & 3 {
                    0 => timer.backup,
                    1 => timer.control,
                    2 => timer.count,
                    _ => u8::from(timer.done) << 3,
                }
            }
            0x20..=0x3f => {
                let voice = &self.voices[usize::from((address - 0x20) >> 3)];
                match address & 7 {
                    0 => voice.volume,
                    1 => voice.feedback,
                    2 => voice.output,
                    3 => voice.shift as u8,
                    4 => voice.timer.backup,
                    5 => voice.timer.control,
                    6 => voice.timer.count,
                    _ => ((voice.shift >> 4) as u8 & 0xf0) | u8::from(voice.timer.done) << 3,
                }
            }
            0x50 => self.stereo,
            0x80 | 0x81 => self.latch(),
            0x84 | 0x85 | 0x86 => 0,
            0x88 => 0x01,
            0x8c => {
                let idle = self.sending == 0;
                u8::from(idle) << 7 | u8::from(self.receive_full) << 6 | u8::from(idle) << 5
            }
            0x8d => self.received,
            0xa0..=0xaf => self.green[usize::from(address & 15)],
            0xb0..=0xbf => self.blue_red[usize::from(address & 15)],
            _ => 0xff,
        }
    }

    pub fn write(&mut self, address: u8, value: u8) {
        match address {
            0x00..=0x1f => {
                let timer = &mut self.timers[usize::from(address >> 2)];
                match address & 3 {
                    0 => timer.backup = value,
                    1 => timer.set_control(value),
                    2 => timer.count = value,
                    _ => timer.done = value & 8 != 0,
                }
            }
            0x20..=0x3f => {
                let voice = &mut self.voices[usize::from((address - 0x20) >> 3)];
                match address & 7 {
                    0 => voice.volume = value,
                    1 => voice.feedback = value,
                    2 => voice.output = value,
                    3 => voice.shift = voice.shift & 0xf00 | u16::from(value),
                    4 => voice.timer.backup = value,
                    5 => voice.timer.set_control(value),
                    6 => voice.timer.count = value,
                    _ => voice.shift = voice.shift & 0x0ff | u16::from(value & 0xf0) << 4,
                }
            }
            0x50 => self.stereo = value,
            0x80 => self.pending &= !value,
            0x81 => self.pending |= value & !0x10,
            0x8c => self.serial_control = value,
            0x8d => {
                self.transmit = value;
                self.sending = SERIAL_PERIODS;
            }
            0x92 => self.display_control = value & 15,
            0x94 => self.display_address = self.display_address & 0xff00 | u16::from(value),
            0x95 => self.display_address = self.display_address & 0x00ff | u16::from(value) << 8,
            0xa0..=0xaf => self.green[usize::from(address & 15)] = value & 15,
            0xb0..=0xbf => self.blue_red[usize::from(address & 15)] = value,
            _ => {}
        }
    }

    /// The mix of the four channels, -1 to 1.
    pub fn level(&self) -> f32 {
        let sum: i32 = self
            .voices
            .iter()
            .enumerate()
            .filter(|(n, _)| self.stereo & (0x11 << n) != 0x11 << n)
            .map(|(_, voice)| i32::from(voice.output as i8))
            .sum();
        sum as f32 / 512.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_timers_count_lines_into_frames_and_interrupt() {
        let mut mikey = Mikey::default();
        // the documented 60 Hz setting: 159 us lines, 105 lines
        for (at, value) in [
            (0x00, 158),
            (0x01, 0x18),
            (0x02, 158),
            (0x08, 104),
            (0x09, 0x9f),
            (0x0a, 104),
        ] {
            mikey.write(at, value);
        }
        let (mut lines, mut frames) = (0, 0);
        for _ in 0..159 * 105 + 1 {
            let events = mikey.tick();
            lines += u32::from(events.line);
            frames += u32::from(events.frame);
        }
        assert_eq!(frames, 1);
        assert!((105..=106).contains(&lines), "{lines}");
        assert!(mikey.irq());
        mikey.write(0x80, 0xff);
        assert!(!mikey.irq());
    }

    #[test]
    fn a_channel_makes_a_wave_and_a_sent_byte_comes_back() {
        let mut mikey = Mikey::default();
        for (at, value) in [(0x20, 100), (0x21, 0x01), (0x24, 1), (0x25, 0x18)] {
            mikey.write(at, value);
        }
        let levels: Vec<i8> = (0..16)
            .map(|_| {
                mikey.tick();
                mikey.voices[0].output as i8
            })
            .collect();
        assert!(
            levels.contains(&100) && levels.contains(&-100),
            "{levels:?}"
        );
        mikey.write(0x10, 1);
        mikey.write(0x11, 0x18);
        mikey.write(0x8d, 0x5a);
        assert_eq!(mikey.peek(0x8c) & 0x40, 0);
        for _ in 0..1000 {
            mikey.tick();
        }
        assert_eq!((mikey.peek(0x8c) & 0x40, mikey.read(0x8d)), (0x40, 0x5a));
    }
}
