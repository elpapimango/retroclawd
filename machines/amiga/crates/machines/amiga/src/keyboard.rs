//! The keyboard on the CIA-A serial port (facts I1-I6): a queue of key codes, sent one byte at a time and held until the system acknowledges.
//!
//! The byte on the wire is the raw key code rotated left one bit (up/down flag in bit 0) and inverted, most significant bit first, one CNT
//! pulse per bit. After a byte the keyboard waits for the handshake, a pulse on SP made by putting the CIA's serial port in output mode
//! (CRA bit 6) and back. The queue holds ten codes; a code that does not fit is dropped (fact I4).

/// Codes the keyboard holds while the system has not read the previous one (fact I4).
pub const QUEUE: usize = 10;

/// Colour clocks per serial bit (fact I3, [H?]: the manual gives about 60 microseconds a bit; this is 60 us at 3.546895 MHz).
const BIT_CLOCKS: u32 = 213;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum State {
    Idle,
    /// Sending `byte`: `bit` bits are out, `left` colour clocks to the next one.
    Sending {
        byte: u8,
        bit: u8,
        left: u32,
    },
    /// The byte is out; the next code waits for the handshake.
    WaitAck,
}

/// The wire form of a raw key code (fact I1): rotated left, inverted, bit 7 of the code (1 = key up) ending in bit 0 before the inversion.
#[must_use]
pub fn wire_byte(code: u8, down: bool) -> u8 {
    let raw = (code & 0x7F) | if down { 0 } else { 0x80 };
    !raw.rotate_left(1)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Keyboard {
    queue: [u8; QUEUE],
    len: usize,
    state: State,
    /// CRA bit 6 as last seen: the handshake is its falling edge after a rise.
    spmode: bool,
    handshake_started: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Keyboard {
    /// Refuses a restored state whose queue length does not fit the queue.
    ///
    /// # Errors
    /// A message naming the field.
    pub fn validate(&self) -> Result<(), String> {
        if self.len > QUEUE {
            return Err("the keyboard queue is longer than it can be".into());
        }
        Ok(())
    }

    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: [0; QUEUE],
            len: 0,
            state: State::Idle,
            spmode: false,
            handshake_started: false,
        }
    }

    /// A key goes down or up. False when the queue was full and the code was dropped (fact I4).
    pub fn push(&mut self, code: u8, down: bool) -> bool {
        if self.len == QUEUE {
            return false;
        }
        self.queue[self.len] = wire_byte(code, down);
        self.len += 1;
        true
    }

    /// The next wire byte, when the keyboard may send one: the previous byte was acknowledged (`handshake`) and the queue holds a code.
    pub fn next_byte(&mut self, handshake: bool) -> Option<u8> {
        if !handshake || self.len == 0 {
            return None;
        }
        let b = self.queue[0];
        self.queue.copy_within(1..self.len, 0);
        self.len -= 1;
        Some(b)
    }

    /// Codes waiting in the queue.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.len
    }

    /// One colour clock. `spmode_out` is CRA bit 6 of CIA-A. Returns the SP level to clock into the CIA with a CNT pulse, when a bit leaves now.
    pub fn tick(&mut self, spmode_out: bool) -> Option<bool> {
        if spmode_out {
            self.handshake_started = true;
        } else if self.spmode && self.handshake_started {
            // the handshake pulse ended: the system has the byte (fact I5)
            self.handshake_started = false;
            if self.state == State::WaitAck {
                self.state = State::Idle;
            }
        }
        self.spmode = spmode_out;
        match self.state {
            State::Idle => {
                if let Some(byte) = self.next_byte(true) {
                    self.state = State::Sending {
                        byte,
                        bit: 0,
                        left: BIT_CLOCKS,
                    };
                }
                None
            }
            State::Sending { byte, bit, left } => {
                if left > 1 {
                    self.state = State::Sending {
                        byte,
                        bit,
                        left: left - 1,
                    };
                    return None;
                }
                let level = byte & (0x80 >> bit) != 0;
                self.state = if bit == 7 {
                    State::WaitAck
                } else {
                    State::Sending {
                        byte,
                        bit: bit + 1,
                        left: BIT_CLOCKS,
                    }
                };
                Some(level)
            }
            State::WaitAck => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_byte_is_rotated_and_inverted() {
        // key A is raw $20: down = ~($20 << 1) = $BF; up sets bit 7 first: ~($A0 rol 1) = ~$41 = $BE
        assert_eq!(wire_byte(0x20, true), 0xBF);
        assert_eq!(wire_byte(0x20, false), 0xBE);
    }

    #[test]
    fn the_queue_holds_ten_and_drops_the_eleventh() {
        let mut k = Keyboard::new();
        for i in 0..10 {
            assert!(k.push(i, true));
        }
        assert!(!k.push(10, true));
        assert_eq!(k.pending(), 10);
    }

    #[test]
    fn next_byte_waits_for_the_handshake() {
        let mut k = Keyboard::new();
        k.push(1, true);
        assert_eq!(k.next_byte(false), None);
        assert_eq!(k.next_byte(true), Some(wire_byte(1, true)));
    }
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    #[test]
    fn a_queue_longer_than_it_can_be_is_refused() {
        let mut k = Keyboard::new();
        assert!(k.validate().is_ok());
        k.len = QUEUE + 1;
        assert!(k.validate().is_err());
    }
}
