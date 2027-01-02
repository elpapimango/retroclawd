//! The ZX Interface 1 with up to eight Microdrives.
//!
//! Facts F1-F8, R1-R8 and N1-N9 in `machines/sinclair/docs/disk-interface-facts.md`; most were read from the ROM. The RS232
//! socket and the network have nothing plugged in.

use super::{Expansion, Media};
use crate::save_state::Parts;

pub const ROM_SIZE: usize = 8192;
pub const DRIVES: usize = 8;

/// T-states for one byte under the head (N1).
const BYTE: u32 = 168;
/// A slot of the tape with nothing recorded.
const BLANK: u16 = 0x100;
const PREAMBLE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF];
const SECTORS: usize = 254;
const HEADER: usize = 15;
const RECORD: usize = 528;
const MDR_SECTOR: usize = HEADER + RECORD;
/// What the ROM's FORMAT leaves on the tape for each sector (N2): the header, a gap, the record and its filler, a gap.
const HEADER_GAP: usize = 68;
const RECORD_AREA: usize = 641;
const SECTOR_GAP: usize = 42;
const SECTOR_SLOTS: usize = PREAMBLE.len() + HEADER + HEADER_GAP + RECORD_AREA + SECTOR_GAP;
const LOOP: usize = SECTORS * SECTOR_SLOTS;
/// A preamble counts when it starts this close to the start of a recording: what an old block leaves in front of a new one.
const LEAD_IN: usize = 40;
/// The longest the CPU is held for a byte that does not come. The real one hangs for good (N6).
const LONGEST_WAIT: u32 = 400;

// Port 0xEF.
const PROTECT: u8 = 1;
const SYNC: u8 = 2;
const GAP: u8 = 4;
const COMMS_DATA: u8 = 1;
const COMMS_CLOCK: u8 = 2;
const READ: u8 = 4;
const NO_ERASE: u8 = 8;
/// What the ROM leaves in the port: nothing selected, reading, no erase.
const IDLE: u8 = 0xEE;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Cartridge {
    /// The loop, a byte a slot.
    tape: Vec<u16>,
    /// The slot under the head and the T-states spent in it.
    slot: usize,
    into: u32,
    protected: bool,
    modified: bool,
}

impl Cartridge {
    fn from_mdr(mdr: &[u8]) -> Result<Self, String> {
        let sectors = mdr.len() / MDR_SECTOR;
        if sectors > SECTORS || mdr.len() - sectors * MDR_SECTOR > 1 {
            return Err(format!(
                "a .mdr file is up to {SECTORS} sectors of {MDR_SECTOR} bytes and a write-protect byte, not {} bytes",
                mdr.len()
            ));
        }
        let mut tape = Vec::with_capacity(LOOP);
        for sector in mdr.as_chunks::<MDR_SECTOR>().0 {
            let start = tape.len();
            // A sector of zeros was never formatted.
            if sector.iter().any(|&b| b != 0) {
                tape.extend(
                    PREAMBLE
                        .iter()
                        .chain(&sector[..HEADER])
                        .map(|&b| u16::from(b)),
                );
                tape.resize(tape.len() + HEADER_GAP, BLANK);
                tape.extend(
                    PREAMBLE
                        .iter()
                        .chain(&sector[HEADER..])
                        .map(|&b| u16::from(b)),
                );
            }
            tape.resize(start + SECTOR_SLOTS, BLANK);
        }
        tape.resize(LOOP, BLANK);
        Ok(Self {
            tape,
            slot: 0,
            into: 0,
            protected: mdr.len() % MDR_SECTOR == 1 && mdr[mdr.len() - 1] != 0,
            modified: false,
        })
    }

    /// The sectors found on the tape: a header block and the record block behind it.
    fn to_mdr(&self) -> Vec<u8> {
        let mut mdr = Vec::with_capacity(SECTORS * MDR_SECTOR + 1);
        let mut header: Option<Vec<u8>> = None;
        // From a header on, so that no sector is cut in two by the end of the vector.
        let first = (0..LOOP)
            .find(|&i| self.data_starts(i) && self.at(i) & 1 == 1)
            .unwrap_or(0);
        for i in first..first + LOOP {
            if !self.data_starts(i) {
                continue;
            }
            let block = |len: usize| -> Vec<u8> {
                (i..i + len)
                    .map(|j| u8::try_from(self.at(j)).unwrap_or(0))
                    .collect()
            };
            if self.at(i) & 1 == 1 {
                header = Some(block(HEADER));
            } else if let Some(header) = header.take()
                && mdr.len() < SECTORS * MDR_SECTOR
            {
                mdr.extend(header);
                mdr.extend(block(RECORD));
            }
        }
        mdr.push(u8::from(self.protected));
        mdr
    }

