//! Atari Television Interface Adaptor: the 2600's video and sound chip.
//! Sources: Steve Wright, "Stella Programmer's Guide" (1979); Andrew Towers, "Atari 2600 TIA Hardware Notes" 1.0
//! (2003), <https://www.atarihq.com/danb/files/TIA_HW_Notes.txt> (positions, HMOVE, vertical delay, missile lock).
//!
//! The chip is stepped one colour clock at a time. A line is 228 clocks, the first 68 of them blank. Each of the five
//! objects has a position counter of 160 steps that advances while the line is visible, and by the extra clocks of
//! `HMOVE` while it is blank.
#![forbid(unsafe_code)]

mod audio;

pub use audio::{Channel, mix};
use serde::{Deserialize, Serialize};

pub const LINE_CLOCKS: u16 = 228;
pub const BLANK_CLOCKS: u16 = 68;
pub const WIDTH: usize = 160;

const P0: usize = 0;
const P1: usize = 1;
const M0: usize = 2;
const BL: usize = 4;

const NUSIZ0: u8 = 0x04;
const COLUP0: u8 = 0x06;
const COLUP1: u8 = 0x07;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const CTRLPF: u8 = 0x0a;
const REFP0: u8 = 0x0b;
const REFP1: u8 = 0x0c;
const PF0: u8 = 0x0d;
const PF1: u8 = 0x0e;
const PF2: u8 = 0x0f;
const ENAM0: u8 = 0x1d;
const ENABL: u8 = 0x1f;
const HMP0: u8 = 0x20;
const VDELP0: u8 = 0x25;
const VDELBL: u8 = 0x27;
const RESMP0: u8 = 0x28;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Object {
    /// 0..160; the main copy starts where this is 0.
    position: u8,
    /// Set by a reset strobe: the main copy is not drawn until the counter has wrapped.
    main_hidden: bool,
    /// Still receiving `HMOVE` clocks.
    moving: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tia {
    /// The layers a debugger keeps out of the picture, a bit each in the order of the machine's `LAYERS`. The program does not notice.
    #[cfg(feature = "debug")]
    #[serde(skip)]
    pub hidden_layers: u32,
    registers: [[u8; 32]; 2],
    /// The colour clock within the line.
    pub clock: u16,
    objects: [Object; 5],
    graphics: [u8; 2],
    graphics_old: [u8; 2],
    ball_old: u8,
    collisions: u16,
    /// The playfield bit being drawn: the shift register moves on every fourth clock, so a write in the middle of one
    /// of its pixels shows from the next.
    playfield: bool,
    /// Writes that take effect some clocks later: (clocks left, register, value).
    delayed: [(u8, u8, u8); 4],
    /// `HMOVE`: clocks until the next extra motion clock and the count of them so far (16: done).
    move_wait: u8,
    move_step: u8,
    /// This line's blank is 8 clocks longer.
    late_blank: bool,
    pub audio: [Channel; 2],
    /// Set by a `WSYNC` write until the line ends: the CPU waits.
    pub waiting: bool,
    /// `INPT0..5` levels (bit 7).
    pub inputs: [bool; 6],
    latched: [bool; 2],
    /// Paddles: the colour clocks each capacitor takes to charge (0: no paddle) and the clocks since the dump ended.
    pub paddles: [u32; 4],
    charge: u32,
}

impl Default for Tia {
    fn default() -> Self {
        Self {
            registers: [[0; 32]; 2],
            #[cfg(feature = "debug")]
            hidden_layers: 0,
            clock: 0,
            objects: [Object::default(); 5],
            graphics: [0; 2],
            graphics_old: [0; 2],
            ball_old: 0,
            collisions: 0,
            playfield: false,
            delayed: [(0, 0, 0); 4],
            move_wait: 0,
            move_step: 16,
            late_blank: false,
            audio: [Channel::default(); 2],
            waiting: false,
            inputs: [false, false, false, false, true, true],
            latched: [true; 2],
            paddles: [0; 4],
            charge: 0,
        }
    }
}

impl Tia {
    /// Whether a debugger keeps this layer out of the picture.
    #[inline]
    fn hides(&self, layer: u32) -> bool {
        #[cfg(feature = "debug")]
        return self.hidden_layers >> layer & 1 != 0;
        #[cfg(not(feature = "debug"))]
        {
            let _ = layer;
            false
        }
    }

    pub fn register(&self, index: u8) -> u8 {
        self.registers[usize::from(index >> 5) & 1][usize::from(index & 31)]
    }
    fn set(&mut self, index: u8, value: u8) {
        self.registers[usize::from(index >> 5) & 1][usize::from(index & 31)] = value;
    }

    pub fn vertical_sync(&self) -> bool {
        self.register(0x00) & 2 != 0
    }
    pub fn vertical_blank(&self) -> bool {
        self.register(0x01) & 2 != 0
    }

    /// A CPU read: only bits 7 and 6 are driven.
    pub fn read(&self, address: u16) -> u8 {
        let pair = |high: u16, low: u16| {
            (u8::from(self.collisions & (1 << high) != 0) << 7)
                | (u8::from(self.collisions & (1 << low) != 0) << 6)
        };
        match address & 0x0f {
            0 => pair(0, 1),
            1 => pair(2, 3),
            2 => pair(4, 5),
            3 => pair(6, 7),
            4 => pair(8, 9),
            5 => pair(10, 11),
            6 => pair(12, 15),
            7 => pair(13, 14),
            n @ 8..=13 => {
                let port = usize::from(n - 8);
                let mut level = self.inputs[port];
                let blank = self.register(0x01);
                if port < 4 && self.paddles[port] != 0 {
                    level = self.charge >= self.paddles[port];
                }
                if port < 4 && blank & 0x80 != 0 {
                    level = false;
                }
                if port >= 4 && blank & 0x40 != 0 {
                    level &= self.latched[port - 4];
                }
                u8::from(level) << 7
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, address: u16, value: u8) {
        let register = (address & 0x3f) as u8;
        match register {
            // A write that ends with the line's last cycle does not wait: the line it asks for has ended.
            0x02 => self.waiting = self.clock != 0,
            0x03 => self.clock = 0, // RSYNC
            0x10..=0x14 => self.reset_position(usize::from(register - 0x10)),
            0x15 | 0x16 => self.audio[usize::from(register - 0x15)].control = value & 0x0f,
            0x17 | 0x18 => self.audio[usize::from(register - 0x17)].frequency = value & 0x1f,
            0x19 | 0x1a => self.audio[usize::from(register - 0x19)].volume = value & 0x0f,
            0x2a => {
                // HMOVE
                for object in &mut self.objects {
                    object.moving = true;
                }
                self.move_step = 0;
                self.move_wait = 6;
                if self.clock < BLANK_CLOCKS - 2 || self.clock >= LINE_CLOCKS - 3 {
                    self.late_blank = true;
                }
            }
            0x2b => {
                for n in 0..5 {
                    self.set(HMP0 + n, 0);
                }
            }
            0x2c => self.collisions = 0,
            // Writes that reach the video output a little after the CPU's cycle.
            PF0..=PF2 => self.delay(2, register, value),
            0x1b | 0x1c | ENAM0..=ENABL | REFP0 | REFP1 => self.delay(1, register, value),
            _ => {
                if register == 0x01 {
                    if value & 0x80 != 0 {
                        self.charge = 0;
                    }
                    if value & 0x40 == 0 {
                        self.latched = [true; 2];
                    }
                    for port in 0..2 {
                        self.latched[port] &= self.inputs[4 + port];
                    }
                }
                if (RESMP0..=RESMP0 + 1).contains(&register)
                    && self.register(register) & 2 != 0
                    && value & 2 == 0
                {
                    self.release_missile(usize::from(register - RESMP0));
                }
                if register < 0x2d {
                    self.set(register, value);
                }
            }
        }
    }

    fn delay(&mut self, clocks: u8, register: u8, value: u8) {
        if let Some(slot) = self.delayed.iter_mut().find(|slot| slot.0 == 0) {
            *slot = (clocks, register, value);
        } else {
            self.apply(register, value);
        }
    }

    fn apply(&mut self, register: u8, value: u8) {
        match register {
            // Writing one player's graphics moves the other's to its vertical delay copy.
            0x1b => {
                self.graphics[0] = value;
                self.graphics_old[1] = self.graphics[1];
            }
            0x1c => {
                self.graphics[1] = value;
                self.graphics_old[0] = self.graphics[0];
                self.ball_old = self.register(ENABL);
            }
            _ => self.set(register, value),
        }
    }

    fn visible(&self) -> bool {
        self.clock >= BLANK_CLOCKS + if self.late_blank { 8 } else { 0 }
    }

    /// `RESxx`: the object appears a few clocks after the strobe, or at the left edge if the line is blank.
    fn reset_position(&mut self, index: usize) {
        let delay: u8 = match (index, self.visible()) {
            (P0 | P1, true) => 5,
            (P0 | P1, false) => 3,
            (_, true) => 4,
            (_, false) => 2,
        };
        let object = &mut self.objects[index];
        object.position = 160 - delay;
        object.main_hidden = index != BL;
    }

    /// Releasing `RESMPx` leaves the missile at the middle of its player.
    fn release_missile(&mut self, n: usize) {
        let middle = match self.register(NUSIZ0 + n as u8) & 7 {
            5 => 8,
            7 => 16,
            _ => 4,
        };
        let player = self.objects[n];
        let missile = &mut self.objects[M0 + n];
        missile.position = ((u16::from(player.position) + 160 - middle) % 160) as u8;
        missile.main_hidden = player.main_hidden;
    }

    fn advance(object: &mut Object) {
        object.position += 1;
        if object.position >= 160 {
            object.position = 0;
            object.main_hidden = false;
        }
    }

    /// The start of the copy that covers the object's position, if any: (distance into the copy).
    fn copy_at(object: &Object, nusiz: u8, width: u8) -> Option<u8> {
        let copies: &[u8] = match nusiz & 7 {
            1 => &[0, 16],
            2 => &[0, 32],
            3 => &[0, 16, 32],
            4 => &[0, 64],
            6 => &[0, 32, 64],
            _ => &[0],
        };
        copies.iter().find_map(|&start| {
            if start == 0 && object.main_hidden {
                return None;
            }
            let into = (u16::from(object.position) + 160 - u16::from(start)) % 160;
            (into < u16::from(width)).then_some(into as u8)
        })
    }

    fn player_pixel(&self, n: usize) -> bool {
        let nusiz = self.register(NUSIZ0 + n as u8) & 7;
        let (copies, shift) = match nusiz {
            5 => (0, 1),
            7 => (0, 2),
            other => (other, 0),
        };
        let graphics = if self.register(VDELP0 + n as u8) & 1 != 0 {
            self.graphics_old[n]
        } else {
            self.graphics[n]
        };
        if graphics == 0 {
            return false;
        }
        let mut object = self.objects[n];
        // a stretched player starts one clock later
        if shift != 0 {
            object.position = ((u16::from(object.position) + 159) % 160) as u8;
        }
        let Some(into) = Self::copy_at(&object, copies, 8 << shift) else {
            return false;
        };
        let bit = into >> shift;
        let reflected = self.register(REFP0 + n as u8) & 8 != 0;
        graphics & if reflected { 1 << bit } else { 0x80 >> bit } != 0
    }

    fn missile_pixel(&self, n: usize) -> bool {
        if self.register(ENAM0 + n as u8) & 2 == 0 || self.register(RESMP0 + n as u8) & 2 != 0 {
            return false;
        }
        let nusiz = self.register(NUSIZ0 + n as u8);
        let copies = match nusiz & 7 {
            5 | 7 => 0,
            other => other,
        };
        Self::copy_at(&self.objects[M0 + n], copies, 1 << ((nusiz >> 4) & 3)).is_some()
    }

    fn ball_pixel(&self) -> bool {
        let enabled = if self.register(VDELBL) & 1 != 0 {
            self.ball_old
        } else {
            self.register(ENABL)
        };
        enabled & 2 != 0 && self.objects[BL].position < 1 << ((self.register(CTRLPF) >> 4) & 3)
    }

    fn playfield_pixel(&self, x: usize) -> bool {
        let mut bit = x / 4;
        if bit >= 20 {
            bit -= 20;
            if self.register(CTRLPF) & 1 != 0 {
                bit = 19 - bit;
            }
        }
        match bit {
            0..=3 => self.register(PF0) & (0x10 << bit) != 0,
            4..=11 => self.register(PF1) & (0x80 >> (bit - 4)) != 0,
            _ => self.register(PF2) & (1 << (bit - 12)) != 0,
        }
    }

    /// Steps one colour clock. Returns the pixel drawn: its column and its colour (0 while blanked).
    pub fn tick(&mut self) -> Option<(usize, u8)> {
        for i in 0..self.delayed.len() {
            let (clocks, register, value) = self.delayed[i];
            if clocks != 0 {
                self.delayed[i].0 -= 1;
                if clocks == 1 {
                    self.apply(register, value);
                }
            }
        }
        let visible = self.visible();
        if self.move_step < 16 || self.objects.iter().any(|o| o.moving) {
            self.move_wait = self.move_wait.saturating_sub(1);
            if self.move_wait == 0 {
                self.move_wait = 4;
                let step = self.move_step;
                for n in 0..5 {
                    // the motion value with its sign bit turned over is the number of clocks
                    let clocks = (self.register(HMP0 + n as u8) >> 4) ^ 8;
                    let object = &mut self.objects[n];
                    if object.moving {
                        if step & 15 == clocks && step < 16 {
                            object.moving = false;
                        } else if !visible {
                            // while the line is visible the extra clock merges with the normal one
                            Self::advance(object);
                        }
                    }
                }
                self.move_step = (step + 1).min(16);
            }
        }

        let x = usize::from(self.clock.wrapping_sub(BLANK_CLOCKS));
        let mut pixel = None;
        if self.clock >= BLANK_CLOCKS && x.is_multiple_of(4) {
            self.playfield = self.playfield_pixel(x);
        }
        if visible {
            let p0 = self.player_pixel(0);
            let p1 = self.player_pixel(1);
            let m0 = self.missile_pixel(0);
            let m1 = self.missile_pixel(1);
            let bl = self.ball_pixel();
            let pf = self.playfield;
            for object in &mut self.objects {
                Self::advance(object);
            }
            let pairs = [
                (m0, p1),
                (m0, p0),
                (m1, p0),
                (m1, p1),
                (p0, pf),
                (p0, bl),
                (p1, pf),
                (p1, bl),
                (m0, pf),
                (m0, bl),
                (m1, pf),
                (m1, bl),
                (bl, pf),
                (p0, p1),
                (m0, m1),
                (false, false),
            ];
            for (bit, (a, b)) in pairs.into_iter().enumerate() {
                self.collisions |= u16::from(a && b) << bit;
            }
            let show = |on: bool, layer: u32| on && !self.hides(layer);
            let (pf, bl) = (show(pf, 0), show(bl, 1));
            let (p0, p1) = (show(p0, 2), show(p1, 3));
            let (m0, m1) = (show(m0, 4), show(m1, 5));
            let control = self.register(CTRLPF);
            let priority = control & 4 != 0;
            let field_colour = if control & 2 != 0 && !priority && pf {
                self.register(if x < 80 { COLUP0 } else { COLUP1 })
            } else {
                self.register(COLUPF)
            };
            let colour = if self.vertical_blank() {
                0
            } else if priority && (pf || bl) {
                field_colour
            } else if p0 || m0 {
                self.register(COLUP0)
            } else if p1 || m1 {
                self.register(COLUP1)
            } else if pf || bl {
                field_colour
            } else {
                self.register(COLUBK)
            };
            pixel = Some((x, colour & 0xfe));
        } else if self.clock >= BLANK_CLOCKS {
            pixel = Some((x, 0));
        }

        if self.register(0x01) & 0x80 == 0 {
            self.charge = self.charge.saturating_add(1);
        }
        self.clock += 1;
        // Two audio clocks a line.
        if self.clock == 9 || self.clock == 81 {
            self.audio[0].clock();
            self.audio[1].clock();
        }
        if self.clock >= LINE_CLOCKS {
            self.clock = 0;
            self.late_blank = false;
            self.waiting = false;
        }
        pixel
    }

    /// The pin levels of the fire buttons changed: a low one sets the latch when it is enabled.
    pub fn set_fire(&mut self, port: usize, pressed: bool) {
        self.inputs[4 + port] = !pressed;
        if pressed && self.register(0x01) & 0x40 != 0 {
            self.latched[port] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paddle_capacitor_charges_after_the_dump_ends() {
        let mut tia = Tia::default();
        tia.paddles[0] = 300;
        tia.write(0x01, 0x80);
        line(&mut tia);
        assert_eq!(tia.read(0x08), 0);
        tia.write(0x01, 0);
        line(&mut tia);
        assert_eq!(tia.read(0x08), 0);
        line(&mut tia);
        assert_eq!(tia.read(0x08), 0x80);
    }

    fn line(tia: &mut Tia) -> [u8; WIDTH] {
        let mut out = [0; WIDTH];
        for _ in 0..LINE_CLOCKS {
            if let Some((x, colour)) = tia.tick() {
                out[x] = colour;
            }
        }
        out
    }

    fn lit(line: &[u8]) -> Vec<usize> {
        (0..line.len()).filter(|&x| line[x] != 0).collect()
    }

    fn to(tia: &mut Tia, clock: u16) {
        while tia.clock != clock {
            tia.tick();
        }
    }

    #[test]
    fn a_player_reset_on_a_line_appears_five_clocks_later_from_the_next_line() {
        let mut tia = Tia::default();
        tia.write(0x06, 0x0e);
        tia.write(0x1b, 0x80);
        to(&mut tia, BLANK_CLOCKS + 50);
        tia.write(0x10, 0);
        to(&mut tia, 0);
        assert_eq!(lit(&line(&mut tia)), [55]);
    }

    #[test]
    fn hmove_shifts_by_the_motion_value() {
        for (value, shift) in [(0x10u8, -1i32), (0x70, -7), (0x00, 0), (0xf0, 1), (0x80, 8)] {
            let mut tia = Tia::default();
            tia.write(0x06, 0x0e);
            tia.write(0x1b, 0x80);
            to(&mut tia, BLANK_CLOCKS + 50);
            tia.write(0x10, 0);
            to(&mut tia, 0);
            line(&mut tia);
            tia.write(0x20, value);
            tia.write(0x2a, 0);
            line(&mut tia);
            assert_eq!(
                lit(&line(&mut tia)),
                [(55 + shift) as usize],
                "HM {value:02x}"
            );
        }
    }

    #[test]
    fn a_playfield_write_within_a_pixel_shows_from_the_next() {
        for (clock, first) in [(73, 76), (75, 76), (76, 80), (77, 80)] {
            let mut tia = Tia::default();
            tia.write(0x08, 0x0e);
            to(&mut tia, BLANK_CLOCKS + clock);
            tia.write(0x0f, 0xff);
            tia.write(0x0d, 0xf0);
            let mut out = vec![];
            while tia.clock != 0 {
                if let Some((x, colour)) = tia.tick()
                    && colour != 0
                {
                    out.push(x);
                }
            }
            assert_eq!(out[0], first, "written at {clock}");
        }
    }

    #[test]
    fn playfield_reflects_and_collides() {
        let mut tia = Tia::default();
        tia.write(0x08, 0x0e);
        tia.write(0x0d, 0x10);
        tia.write(0x0a, 1);
        for _ in 0..3 {
            tia.tick();
        }
        to(&mut tia, 0);
        let out = lit(&line(&mut tia));
        assert_eq!(out, [0, 1, 2, 3, 156, 157, 158, 159]);
    }
}
