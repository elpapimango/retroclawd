//! What makes a CD32 of an A1200: Akiko with the CD drive and the save memory, the extended ROM, and the controllers with their shift
//! registers (facts AK1-AK13, CP1-CP4). The machine has no Gayle, no clock and no floppy drive.

use crate::bus::Bus;
use akiko::Akiko;
use serde::{Deserialize, Serialize};

/// The pad's buttons as its shift register sends them: bit 0 first (fact CP2). Red and blue are also the fire and second button of a
/// joystick when the pad is not being shifted.
pub mod pad {
    pub const BLUE: u8 = 1;
    pub const RED: u8 = 2;
    pub const YELLOW: u8 = 4;
    pub const GREEN: u8 = 8;
    /// The right and left buttons on the pad's front.
    pub const FORWARD: u8 = 16;
    pub const REVERSE: u8 = 32;
    pub const PLAY: u8 = 64;
}

/// One controller port with a CD32 pad.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Pad {
    /// A pad is plugged in; else the port is an Amiga mouse or joystick port as on the other machines.
    pub(crate) present: bool,
    pub(crate) buttons: u8,
    /// Pin 5 is held low: the buttons are shifted out on pin 9 by the rising edges of pin 6.
    shifting: bool,
    clock: bool,
    index: u8,
}

impl Pad {
    /// The machine sets pin 5 and pin 6 (true: high or left alone).
    fn pins(&mut self, pin5: bool, pin6: bool) {
        if pin5 {
            self.shifting = false;
            self.index = 0;
        } else {
            if self.shifting && pin6 && !self.clock {
                self.index = (self.index + 1).min(8);
            }
            self.shifting = true;
        }
        self.clock = pin6;
    }

    /// Pin 6 is pulled low by the red button, but not while it is the clock.
    fn pin6_low(&self) -> bool {
        !self.shifting && self.buttons & pad::RED != 0
    }

    /// Pin 9: the blue button, or the register's output: a low for each pressed button, a high after the seventh, lows from then on.
    fn pin9_low(&self) -> bool {
        match (self.shifting, self.index) {
            (false, _) => self.buttons & pad::BLUE != 0,
            (true, 0..=6) => self.buttons >> self.index & 1 == 1,
            (true, i) => i > 7,
        }
    }
}

/// The parts a CD32 has and the other models do not.
#[derive(Clone)]
pub(crate) struct Cd32 {
    pub(crate) ext: Vec<u8>,
    pub(crate) akiko: Akiko,
    pub(crate) pads: [Pad; 2],
    /// The ROM has switched the overlay off: from then on PA0 of CIA-A is the CD's mute line (fact AK11).
    pub(crate) overlay_done: bool,
    /// `cc_total` at the last scan line Akiko was given.
    line_at: u64,
}

/// The part of a save state only a CD32 has.
#[derive(Serialize, Deserialize)]
pub(crate) struct Cd32State {
    ext_sha1: [u8; 20],
    akiko: Akiko,
    pads: [Pad; 2],
    overlay_done: bool,
    line_at: u64,
}

impl Cd32 {
    pub(crate) fn new(ext: Vec<u8>, cc_hz: u32, always_double: bool) -> Self {
        let mut pads = [Pad::default(); 2];
        // the pad the machine is sold with is in port 2; port 1 is a mouse until a second pad is used
        pads[1].present = true;
        Self {
            ext,
            akiko: Akiko::new(cc_hz, always_double),
            pads,
            overlay_done: false,
            line_at: 0,
        }
    }

    pub(crate) fn snapshot(&self) -> Cd32State {
        Cd32State {
            ext_sha1: crate::state::sha1_of(&self.ext),
            akiko: self.akiko.snapshot(),
            pads: self.pads,
            overlay_done: self.overlay_done,
            line_at: self.line_at,
        }
    }

