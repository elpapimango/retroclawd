//! The two controller ports: the mouse counters and the joystick decode of `JOY0DAT`/`JOY1DAT`, the buttons (facts I7-I12).

/// What is pressed on a joystick: bit flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JoyBits(pub u8);

impl JoyBits {
    pub const UP: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    /// The first button (pin 6): `PRA` bit 6 (port 0) or 7 (port 1) reads low.
    pub const FIRE: u8 = 16;
    /// The second button (pin 9): the pot pin `POTGOR` bit 10 (port 0) or 14 (port 1) reads low.
    pub const FIRE2: u8 = 32;
    /// The third button (pin 5): `POTGOR` bit 8 (port 0) or 12 (port 1) reads low.
    pub const FIRE3: u8 = 64;

    #[must_use]
    pub fn has(self, flag: u8) -> bool {
        self.0 & flag != 0
    }
}

/// One controller port: the counters of a mouse and the buttons.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Port {
    /// The mouse counters (wrap at 256, fact I8).
    pub x: u8,
    pub y: u8,
    /// A joystick's directions: when any is down, the port reads as a joystick (fact I9).
    pub joy: JoyBits,
    /// Mouse buttons: left, right, middle.
    pub mouse_buttons: [bool; 3],
}

impl Port {
    /// The word `JOYxDAT` reads (facts I8, I9): a joystick direction takes the port; else the mouse counters, Y in the high byte.
    #[must_use]
    pub fn dat(&self) -> u16 {
        let j = self.joy;
        if j.0 & (JoyBits::UP | JoyBits::DOWN | JoyBits::LEFT | JoyBits::RIGHT) != 0 {
            // Decoded by software as right = bit 1, left = bit 9, down = bit 1 xor bit 0, up = bit 9 xor bit 8 (HRM "Controller Port
            // Registers"). The reference puts the direction into the counters' bytes ([O] p35: right $..FF, down $..01, left $FF.., up $01..);
            // the same values are used here, so the bits software ignores read as they do there (fact I9).
            let (r, l, d, u) = (
                j.has(JoyBits::RIGHT),
                j.has(JoyBits::LEFT),
                j.has(JoyBits::DOWN),
                j.has(JoyBits::UP),
            );
            let x: u8 = match (r, d) {
                (true, true) => 0x02,
                (true, false) => 0xFF,
                (false, true) => 0x01,
                _ => 0,
            };
            let y: u8 = match (l, u) {
                (true, true) => 0x02,
                (true, false) => 0xFF,
                (false, true) => 0x01,
                _ => 0,
            };
            return u16::from(y) << 8 | u16::from(x);
        }
        u16::from(self.y) << 8 | u16::from(self.x)
    }

    /// The first button is down (a mouse's left button or a joystick's fire).
    #[must_use]
    pub fn fire(&self) -> bool {
        self.mouse_buttons[0] || self.joy.has(JoyBits::FIRE)
    }

    /// The pot-pin buttons (the second and third): right and middle mouse buttons, or the joystick's.
    #[must_use]
    pub fn right(&self) -> bool {
        self.mouse_buttons[1] || self.joy.has(JoyBits::FIRE2)
    }

    #[must_use]
    pub fn middle(&self) -> bool {
        self.mouse_buttons[2] || self.joy.has(JoyBits::FIRE3)
    }
}
