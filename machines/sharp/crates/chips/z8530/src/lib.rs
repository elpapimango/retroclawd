//! Zilog Z8530 serial communications controller: registers, receive FIFOs, interrupts and the modified vector, from the technical
//! manual. Characters come from the machine whole ([`Scc::receive`]); no line is timed bit by bit, and nothing listens to the
//! transmitters. Enough for the X68000's mouse (channel B) and for software that looks at its RS-232C port (channel A).
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const A: usize = 0;
pub const B: usize = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Port {
    wr: [u8; 16],
    pointer: u8,
    rx: VecDeque<u8>,
    overrun: bool,
    tx_pending: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scc {
    port: [Port; 2],
    vector: u8,
    control: u8,
    /// Interrupts under service, by the bit order of RR3.
    under_service: u8,
}

/// RR3's bits: receive, transmit and external of channel A (5, 4, 3) and channel B (2, 1, 0).
fn bit(port: usize, source: u8) -> u8 {
    1 << (source + if port == A { 3 } else { 0 })
}
const RX: u8 = 2;
const TX: u8 = 1;

impl Scc {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The request-to-send output (WR5 bit 1), asserted.
    #[must_use]
    pub fn rts(&self, port: usize) -> bool {
        self.port[port].wr[5] & 2 != 0
    }

    #[must_use]
    pub fn write_register(&self, port: usize, n: usize) -> u8 {
        self.port[port].wr[n]
    }

    /// A character arrives on the line.
    pub fn receive(&mut self, port: usize, v: u8) {
        let p = &mut self.port[port];
        if p.wr[3] & 1 == 0 {
            return;
        }
        if p.rx.len() == 3 {
            p.overrun = true;
            p.rx.pop_back();
        }
        p.rx.push_back(v);
    }

    fn pending(&self) -> u8 {
        let mut v = 0;
        for (n, p) in self.port.iter().enumerate() {
            if !p.rx.is_empty() && matches!(p.wr[1] >> 3 & 3, 1 | 2) {
                v |= bit(n, RX);
            }
            if p.tx_pending && p.wr[1] & 2 != 0 {
                v |= bit(n, TX);
            }
        }
        v
    }

    fn highest(&self) -> Option<u8> {
        let p = self.pending();
        (p != 0 && p > self.under_service).then(|| 7 - p.leading_zeros() as u8)
    }

    #[must_use]
    pub fn irq(&self) -> bool {
        self.control & 8 != 0 && self.highest().is_some()
    }

    fn modified_vector(&self) -> u8 {
        // B transmit 000, external 001, receive 010, special 011; A the same with the top bit set
        let code = match self.highest() {
            Some(5) => 6,
            Some(4) => 4,
            Some(3) => 5,
            Some(2) => 2,
            Some(1) => 0,
            Some(_) => 1,
            None => 3,
        };
        if self.control & 0x10 != 0 {
            let swapped = (code & 1) << 2 | code & 2 | code >> 2;
            self.vector & 0x8F | swapped << 4
        } else {
            self.vector & 0xF1 | code << 1
        }
    }

    /// The interrupt acknowledge cycle.
    pub fn iack(&mut self) -> Option<u8> {
        if !self.irq() {
            return None;
        }
        let v = if self.control & 1 != 0 { self.modified_vector() } else { self.vector };
        if let Some(n) = self.highest() {
            self.under_service |= 1 << n;
        }
        Some(v)
    }

    pub fn read_data(&mut self, port: usize) -> u8 {
        self.port[port].rx.pop_front().unwrap_or(0)
    }

    pub fn write_data(&mut self, port: usize, _v: u8) {
        // sent at once: the buffer is empty again
        self.port[port].tx_pending = true;
    }

    pub fn read_control(&mut self, port: usize) -> u8 {
        let pending = self.pending();
        let vector = self.modified_vector();
        let p = &mut self.port[port];
        let n = std::mem::take(&mut p.pointer);
        match n {
            0 | 4 => u8::from(!p.rx.is_empty()) | 0x04 | 0x28,
            1 | 5 => 0x07 | if p.overrun { 0x20 } else { 0 },
            2 | 6 if port == B => vector,
            2 | 6 => self.vector,
            3 | 7 if port == A => pending,
            8 => self.read_data(port),
            10 | 14 => 0,
            12 => p.wr[12],
            13 | 9 => p.wr[13],
            15 | 11 => p.wr[15],
            _ => 0,
        }
    }

    pub fn write_control(&mut self, port: usize, v: u8) {
        let n = std::mem::take(&mut self.port[port].pointer);
        if n == 0 {
            let p = &mut self.port[port];
            p.pointer = v & 7;
            match v >> 3 & 7 {
                1 => p.pointer |= 8,
                5 => p.tx_pending = false,
                6 => p.overrun = false,
                7 => {
                    if self.under_service != 0 {
                        self.under_service &= !(1 << (7 - self.under_service.leading_zeros()));
                    }
                }
                _ => {}
            }
            return;
        }
        match n {
            2 => self.vector = v,
            9 => {
                self.control = v & 0x3F;
                match v >> 6 {
                    1 => self.port[B] = Port::default(),
                    2 => self.port[A] = Port::default(),
                    3 => self.reset(),
                    _ => {}
                }
            }
            8 => self.write_data(port, v),
            _ => {
                let p = &mut self.port[port];
                p.wr[usize::from(n)] = v;
                if n == 3 && v & 1 == 0 {
                    p.rx.clear();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(s: &mut Scc, port: usize, n: u8, v: u8) {
        s.write_control(port, if n > 7 { 0x08 | n & 7 } else { n });
        s.write_control(port, v);
    }

    #[test]
    fn a_received_byte_interrupts_with_the_modified_vector() {
        let mut s = Scc::new();
        set(&mut s, B, 2, 0x50);
        set(&mut s, B, 9, 0x09);
        set(&mut s, B, 1, 0x10);
        set(&mut s, B, 3, 0xC1);
        s.receive(B, 0x12);
        assert!(s.irq());
        assert_eq!(s.iack(), Some(0x54));
        assert!(!s.irq(), "under service");
        assert_eq!(s.read_control(B) & 1, 1);
        assert_eq!(s.read_data(B), 0x12);
        s.write_control(B, 0x38);
        assert!(!s.irq());
        s.receive(B, 1);
        assert!(s.irq());
    }

    #[test]
    fn the_receiver_must_be_on_and_holds_three_bytes() {
        let mut s = Scc::new();
        s.receive(B, 1);
        assert_eq!(s.read_control(B) & 1, 0);
        set(&mut s, B, 3, 1);
        for v in 1..=4 {
            s.receive(B, v);
        }
        assert_eq!([s.read_data(B), s.read_data(B), s.read_data(B)], [1, 2, 4]);
        s.write_control(B, 1);
        assert_eq!(s.read_control(B) & 0x20, 0x20);
    }

    #[test]
    fn rts_follows_write_register_5() {
        let mut s = Scc::new();
        set(&mut s, B, 5, 0x62);
        assert!(s.rts(B));
        set(&mut s, B, 5, 0x60);
        assert!(!s.rts(B));
    }
}
