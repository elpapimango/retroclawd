//! The IEEE-488 bus with one disk drive on it, at the level of its lines: the KERNAL (or a program of its own) does the three-wire
//! handshake with `DAV`, `NRFD` and `NDAC`, and [`Device`] answers it. What is on the disk is the virtual drive's work.
//!
//! A line is a wired AND: it is high unless somebody pulls it low, and low means true (facts PI1-PI4).

use d64::D64;
use serde::{Deserialize, Serialize};
use virtual_drive::VirtualDrive;

const STATUS_EOI: u8 = 0x40;
const STATUS_TIMEOUT: u8 = 0x02;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lines {
    /// The levels of the data lines: a one is a low line.
    pub data: u8,
    pub atn: bool,
    pub dav: bool,
    pub nrfd: bool,
    pub ndac: bool,
    pub eoi: bool,
}

impl Lines {
    pub const RELEASED: Lines = Lines {
        data: 0xFF,
        atn: true,
        dav: true,
        nrfd: true,
        ndac: true,
        eoi: true,
    };

    pub fn and(self, o: Lines) -> Lines {
        Lines {
            data: self.data & o.data,
            atn: self.atn && o.atn,
            dav: self.dav && o.dav,
            nrfd: self.nrfd && o.nrfd,
            ndac: self.ndac && o.ndac,
            eoi: self.eoi && o.eoi,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    /// Not in a transfer.
    Idle,
    /// As an acceptor: ready for a byte, or holding one until the talker takes it back.
    Ready,
    Taken,
    /// As a talker: waiting for the listener, showing a byte, waiting for the listener to let go of it.
    Waiting,
    Showing,
    Shown,
}

/// A byte asked of the drive that nobody took yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Unsent {
    channel: u8,
    byte: u8,
    last: bool,
}

/// A disk drive at one address, with a disk in it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    drive: VirtualDrive,
    pub address: u8,
    phase: Phase,
    listening: bool,
    /// The channel it talks on, once the secondary address said so.
    talking: Option<u8>,
    addressed: bool,
    unsent: Option<Unsent>,
    out: Lines,
    atn: bool,
    /// The guest wrote to the disk since it was put in or saved.
    pub changed: bool,
}

impl Device {
    pub fn new(address: u8) -> Self {
        Self {
            drive: VirtualDrive::new("CBM DOS V2.6 4040"),
            address,
            phase: Phase::Idle,
            listening: false,
            talking: None,
            addressed: false,
            unsent: None,
            out: Lines::RELEASED,
            atn: true,
            changed: false,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.drive.is_valid()
            && (4..=30).contains(&self.address)
            && self.talking.is_none_or(|c| c < 16)
    }

    pub fn out(&self) -> Lines {
        self.out
    }

    fn command(&mut self, disk: &mut D64, byte: u8) {
        match byte {
            0x3F => {
                if self.listening {
                    self.changed |= self.drive.unlisten(disk);
                }
                self.listening = false;
            }
            0x5F => {
                if self.addressed {
                    self.drive.untalk();
                }
                (self.addressed, self.talking) = (false, None);
            }
            0x20..=0x3E => {
                self.listening = byte & 0x1F == self.address;
                if self.listening {
                    (self.addressed, self.talking) = (false, None);
                    self.drive.untalk();
                    self.drive.listen();
                }
            }
            0x40..=0x5E => {
                self.addressed = byte & 0x1F == self.address;
                self.talking = None;
                if self.addressed {
                    self.drive.talk();
                }
            }
            0x60..=0x6F | 0xE0..=0xFF => {
                let channel = byte & 15;
                if self.listening {
                    if byte >= 0xE0 && self.unsent.is_some_and(|u| u.channel == channel) {
                        self.unsent = None;
                    }
                    self.changed |= self.drive.second(disk, byte);
                } else if self.addressed {
                    self.drive.talk_second(byte);
                    self.talking = Some(channel);
                }
            }
            _ => {}
        }
    }

    /// Answers the lines as they are now. Call it after every instruction of the computer.
    pub fn run(&mut self, disk: &mut D64, bus: Lines) {
        if bus.atn != self.atn {
            self.atn = bus.atn;
            self.out = Lines::RELEASED;
            self.phase = if !bus.atn || self.listening {
                Phase::Ready
            } else if self.talking.is_some() {
                Phase::Waiting
            } else {
                Phase::Idle
            };
            self.out.ndac = self.phase != Phase::Ready;
            // `bus` still holds what this device drove a moment ago
            return;
        }
        match self.phase {
            Phase::Idle => {}
            Phase::Ready if !bus.dav => {
                let byte = !bus.data;
                if !self.atn {
                    self.command(disk, byte);
                } else {
                    self.drive.receive(byte);
                }
                self.phase = Phase::Taken;
                (self.out.nrfd, self.out.ndac) = (false, true);
            }
            Phase::Taken if !bus.dav => {}
            Phase::Ready | Phase::Taken => {
                self.phase = Phase::Ready;
                (self.out.nrfd, self.out.ndac) = (true, false);
            }
            Phase::Waiting if bus.nrfd && !bus.ndac => {
                let channel = self.talking.unwrap_or(0);
                let next = self.unsent.filter(|u| u.channel == channel).or_else(|| {
                    let (byte, status) = self.drive.send();
                    (status & STATUS_TIMEOUT == 0).then_some(Unsent {
                        channel,
                        byte,
                        last: status & STATUS_EOI != 0,
                    })
                });
                match next {
                    Some(byte) => {
                        self.unsent = next;
                        self.out.data = !byte.byte;
                        self.out.eoi = !byte.last;
                        self.out.dav = false;
                        self.phase = Phase::Showing;
                    }
                    // nothing to say: the computer finds out by its own timer
                    None => self.phase = Phase::Idle,
                }
            }
            Phase::Showing if bus.ndac => {
                self.unsent = None;
                self.out = Lines::RELEASED;
                self.phase = Phase::Shown;
            }
            Phase::Shown if !bus.ndac => self.phase = Phase::Waiting,
            Phase::Waiting | Phase::Showing | Phase::Shown => {}
        }
    }
}