    /// This machine's parts as a state has them; `cc_total` is the state's clock.
    pub(crate) fn restored(&self, s: Cd32State, cc_total: u64) -> Result<Self, String> {
        if s.ext_sha1 != crate::state::sha1_of(&self.ext) {
            return Err("it was made with another extended ROM".into());
        }
        if s.line_at > cc_total || s.pads.iter().any(|p| p.index > 8) {
            return Err("the CD32 part is damaged".into());
        }
        Ok(Self {
            ext: self.ext.clone(),
            akiko: self.akiko.accept(s.akiko)?,
            pads: s.pads,
            overlay_done: s.overlay_done,
            line_at: s.line_at,
        })
    }

    /// A scan line has ended.
    pub(crate) fn line(&mut self, cc_total: u64, chip: &mut [u8]) {
        let cc = cc_total.saturating_sub(self.line_at).min(1000) as u32;
        self.line_at = cc_total;
        self.akiko.line(cc, chip);
    }
}

impl Bus {
    /// POTGO or CIA-A's port A was written: the lines to the pads and the overlay follow.
    pub(crate) fn cd32_lines(&mut self) {
        let (level, driven) = self.cia_a.port_a_output();
        let potgo = self.potgo;
        let Some(c) = self.cd32.as_mut() else {
            return;
        };
        if driven & 1 != 0 && level & 1 == 0 {
            c.overlay_done = true;
        }
        for (n, p) in c.pads.iter_mut().enumerate() {
            let (dat5, out5) = (0x0100u16 << (4 * n), 0x0200u16 << (4 * n));
            let fire = 0x40u8 << n;
            p.pins(
                potgo & out5 == 0 || potgo & dat5 != 0,
                driven & fire == 0 || level & fire != 0,
            );
        }
    }

    /// The pad on a port, if one is plugged in: whether it pulls pin 6 and pin 9 low.
    pub(crate) fn pad_pins(&self, port: usize) -> Option<(bool, bool)> {
        let p = &self.cd32.as_ref()?.pads[port];
        p.present.then(|| (p.pin6_low(), p.pin9_low()))
    }

    /// The CD's sound for the next output sample; silence while the mute line is low.
    pub(crate) fn cd_sample(&mut self) -> (i32, i32) {
        let (level, driven) = self.cia_a.port_a_output();
        let Some(c) = self.cd32.as_mut() else {
            return (0, 0);
        };
        let (l, r) = c.akiko.drive.sample();
        if driven & 1 != 0 && level & 1 == 0 {
            return (0, 0);
        }
        (i32::from(l), i32::from(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ROM's sequence: pin 5 low, then eight or nine clocks, reading pin 9 before each.
    fn shift_out(p: &mut Pad, n: usize) -> Vec<bool> {
        p.pins(true, true);
        p.pins(false, true);
        (0..n)
            .map(|_| {
                let low = p.pin9_low();
                p.pins(false, false);
                p.pins(false, true);
                low
            })
            .collect()
    }

    #[test]
    fn the_buttons_come_out_in_the_documented_order_then_a_one_then_zeros() {
        let mut p = Pad::default();
        let quiet = shift_out(&mut p, 10);
        assert_eq!(quiet, [vec![false; 8], vec![true; 2]].concat());
        for i in 0..7 {
            p.buttons = 1 << i;
            let got = shift_out(&mut p, 7);
            assert_eq!(got.iter().position(|b| *b), Some(i), "button {i}");
            assert_eq!(got.iter().filter(|b| **b).count(), 1);
        }
    }

    #[test]
    fn with_pin_5_high_the_pad_is_a_two_button_joystick() {
        let mut p = Pad {
            buttons: pad::RED,
            ..Pad::default()
        };
        p.pins(true, true);
        assert_eq!((p.pin6_low(), p.pin9_low()), (true, false));
        p.buttons = pad::BLUE | pad::PLAY;
        assert_eq!((p.pin6_low(), p.pin9_low()), (false, true));
        p.buttons = pad::RED;
        p.pins(false, true);
        assert!(!p.pin6_low(), "pin 6 is the clock now");
    }
}
