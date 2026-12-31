//! A pair of paddles or a light pen in the control port, moved by the host's mouse or (the paddles) by keys.

use serde::{Deserialize, Serialize};
use vic_i::Vic;

/// Cycles between two conversions of the paddles.
const CONVERSION: u16 = 512;
/// Cycles a held paddle key takes for a step (255 of them in about half a second).
const KEY_STEP: u16 = 2048;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mouse {
    #[default]
    Off,
    /// Turns the paddles; its buttons are theirs.
    Paddles,
    /// Points a pen at the picture; its button is on the joystick's "up" line.
    LightPen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Pointer {
    pub mouse: Mouse,
    /// The registers' values; 255 while nothing has been turned.
    paddles: [u8; 2],
    /// Which way a key is turning each.
    turning: [i8; 2],
    fire: [bool; 2],
    buttons: [bool; 2],
    /// Where the pen points, in dots of the whole picture.
    pen: (u16, u16),
    /// The pen sees the beam in this cycle.
    pub lit: bool,
    time: u16,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            mouse: Mouse::Off,
            paddles: [255; 2],
            turning: [0; 2],
            fire: [false; 2],
            buttons: [false; 2],
            pen: (136, 140),
            lit: false,
            time: 0,
        }
    }
}

impl Pointer {
    pub fn moved(&mut self, dx: i32, dy: i32, vic: &Vic) {
        match self.mouse {
            Mouse::Off => {}
            Mouse::Paddles => {
                for (paddle, by) in self.paddles.iter_mut().zip([dx, dy]) {
                    // To the right is a smaller resistance.
                    *paddle = (i32::from(*paddle) - by / 2).clamp(0, 255) as u8;
                }
            }
            Mouse::LightPen => {
                let to = |from: u16, by: i32, end: u16| {
                    i32::from(from)
                        .saturating_add(by)
                        .clamp(0, i32::from(end) - 1) as u16
                };
                self.pen = (
                    to(self.pen.0, dx, vic.standard().width()),
                    to(self.pen.1, dy, vic.standard().height()),
                );
            }
        }
    }

    pub fn button(&mut self, right: bool, pressed: bool) {
        self.buttons[usize::from(right)] = pressed;
    }

    /// `PaddleADec`, `PaddleBFire` and so on; false for any other key.
    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        let Some(place) = crate::PADDLE_KEYS
            .iter()
            .position(|key| key.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        let paddle = place / 3;
        match place % 3 {
            2 => self.fire[paddle] = pressed,
            which => {
                self.turning[paddle] = i8::from(pressed) * (which as i8 * 2 - 1);
                if pressed && self.paddles == [255; 2] {
                    // The first touch connects them, half turned.
                    self.paddles = [128; 2];
                }
            }
        }
        true
    }

    /// The joystick lines pressed: 0x04 up, 0x10 left (paddle A), 0x80 right (paddle B).
    pub fn lines(&self) -> u8 {
        let paddles = self.mouse == Mouse::Paddles;
        let mut lines = 0;
        if self.fire[0] || (paddles && self.buttons[0]) {
            lines |= 0x10;
        }
        if self.fire[1] || (paddles && self.buttons[1]) {
            lines |= 0x80;
        }
        if self.mouse == Mouse::LightPen && self.buttons[0] {
            lines |= 0x04;
        }
        lines
    }

    pub fn tick(&mut self, vic: &mut Vic) {
        if self.mouse == Mouse::LightPen {
            let (x, y) = vic.beam();
            self.lit = y == self.pen.1 && x == self.pen.0 & !3;
        }
        self.time = (self.time + 1) % KEY_STEP;
        if self.time == 0 {
            for (paddle, by) in self.paddles.iter_mut().zip(self.turning) {
                *paddle = paddle.saturating_add_signed(by);
            }
        }
        if self.time.is_multiple_of(CONVERSION) {
            vic.set_paddles(self.paddles);
        }
    }

    /// The host's own setting stays when a state is loaded.
    pub fn restore(&mut self, saved: Self) {
        *self = Self {
            mouse: self.mouse,
            time: saved.time % KEY_STEP,
            ..saved
        };
        self.pen = (self.pen.0.min(259), self.pen.1.min(260));
    }
}
