//! The far end of an RS-232 interface on the user port of a C64, C128 or VIC-20, whose KERNAL sends and receives every bit
//! itself. The line runs at a rate of its own: a program set to another one gets the framing errors it would get from a modem.
//!
//! All levels are those at the user port: 1 is mark (idle) and "on" for the handshake lines (the KERNAL's `$DD01` / `$9110`).

pub mod net;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Port B of the user port.
pub const RXD: u8 = 0x01;
pub const RTS: u8 = 0x02;
const RI: u8 = 0x08;
const DCD: u8 = 0x10;

/// Bytes kept in either direction.
const QUEUE: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rs232Line {
    /// Clock cycles of a bit, in 1/256.
    bit: u32,
    /// Nothing is sent to the program while its RTS is off.
    rts_flow: bool,
    carrier: bool,
    /// The program's byte: bits still to come (start bit first) and the time to the middle of the next.
    sending: Option<(u8, u8, i64)>,
    sent: VecDeque<u8>,
    /// Our byte: the bits still to go, the lowest first, a 1 above them, and the time to the next.
    receiving: Option<(u16, i64)>,
    received: VecDeque<u8>,
    /// Bytes of the program that had no stop bit.
    framing_errors: u32,
}

impl Rs232Line {
    pub fn new(baud: u32, clock_hz: u64, rts_flow: bool) -> Self {
        Self {
            bit: ((clock_hz * 256) / u64::from(baud.max(50))) as u32,
            rts_flow,
            carrier: false,
            sending: None,
            sent: VecDeque::new(),
            receiving: None,
            received: VecDeque::new(),
            framing_errors: 0,
        }
    }

    /// Runs `cycles` with the program's TXD and RTS as they are; returns the level of RXD.
    pub fn step(&mut self, cycles: u32, txd: bool, rts: bool) -> bool {
        let time = i64::from(cycles) * 256;
        let bit = i64::from(self.bit);
        match &mut self.sending {
            None => {
                if !txd {
                    // A start bit: look at the middle of it and of the nine that follow.
                    self.sending = Some((0, 0, bit / 2));
                }
            }
            Some((count, byte, left)) => {
                *left -= time;
                if *left <= 0 {
                    *left += bit;
                    *count += 1;
                    match *count {
                        1 if txd => self.sending = None, // a glitch
                        1 => {}
                        2..=9 => *byte |= u8::from(txd) << (*count - 2),
                        _ => {
                            let byte = *byte;
                            self.sending = None;
                            if !txd {
                                self.framing_errors += 1;
                            } else if self.sent.len() < QUEUE {
                                self.sent.push_back(byte);
                            }
                        }
                    }
                }
            }
        }
        if let Some((bits, left)) = &mut self.receiving {
            *left -= time;
            if *left <= 0 {
                *left += bit;
                *bits >>= 1;
                if *bits <= 1 {
                    self.receiving = None;
                }
            }
        } else if (rts || !self.rts_flow)
            && let Some(byte) = self.received.pop_front()
        {
            // Start bit, eight data bits, two stop bits.
            self.receiving = Some(((0b111 << 8 | u16::from(byte)) << 1, bit));
        }
        self.receiving.is_none_or(|(bits, _)| bits & 1 != 0)
    }

    /// What the program reads on the lines that are inputs.
    pub fn port_b(&self) -> u8 {
        let rxd = self.receiving.is_none_or(|(bits, _)| bits & 1 != 0);
        let mut port = !RI;
        if !rxd {
            port &= !RXD;
        }
        if !self.carrier {
            port &= !DCD;
        }
        port
    }

    /// Takes a saved line's bytes and bits; the rate and the handshake stay as this one was set up.
    pub fn restore(&mut self, saved: Self) {
        *self = Self {
            bit: self.bit,
            rts_flow: self.rts_flow,
            carrier: self.carrier,
            sending: saved
                .sending
                .filter(|&(count, _, left)| count < 10 && left.abs() < 1 << 40),
            receiving: saved.receiving.filter(|&(_, left)| left.abs() < 1 << 40),
            ..saved
        };
    }

    /// Whether somebody is at the other end (DCD).
    pub fn set_carrier(&mut self, present: bool) {
        self.carrier = present;
    }

    pub fn take_sent(&mut self) -> Vec<u8> {
        self.sent.drain(..).collect()
    }

    pub fn push(&mut self, byte: u8) {
        if self.received.len() < QUEUE {
            self.received.push_back(byte);
        }
    }

    pub fn backlog(&self) -> usize {
        self.received.len()
    }

    pub fn framing_errors(&self) -> u32 {
        self.framing_errors
    }
}

impl net::Endpoint for Rs232Line {
    fn set_carrier(&mut self, present: bool) {
        self.set_carrier(present);
    }
    fn take_sent(&mut self) -> Vec<u8> {
        self.take_sent()
    }
    fn push(&mut self, byte: u8) {
        self.push(byte);
    }
    fn backlog(&self) -> usize {
        self.backlog()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two lines, each other's far end.
    #[test]
    fn what_one_end_sends_the_other_receives_at_the_same_rate_only() {
        for (baud, same) in [(1200, true), (300, false)] {
            let mut a = Rs232Line::new(1200, 1_000_000, false);
            let mut b = Rs232Line::new(baud, 1_000_000, false);
            for byte in [0x00, 0x55, 0xFF, 0x41] {
                a.push(byte);
            }
            for _ in 0..20_000 {
                let level = a.step(3, true, true);
                b.step(3, level, true);
            }
            assert_eq!(b.take_sent() == [0x00, 0x55, 0xFF, 0x41], same);
        }
    }

    #[test]
    fn rts_holds_the_far_end_back_when_asked_to() {
        let mut line = Rs232Line::new(2400, 1_000_000, true);
        line.push(0);
        assert!((0..1000).all(|_| line.step(10, true, false)));
        assert_eq!(line.backlog(), 1);
        line.step(10, true, true);
        assert_eq!(line.port_b() & RXD, 0);
        assert_eq!(line.port_b() & DCD, 0);
        line.set_carrier(true);
        assert_ne!(line.port_b() & DCD, 0);
    }
}