    fn at(&self, slot: usize) -> u16 {
        self.tape[slot % LOOP]
    }

    /// Whether the byte in `slot` is the first behind a preamble.
    fn data_starts(&self, slot: usize) -> bool {
        let start = slot + LOOP - PREAMBLE.len();
        PREAMBLE
            .iter()
            .enumerate()
            .all(|(i, &b)| self.at(start + i) == u16::from(b))
            && (1..=LEAD_IN).any(|back| self.at(start + LOOP - back) == BLANK)
    }

    /// The recording under the head is synchronised: a preamble went by since the last gap.
    fn synchronised(&self) -> bool {
        for back in 0..LEAD_IN {
            if self.at(self.slot + LOOP - back) == BLANK {
                return false;
            }
            if self.data_starts(self.slot + LOOP - back) {
                return true;
            }
        }
        true
    }

    /// The tape moves on; what passes an erasing head is gone.
    fn advance(&mut self, tstates: u32, erase: bool) {
        self.into += tstates;
        while self.into >= BYTE {
            self.into -= BYTE;
            self.slot = (self.slot + 1) % LOOP;
            if erase && !self.protected {
                self.modified |= self.tape[self.slot] != BLANK;
                self.tape[self.slot] = BLANK;
            }
        }
    }
}

pub(crate) struct Interface1 {
    rom: Vec<u8>,
    paged: bool,
    control: u8,
    motors: [bool; DRIVES],
    cartridges: [Option<Cartridge>; DRIVES],
    /// The slot last read from port 0xE7.
    taken: Option<usize>,
    stall: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    paged: bool,
    control: u8,
    motors: [bool; DRIVES],
    taken: Option<usize>,
    /// Slot and T-states of every drive's tape, and the tape itself once it was written to.
    places: Vec<(usize, u32)>,
    written: Vec<Option<Cartridge>>,
}

enum Port {
    Data,
    Control,
    Serial,
}

/// Address lines 3 and 4 choose the port (N5).
fn port_for(port: u16) -> Option<Port> {
    match port & 0x18 {
        0x00 => Some(Port::Data),
        0x08 => Some(Port::Control),
        0x10 => Some(Port::Serial),
        _ => None,
    }
}

impl Interface1 {
    pub(crate) fn new(rom: Vec<u8>) -> Result<Self, String> {
        if rom.len() != ROM_SIZE {
            return Err(format!(
                "the Interface 1 ROM must be {ROM_SIZE} bytes, not {}",
                rom.len()
            ));
        }
        Ok(Self {
            rom,
            paged: false,
            control: IDLE,
            motors: [false; DRIVES],
            cartridges: std::array::from_fn(|_| None),
            taken: None,
            stall: 0,
        })
    }

    fn erasing(&self) -> bool {
        self.control & NO_ERASE == 0
    }

    /// The cartridge that turns: the first drive with its motor on.
    fn turning(&mut self) -> Option<&mut Cartridge> {
        let drive = self.motors.iter().position(|&on| on)?;
        self.cartridges[drive].as_mut()
    }

    /// Holds the CPU until the next slot begins.
    fn hold(&mut self) {
        let erase = self.erasing();
        if let Some(c) = self.turning() {
            let wait = BYTE - c.into;
            c.advance(wait, erase);
            self.stall += wait;
        }
    }

    fn read_data(&mut self) -> u8 {
        let taken = self.taken;
        let Some(c) = self.turning() else {
            return 0xFF;
        };
        let last = (c.slot + LOOP - 1) % LOOP;
        if taken != Some(last) && !c.data_starts(c.slot) && c.at(last) != BLANK {
            // The byte that just went by still waits to be read.
            let value = c.at(last) as u8;
            self.taken = Some(last);
            return value;
        }
        for _ in 0..LONGEST_WAIT {
            self.hold();
            let Some(c) = self.turning() else { break };
            let last = (c.slot + LOOP - 1) % LOOP;
            if c.at(last) != BLANK {
                let value = c.at(last) as u8;
                self.taken = Some(last);
                return value;
            }
        }
        0xFF
    }

    fn read_control(&mut self) -> u8 {
        let mut value = !(PROTECT | 0x08);
        if let Some(c) = self.turning() {
            if !c.protected {
                value |= PROTECT;
            }
            if c.at(c.slot) != BLANK {
                value &= !GAP;
                if c.synchronised() {
                    value &= !SYNC;
                }
            }
        }
        value
    }

