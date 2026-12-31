//! RR-Net (and the TFE/64NIC adapter) ethernet cartridge: a CS8900A behind the
//! `$DE00`/`$DF00` I/O window. In RR-Net mode ports 0-1 are not decoded and the
//! rest are wired with address bit 3 inverted (VICE's `ethernetcart.c`).
//!
//! With `loopback` on, every frame the program transmits is received back, which is enough to run software that detects the
//! card and exercises its driver. Without it the host takes the frames to a network, if it has one.

use cs8900a::Cs8900a;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Frames kept for a host that does not take them.
const OUTGOING: usize = 64;
/// The shortest Ethernet frame, without its checksum; a network card fills shorter ones up.
const SHORTEST_FRAME: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RrNet {
    pub chip: Cs8900a,
    pub loopback: bool,
    /// `0xDE` or `0xDF`.
    pub page: u8,
    /// Frames the program transmitted (kept for the host/tests to inspect).
    pub sent: u64,
    /// Frames for the host's network.
    #[serde(skip)]
    pub outgoing: VecDeque<Vec<u8>>,
}

impl RrNet {
    pub fn new(page: u8, loopback: bool) -> Self {
        RrNet {
            chip: Cs8900a::new(),
            loopback,
            page,
            sent: 0,
            outgoing: VecDeque::new(),
        }
    }

    fn port(offset: u8) -> Option<u8> {
        (offset >= 2).then_some((offset & 0x0F) ^ 8)
    }

    pub fn read(&mut self, offset: u8) -> u8 {
        Self::port(offset).map_or(0, |p| self.chip.read(p))
    }

    pub fn peek(&self, offset: u8) -> u8 {
        Self::port(offset).map_or(0, |p| self.chip.peek(p))
    }

    pub fn write(&mut self, offset: u8, value: u8) {
        if let Some(p) = Self::port(offset) {
            self.chip.write(p, value);
        }
    }

    /// Moves transmitted frames to the receive side when looping back.
    pub fn pump(&mut self) {
        while let Some(frame) = self.chip.take_tx_frame() {
            self.sent += 1;
            if self.loopback {
                self.chip.push_rx_frame(frame);
            } else {
                if self.outgoing.len() == OUTGOING {
                    self.outgoing.pop_front();
                }
                self.outgoing.push_back(frame);
            }
        }
    }

    /// A frame from the network.
    pub fn receive(&mut self, mut frame: Vec<u8>) {
        frame.resize(frame.len().max(SHORTEST_FRAME), 0);
        self.chip.push_rx_frame(frame);
    }
}