    fn write_control(&mut self, value: u8) {
        // A falling clock shifts the select line on to the next drive (R5).
        if self.control & COMMS_CLOCK != 0 && value & COMMS_CLOCK == 0 {
            self.motors.rotate_right(1);
            self.motors[0] = value & COMMS_DATA == 0;
            self.taken = None;
        }
        self.control = value;
    }
}

impl Expansion for Interface1 {
    fn name(&self) -> &'static str {
        "interface1"
    }

    fn reset(&mut self) {
        self.paged = false;
        self.control = IDLE;
        self.motors = [false; DRIVES];
        self.taken = None;
        self.stall = 0;
    }

    /// The instruction at the entry points is still the Spectrum's (N4); the `RET` at 0x0700 is the Interface 1's last.
    fn after_fetch(&mut self, addr: u16) {
        match addr {
            0x0008 | 0x1708 => self.paged = true,
            0x0700 => self.paged = false,
            _ => {}
        }
    }

    fn peek(&self, addr: u16) -> Option<u8> {
        self.paged.then(|| self.rom[usize::from(addr) % ROM_SIZE])
    }

    fn write(&mut self, _addr: u16, _value: u8) -> bool {
        self.paged
    }

    fn io_read(&mut self, port: u16) -> Option<u8> {
        Some(match port_for(port)? {
            Port::Data => self.read_data(),
            Port::Control => self.read_control(),
            // The RS232 line rests high, the network low.
            Port::Serial => 0xFE,
        })
    }

    fn io_write(&mut self, port: u16, value: u8) {
        match port_for(port) {
            Some(Port::Data) if self.control & READ == 0 => {
                self.hold();
                if let Some(c) = self.turning()
                    && !c.protected
                {
                    c.tape[c.slot] = u16::from(value);
                    c.modified = true;
                }
            }
            Some(Port::Control) => self.write_control(value),
            _ => {}
        }
    }

    fn tick(&mut self, tstates: u32) {
        let erase = self.erasing();
        for (cartridge, _) in self
            .cartridges
            .iter_mut()
            .zip(self.motors)
            .filter(|(_, on)| *on)
        {
            if let Some(c) = cartridge {
                c.advance(tstates, erase);
            }
        }
    }

    fn take_stall(&mut self) -> u32 {
        std::mem::take(&mut self.stall)
    }

    fn save(&self, parts: &mut Parts) {
        parts.put(
            self.name(),
            &State {
                paged: self.paged,
                control: self.control,
                motors: self.motors,
                taken: self.taken,
                places: self
                    .cartridges
                    .iter()
                    .map(|c| c.as_ref().map_or((0, 0), |c| (c.slot, c.into)))
                    .collect(),
                written: self
                    .cartridges
                    .iter()
                    .map(|c| c.clone().filter(|c| c.modified))
                    .collect(),
            },
        );
    }

    fn restore(&mut self, parts: &Parts) -> Result<(), String> {
        let Some(state) = parts.get::<State>(self.name())? else {
            self.reset();
            return Ok(());
        };
        let place_fits = |&(slot, into): &(usize, u32)| slot < LOOP && into < BYTE;
        if state.places.len() != DRIVES
            || state.written.len() != DRIVES
            || !state.places.iter().all(place_fits)
            || state.written.iter().flatten().any(|c| c.tape.len() != LOOP)
        {
            return Err("the state holds a Microdrive cartridge of an impossible size".to_string());
        }
        for ((cartridge, written), (slot, into)) in self
            .cartridges
            .iter_mut()
            .zip(state.written)
            .zip(state.places)
        {
            if written.is_some() {
                *cartridge = written;
            }
            if let Some(c) = cartridge {
                (c.slot, c.into) = (slot, into);
            }
        }
        self.paged = state.paged;
        self.control = state.control;
        self.motors = state.motors;
        self.taken = state.taken;
        self.stall = 0;
        Ok(())
    }

    fn chip_dumps(&self) -> Vec<crate::ChipDump> {
        let bits = |on: &dyn Fn(usize) -> bool| -> u64 {
            (0..DRIVES).map(|d| u64::from(on(d)) << d).sum()
        };
        let turning = self.motors.iter().position(|&on| on);
        let tape = turning.and_then(|drive| self.cartridges[drive].as_ref());
        let under = tape.map_or(BLANK, |c| c.at(c.slot));
        vec![(
            "interface1",
            vec![
                ("control", self.control.into()),
                ("paged", self.paged.into()),
                ("motors", bits(&|d| self.motors[d])),
                ("cartridges", bits(&|d| self.cartridges[d].is_some())),
                ("drive", turning.map_or(0, |d| d as u64 + 1)),
                ("tape_position", tape.map_or(0, |c| c.slot as u64)),
                ("gap", (under == BLANK).into()),
                ("byte", if under == BLANK { 0 } else { under.into() }),
                ("protected", tape.is_some_and(|c| c.protected).into()),
                ("tape_changed", tape.is_some_and(|c| c.modified).into()),
            ],
            Vec::new(),
        )]
    }

    #[cfg(feature = "debug")]
    fn logged_port(&self, port: u16) -> Option<u8> {
        port_for(port).map(|_| crate::bus::LOG_INTERFACE1)
    }

    fn media(&mut self) -> Option<&mut dyn Media> {
        Some(self)
    }

    fn media_ref(&self) -> Option<&dyn Media> {
        Some(self)
    }
}

impl Media for Interface1 {
    fn drives(&self) -> usize {
        DRIVES
    }

    fn takes(&self, extension: &str) -> bool {
        extension == "mdr"
    }

    fn insert(&mut self, drive: usize, _extension: &str, bytes: &[u8]) -> Result<(), String> {
        self.cartridges[drive] = Some(Cartridge::from_mdr(bytes)?);
        Ok(())
    }

    fn eject(&mut self, drive: usize) {
        if let Some(c) = self.cartridges.get_mut(drive) {
            *c = None;
        }
    }

    fn image(&self, drive: usize) -> Option<Vec<u8>> {
        Some(self.cartridges.get(drive)?.as_ref()?.to_mdr())
    }

    fn modified(&self, drive: usize) -> bool {
        self.cartridges
            .get(drive)
            .and_then(Option::as_ref)
            .is_some_and(|c| c.modified)
    }

    fn mark_saved(&mut self, drive: usize) {
        if let Some(Some(c)) = self.cartridges.get_mut(drive) {
            c.modified = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mdr() -> Vec<u8> {
        let mut bytes = Vec::new();
        for sector in 0..SECTORS {
            let mut s: Vec<u8> = (0..MDR_SECTOR).map(|i| (i * 7 + sector) as u8).collect();
            s[0] = 1;
            s[HEADER] = 4;
            bytes.extend(s);
        }
        bytes.push(1);
        bytes
    }

    #[test]
    fn a_cartridge_file_survives_the_tape() {
        let file = mdr();
        assert!(Cartridge::from_mdr(&file).unwrap().to_mdr() == file);
        assert!(Cartridge::from_mdr(&file[..100]).is_err());
        assert!(Cartridge::from_mdr(&vec![0; file.len() + MDR_SECTOR]).is_err());
        // An empty file is a blank tape.
        assert_eq!(Cartridge::from_mdr(&[]).unwrap().to_mdr(), [0]);
    }

    /// The ROM's own way to a block (R5-R7): select, wait for the gap, the end of the gap and the sync, then read.
    #[test]
    fn the_second_drive_reads_a_header_at_tape_speed() {
        let mut device = Interface1::new(vec![0; ROM_SIZE]).unwrap();
        device.insert(1, "mdr", &mdr()).unwrap();
        for data in [1, 1, 1, 1, 1, 1, 0, 1] {
            device.io_write(0xEF, 0xEE | data);
            device.io_write(0xEF, 0xEC | data);
        }
        device.io_write(0xEF, 0xEE);
        let mut wait = |mask: u8, value: u8| {
            for _ in 0..100_000 {
                device.tick(40);
                if device.io_read(0xEF).unwrap() & mask == value {
                    return;
                }
            }
            panic!("the tape never gives {value:02x}");
        };
        // Into a record, its gap, the next header.
        for (mask, value) in [
            (GAP, 0),
            (GAP, GAP),
            (GAP, 0),
            (GAP, GAP),
            (GAP, 0),
            (SYNC, 0),
        ] {
            wait(mask, value);
        }
        device.tick(120);
        let mut held = 0;
        let header: Vec<u8> = (0..HEADER)
            .map(|_| {
                let byte = device.io_read(0xE7).unwrap();
                held += device.take_stall();
                device.tick(21);
                byte
            })
            .collect();
        assert_eq!(header, mdr()[MDR_SECTOR..MDR_SECTOR + HEADER]);
        assert!((14 * (BYTE - 21)..15 * BYTE).contains(&held), "{held}");
    }
}
