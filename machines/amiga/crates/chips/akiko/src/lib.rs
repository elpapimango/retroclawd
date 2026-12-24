//! Akiko, the Amiga CD32's own chip at `$B80000` (facts AK1-AK11 in `machines/amiga/docs/hardware-facts.md`): the link to the CD drive
//! (two rings of 256 bytes in chip RAM, one for commands and one for answers), the sector DMA (16 slots of 4 KiB in chip RAM), the
//! subcode buffer, the chunky to planar converter and the I2C port of the save memory.
//!
//! The chip works a scan line at a time (`line`) and gives the CD's sound a sample at a time (`sample`).
#![forbid(unsafe_code)]

mod c2p;
mod drive;
mod eeprom;

pub use disc::Disc;
pub use drive::Drive;
pub use eeprom::SIZE as NVRAM_SIZE;

use c2p::C2p;
use eeprom::Eeprom;
use serde::{Deserialize, Serialize};

/// Interrupt bits of `$04` (requests, read-only) and `$08` (enables) (fact AK2).
pub mod int {
    /// A subcode block has arrived.
    pub const SUBCODE: u32 = 1 << 31;
    /// Read as set at all times.
    pub const READY: u32 = 1 << 30;
    /// The drive has answer bytes that wait.
    pub const WAITING: u32 = 1 << 29;
    /// The answer index has reached the compare value.
    pub const RECEIVED: u32 = 1 << 28;
    /// All command bytes have gone out.
    pub const SENT: u32 = 1 << 27;
    /// A sector has arrived in a slot.
    pub const SECTOR: u32 = 1 << 26;
}

/// Bits of the control register `$24` (fact AK3).
mod control {
    pub const SUBCODE: u32 = 1 << 31;
    pub const SECTORS: u32 = 1 << 26;
}

const ID: u32 = 0xC0CA_CAFE;
/// The slots' size, and where the rings are in their page (fact AK4).
const SLOT: usize = 4096;
const SUBCODE_AT: usize = 0x100;
const SEND_AT: usize = 0x200;

#[derive(Clone, Serialize, Deserialize)]
pub struct Akiko {
    enable: u32,
    control: u32,
    /// Where in chip RAM the slots and the rings are.
    slots: u32,
    rings: u32,
    /// Command bytes taken and queued up to; answer bytes given and wanted up to.
    sent: u8,
    send_to: u8,
    received: u8,
    receive_to: u8,
    /// One bit for every free slot.
    free: u16,
    sector_int: bool,
    subcode_int: bool,
    /// Where the next subcode block goes: 0 or 128.
    subcode_at: u8,
    /// The number of the next sector of this read (0-31).
    number: u8,
    last: u8,
    port: u32,
    c2p: C2p,
    nvram: Eeprom,
    pub drive: Drive,
    /// Colour clocks times sectors a second, towards the drive's next period.
    phase: u64,
    /// The machine's colour clocks a second, and whether the drive always runs at double speed.
    cc_hz: u32,
    always_double: bool,
}

impl Akiko {
    /// `cc_hz` colour clocks to the second; with `always_double` the drive ignores a request for single speed.
    #[must_use]
    pub fn new(cc_hz: u32, always_double: bool) -> Self {
        Self {
            enable: 0,
            control: 0,
            slots: 0,
            rings: 0,
            sent: 0,
            send_to: 0,
            received: 0,
            receive_to: 0,
            free: 0,
            sector_int: false,
            subcode_int: false,
            subcode_at: 0,
            number: 0,
            last: 0,
            port: 0,
            c2p: C2p::default(),
            nvram: Eeprom::default(),
            drive: Drive::default(),
            phase: 0,
            cc_hz,
            always_double,
        }
    }

    /// Back to power-on, the disc and the save memory kept.
    pub fn power_cycle(&mut self) {
        let mut fresh = Self::new(self.cc_hz, self.always_double);
        std::mem::swap(&mut fresh.nvram, &mut self.nvram);
        std::mem::swap(&mut fresh.drive, &mut self.drive);
        fresh.drive.power_cycle();
        *self = fresh;
    }

    #[must_use]
    pub fn requests(&self) -> u32 {
        let bit = |on: bool, b: u32| if on { b } else { 0 };
        int::READY
            | bit(self.subcode_int, int::SUBCODE)
            | bit(self.drive.has_out(), int::WAITING)
            | bit(self.received == self.receive_to, int::RECEIVED)
            | bit(self.sent == self.send_to, int::SENT)
            | bit(self.sector_int, int::SECTOR)
    }

    /// The chip asks for a level 2 interrupt.
    #[must_use]
    pub fn irq(&self) -> bool {
        self.requests() & self.enable != 0
    }

    /// The longword at `offset & $3C` with no side effects.
    #[must_use]
    pub fn peek(&self, offset: u32) -> u32 {
        match offset & 0x3C {
            0x00 => ID,
            0x04 => self.requests(),
            0x08 | 0x0C => self.enable,
            // the two addresses cannot be read back: the four longwords all show the indexes
            0x10..=0x1C => u32::from_be_bytes([self.subcode_at, self.sent, self.received, 0]),
            0x20 => u32::from(self.free) << 16,
            0x24 => self.control,
            0x28 => u32::from(self.last),
            0x30 => self.port & !0x4000_0000 | u32::from(self.nvram.sda(self.sda())) << 30,
            0x38 => self.c2p.peek(),
            _ => 0,
        }
    }

    /// A read of the bytes `mask` covers; only the converter notices.
    pub fn read(&mut self, offset: u32, mask: u32) -> u32 {
        if offset & 0x3C == 0x38 {
            return self.c2p.read(mask);
        }
        self.peek(offset)
    }

    /// A write of the bytes `mask` covers (`value` in place in the longword).
    pub fn write(&mut self, offset: u32, value: u32, mask: u32) {
        let put = |old: u32| old & !mask | value & mask;
        let byte = |shift: u32| (mask >> shift & 0xFF != 0).then_some((value >> shift) as u8);
        match offset & 0x3C {
            0x08 => self.enable = put(self.enable),
            0x10 => self.slots = put(self.slots) & 0x00FF_0000,
            0x14 => self.rings = put(self.rings) & 0x00FF_FC00,
            0x18 if byte(24).is_some() => self.subcode_int = false,
            0x1C => {
                if let Some(v) = byte(16) {
                    self.send_to = v;
                }
                if let Some(v) = byte(0) {
                    self.receive_to = v;
                }
            }
            0x20 if mask >> 16 != 0 => {
                self.free |= ((value & mask) >> 16) as u16;
                self.sector_int = false;
            }
            0x24 => self.control = put(self.control),
            0x30 => {
                self.port = put(self.port);
                let (scl, sda) = (self.port & 0x8000_8000 != 0x8000, self.sda());
                self.nvram.lines(scl, sda);
            }
            0x38 => self.c2p.write(value, mask),
            _ => {}
        }
    }

    /// The level the port leaves the data line at: low when it is an output (bit 14) of a 0 (bit 30).
    fn sda(&self) -> bool {
        self.port & 0x4000_4000 != 0x4000
    }

    /// One scan line of `cc` colour clocks: the link's bytes, and what the drive has for this time. `ram` is the chip RAM.
    pub fn line(&mut self, cc: u32, ram: &mut [u8]) {
        self.drive.line();
        self.link(ram);
        let rate = if self.always_double {
            150
        } else {
            self.drive.rate()
        };
        self.phase += u64::from(cc) * u64::from(rate);
        while self.phase >= u64::from(self.cc_hz) {
            self.phase -= u64::from(self.cc_hz);
            self.period(ram);
        }
        if let Some(lba) = self.drive.take_started() {
            self.subcode(lba, ram);
        }
    }

    /// Answers go out before the next command is taken (fact AK5).
    fn link(&mut self, ram: &mut [u8]) {
        if self.drive.has_out() {
            while self.received != self.receive_to {
                let Some(b) = self.drive.take_out() else {
                    break;
                };
                put(ram, self.rings as usize + usize::from(self.received), b);
                self.last = b;
                self.received = self.received.wrapping_add(1);
            }
            return;
        }
        while self.sent != self.send_to {
            let at = self.rings as usize + SEND_AT + usize::from(self.sent);
            let b = ram[at & (ram.len() - 1)];
            self.sent = self.sent.wrapping_add(1);
            if self.drive.receive(b) {
                // a read's sectors are numbered from 0
                if self.drive.take_read_started() {
                    self.number = 0;
                }
                break;
            }
        }
    }

    fn period(&mut self, ram: &mut [u8]) {
        let room = self.free != 0 && self.control & control::SECTORS != 0;
        let mut sector = [0u8; disc::RAW_SECTOR];
        if !self.drive.period(room, &mut sector) {
            return;
        }
        // the highest free slot; the sync field's first longword becomes the running number (fact AK7)
        let slot = 15 - self.free.leading_zeros() as usize;
        self.free &= !(1 << slot);
        sector[..4].copy_from_slice(&u32::from(self.number).to_be_bytes());
        self.number = (self.number + 1) & 31;
        let base = self.slots as usize + slot * SLOT;
        for (i, b) in sector.iter().enumerate() {
            put(ram, base + i, *b);
        }
        self.sector_int = true;
    }

    /// The 96 subcode bytes of an audio sector, a byte with bits P to W for each frame, and an end mark (fact AK10).
    fn subcode(&mut self, lba: u32, ram: &mut [u8]) {
        if self.control & control::SUBCODE == 0 {
            return;
        }
        let q = self.drive.q(lba);
        let base = self.rings as usize + SUBCODE_AT + usize::from(self.subcode_at);
        for i in 0..96 {
            let bit = q[i / 8] >> (7 - i % 8) & 1;
            put(ram, base + i, bit << 6);
        }
        for (i, b) in [0xFF, 0xFF, 0, 0].into_iter().enumerate() {
            put(ram, base + 96 + i, b);
        }
        self.subcode_at ^= 0x80;
        self.subcode_int = true;
    }

    /// The save memory (1024 bytes).
    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        self.nvram.contents()
    }

    /// # Errors
    /// The file is not 1024 bytes.
    pub fn load_nvram(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.nvram.load(bytes)
    }

    #[must_use]
    pub fn nvram_changed(&self) -> bool {
        self.nvram.dirty()
    }

    pub fn mark_nvram_saved(&mut self) {
        self.nvram.mark_saved();
    }

    /// The registers by name, for the debugger.
    #[must_use]
    pub fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("intreq", self.requests().into()),
            ("intena", self.enable.into()),
            ("control", self.control.into()),
            ("slots", self.slots.into()),
            ("rings", self.rings.into()),
            ("sent", self.sent.into()),
            ("send_to", self.send_to.into()),
            ("received", self.received.into()),
            ("receive_to", self.receive_to.into()),
            ("free_slots", self.free.into()),
        ]
    }

    /// A copy to put in a save state.
    #[must_use]
    pub fn snapshot(&self) -> Self {
        let mut s = self.clone();
        s.drive.tag_state();
        s
    }

    /// Checks a chip read from a state against this one and gives it this one's disc.
    ///
    /// # Errors
    /// The state was made with another disc or another set-up, or is damaged.
    pub fn accept(&self, mut s: Self) -> Result<Self, String> {
        s.nvram.validate()?;
        s.drive.adopt(&self.drive)?;
        if s.subcode_at & 0x7F != 0 || s.number > 31 || s.slots & !0x00FF_0000 != 0 {
            return Err("the CD chip's state is damaged".into());
        }
        if s.rings & !0x00FF_FC00 != 0 || s.phase >= 2 * u64::from(self.cc_hz) {
            return Err("the CD chip's state is damaged".into());
        }
        s.cc_hz = self.cc_hz;
        s.always_double = self.always_double;
        Ok(s)
    }
}

/// Chip RAM as the DMA sees it: it repeats through the address space.
fn put(ram: &mut [u8], at: usize, v: u8) {
    let n = ram.len();
    ram[at & (n - 1)] = v;
}

#[cfg(test)]
mod tests {
    use super::*;
    use disc::builder::{BuildTrack, Fill, write_disc};
    use disc::cue::TrackKind;

    const RINGS: usize = 0x1_0000;
    const SLOTS: usize = 0x2_0000;
    const CC_HZ: u32 = 3_546_895;

    struct Rig {
        chip: Akiko,
        ram: Vec<u8>,
        seq: u8,
    }

    impl Rig {
        fn new(name: &str, tracks: &[(TrackKind, u32)]) -> Self {
            let mut chip = Akiko::new(CC_HZ, false);
            chip.write(0x10, SLOTS as u32, !0);
            chip.write(0x14, RINGS as u32, !0);
            chip.write(0x24, 0x7D00_0000, !0);
            if !tracks.is_empty() {
                chip.drive.set_disc(Some(test_disc(name, tracks)));
            }
            let mut rig = Self {
                chip,
                ram: vec![0; 2 << 20],
                seq: 0,
            };
            assert_eq!(rig.answers(), [], "the drive waits for the first command");
            // the front panel's light: no answer of its own, but the drive now says whether it has a disc
            let door = rig.command(&[5, 0]);
            let disc = u8::from(!tracks.is_empty());
            assert_eq!(door, [0x0A, disc, 0xF5 - disc]);
            rig.seq = 0;
            rig
        }

        /// Everything the drive says until it is quiet for `lines` lines.
        fn answers(&mut self) -> Vec<u8> {
            self.run(3)
        }

        fn run(&mut self, lines: u32) -> Vec<u8> {
            let from = self.chip.received;
            self.chip.write(0x1C, u32::from(from.wrapping_sub(1)), 0xFF);
            for _ in 0..lines {
                self.chip.line(227, &mut self.ram);
            }
            let n = self.chip.received.wrapping_sub(from);
            (0..n)
                .map(|i| self.ram[RINGS + usize::from(from.wrapping_add(i))])
                .collect()
        }

        fn command(&mut self, hex: &[u8]) -> Vec<u8> {
            self.seq = self.seq % 15 + 1;
            let mut c = hex.to_vec();
            c[0] |= self.seq << 4;
            c.push(0xFF - c.iter().fold(0u8, |s, b| s.wrapping_add(*b)));
            let mut at = self.chip.sent;
            for b in &c {
                self.ram[RINGS + SEND_AT + usize::from(at)] = *b;
                at = at.wrapping_add(1);
            }
            self.chip.write(0x1C, u32::from(at) << 16, 0xFF_0000);
            self.answers()
        }
    }

    fn test_disc(name: &str, tracks: &[(TrackKind, u32)]) -> Disc {
        let dir = std::env::temp_dir().join(format!("akiko-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t: Vec<BuildTrack> = tracks
            .iter()
            .map(|(kind, sectors)| BuildTrack {
                kind: *kind,
                sectors: *sectors,
                fill: Fill::Pattern,
            })
            .collect();
        Disc::open(&write_disc(&dir, name, &t).unwrap()).unwrap()
    }

    const DATA: (TrackKind, u32) = (TrackKind::Mode1Raw, 60);
    const AUDIO: (TrackKind, u32) = (TrackKind::Audio, 20);

    #[test]
    fn the_info_reply_is_the_one_seen_in_the_reference() {
        let mut r = Rig::new("info", &[DATA]);
        r.seq = 1;
        let mut want = vec![0x27, 0x01];
        want.extend(b"CHINON  O-658-2 24");
        want.push(0xD4);
        assert_eq!(r.command(&[7]), want);
        assert_eq!(r.answers(), [0x0A, 0x01, 0xF4], "the second door report");
        assert_eq!(r.command(&[7]).len(), 21);
        assert_eq!(r.answers(), [], "and no third");
    }

    #[test]
    fn an_empty_drive_says_so() {
        let mut r = Rig::new("none", &[]);
        r.seq = 3;
        assert_eq!(
            r.command(&[4, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0]),
            [0x44, 0x01, 0xBA]
        );
        assert_eq!(r.command(&[3]), [0x53, 0xF9, 0xB3]);
        r.chip.drive.set_disc(Some(test_disc("late", &[AUDIO])));
        assert_eq!(r.answers(), [0x0A, 0x01, 0xF4]);
    }

    #[test]
    fn the_answer_stops_at_the_compare_index_and_holds_the_next_command_back() {
        let mut r = Rig::new("compare", &[DATA]);
        let at = r.chip.received;
        r.chip
            .write(0x1C, u32::from(at.wrapping_add(1)), 0x0000_00FF);
        r.ram[RINGS + SEND_AT + usize::from(r.chip.sent)..][..4]
            .copy_from_slice(&[0x12, 0xED, 0x23, 0xDC]);
        let to = r.chip.sent.wrapping_add(4);
        r.chip.write(0x1C, u32::from(to) << 16, 0xFF_0000);
        for _ in 0..10 {
            r.chip.line(227, &mut r.ram);
        }
        assert_eq!(r.chip.received, at.wrapping_add(1), "one byte came");
        assert_eq!(r.chip.sent, to.wrapping_sub(2), "the second command waits");
        assert_eq!(r.chip.requests(), 0x7000_0000);
        assert!(!r.chip.irq());
        r.chip.write(0x08, int::RECEIVED, !0);
        assert!(r.chip.irq());
        assert_eq!(r.run(4), [0x01, 0xEC, 0x23, 0x01, 0xDB]);
        assert_eq!(r.chip.requests() & int::SENT, int::SENT);
    }

    #[test]
    fn the_lead_in_lists_the_tracks_three_times_each() {
        let mut r = Rig::new("toc", &[DATA, AUDIO, AUDIO]);
        let head = r.command(&[4, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0]);
        assert_eq!(head, [0x14, 0x00, 0xEB]);
        let mut all = Vec::new();
        while all.len() < 19 * 16 {
            all.extend(r.run(10));
        }
        let point = |n: usize| {
            let p = &all[n * 16..n * 16 + 16];
            assert_eq!(p.iter().fold(0u8, |s, b| s.wrapping_add(*b)), 0xFF);
            (p[3], p[5], [p[6], p[7], p[8]], [p[10], p[11], p[12]])
        };
        assert_eq!(point(0), (0x01, 0xA0, [0x99, 0x24, 0x00], [0x01, 0, 0]));
        assert_eq!(point(3), (0x41, 0x01, [0x99, 0x24, 0x03], [0, 0x02, 0]));
        assert_eq!(point(8), (0x01, 0x02, [0x99, 0x24, 0x08], [0, 0x02, 0x60]));
        assert_eq!(point(12), (0x01, 0xA1, [0x99, 0x24, 0x12], [0x03, 0, 0]));
        assert_eq!(point(15), (0x01, 0xA2, [0x99, 0x24, 0x15], [0, 0x03, 0x25]));
        assert_eq!(point(18).1, 0xA0, "and again");
    }

    #[test]
    fn sectors_fill_the_highest_free_slot_and_wait_when_there_is_none() {
        let mut r = Rig::new("data", &[DATA]);
        r.chip.write(0x20, 0x0006_0000, 0xFFFF_0000);
        // sectors 10 onwards, at double speed
        assert_eq!(
            r.command(&[4, 0, 2, 0x10, 0, 2, 0x20, 0x80, 0x40, 4, 0, 0]),
            [0x14, 0x02, 0xE9]
        );
        r.run(500);
        assert_eq!(r.chip.peek(0x20), 0, "two slots, two sectors");
        assert_ne!(r.chip.requests() & int::SECTOR, 0);
        for (slot, number) in [(2usize, 0u8), (1, 1)] {
            let s = &r.ram[SLOTS + slot * SLOT..][..SLOT];
            assert_eq!(
                &s[..12],
                [0, 0, 0, number, 255, 255, 255, 255, 255, 255, 255, 0]
            );
            // byte 1 of a sector's data shows which one it is (`Fill::Pattern`)
            assert_eq!(s[17], (number + 10) * 7 + 1);
        }
        // nothing was lost while there was no room; a write of 0 only acknowledges
        r.chip.write(0x20, 0, 0xFFFF_0000);
        assert_eq!(r.chip.requests() & int::SECTOR, 0);
        r.chip.write(0x20, 0x8000_0000, 0xFFFF_0000);
        r.run(110);
        assert_eq!(r.ram[SLOTS + 15 * SLOT + 17], 12 * 7 + 1);
        assert_eq!(r.command(&[2]), [0x22, 0x01, 0xDC]);
    }

    #[test]
    fn the_speed_flag_sets_the_rate_of_the_sectors() {
        for (flag, always, want) in [
            (0u8, false, 7..=8),
            (0x40, false, 15..=16),
            (0, true, 15..=16),
        ] {
            let mut r = Rig::new("rate", &[DATA]);
            r.chip.always_double = always;
            r.chip.write(0x20, 0xFFFF_0000, 0xFFFF_0000);
            r.command(&[4, 0, 2, 0, 0, 2, 0x50, 0x80, flag, 4, 0, 0]);
            // a tenth of a second is 1562 lines
            r.run(1562);
            let n = 16 - (r.chip.peek(0x20) >> 16).count_ones();
            assert!(want.contains(&n), "flag {flag:02X}: {n} sectors");
        }
    }

    #[test]
    fn a_track_plays_to_its_end_with_subcode_and_position() {
        let mut r = Rig::new("audio", &[DATA, AUDIO]);
        r.chip.write(0x24, 0xF900_0000, !0);
        // track 2 starts at sector 60, 00:02:60; play three sectors
        assert_eq!(
            r.command(&[4, 0, 2, 0x60, 0, 2, 0x63, 0, 0, 4, 0, 0]),
            [0x14, 0x42, 0xA9, 0x04, 0x0B, 0xF0]
        );
        // the pattern of a track's first sector: byte i is i
        let b = |i: u8| i;
        assert_eq!(
            r.chip.drive.sample(),
            (
                i16::from_le_bytes([b(0), b(1)]),
                i16::from_le_bytes([b(2), b(3)])
            )
        );
        r.run(1);
        assert_eq!(r.chip.requests() & int::SUBCODE, int::SUBCODE);
        let q: Vec<u8> = (0..12)
            .map(|n| {
                (0..8).fold(0, |v, i| {
                    v << 1 | r.ram[RINGS + SUBCODE_AT + n * 8 + i] >> 6 & 1
                })
            })
            .collect();
        assert_eq!(q, [0x01, 0x02, 0x01, 0, 0, 0, 0, 0, 2, 0x60, 0, 0]);
        r.chip.write(0x18, 0, 0xFF00_0000);
        assert_eq!(r.chip.requests() & int::SUBCODE, 0);
        for _ in 0..588 {
            r.chip.drive.sample();
        }
        let a = r.command(&[6]);
        assert_eq!(a[3..13], [0x01, 0x02, 0x01, 0, 0, 0x01, 0, 0, 0x02, 0x61]);
        assert_eq!(r.command(&[2]), [0x32, 0x09, 0xC4]);
        assert_eq!(r.chip.drive.sample(), (0, 0), "paused");
        assert_eq!(r.command(&[3]), [0x43, 0x09, 0xB3]);
        for _ in 0..3 * 588 {
            r.chip.drive.sample();
        }
        assert_eq!(r.answers(), [0x04, 0x01, 0xFA], "the end is reported");
    }

    #[test]
    fn a_state_goes_on_where_it_was_and_only_fits_the_same_disc() {
        let mut r = Rig::new("state", &[DATA, AUDIO]);
        r.command(&[4, 0, 2, 0x60, 0, 2, 0x79, 0, 0, 4, 0, 0]);
        for _ in 0..700 {
            r.chip.drive.sample();
        }
        let saved = r.chip.snapshot();
        let ahead: Vec<_> = (0..600).map(|_| r.chip.drive.sample()).collect();
        let mut back = r.chip.accept(saved.clone()).unwrap();
        let again: Vec<_> = (0..600).map(|_| back.drive.sample()).collect();
        assert_eq!(ahead, again);
        assert!(ahead.iter().any(|s| *s != (0, 0)));
        let other = Rig::new("other", &[DATA]);
        assert!(
            other
                .chip
                .accept(saved)
                .err()
                .unwrap()
                .contains("another disc")
        );
    }

    #[test]
    fn the_save_memory_answers_on_the_port_the_rom_uses() {
        let mut a = Akiko::new(CC_HZ, false);
        a.load_nvram(&[0; NVRAM_SIZE]).unwrap();
        // both lines outputs and high; a start; the device address
        let set = |a: &mut Akiko, scl: u32, sda: u32, dir: u32| {
            a.write(0x30, scl << 31 | sda << 30 | 0x8000 | dir << 14, !0);
        };
        set(&mut a, 1, 1, 1);
        set(&mut a, 1, 0, 1);
        for i in (0..8).rev() {
            let b = 0xA0 >> i & 1;
            set(&mut a, 0, b, 1);
            set(&mut a, 1, b, 1);
        }
        set(&mut a, 0, 0, 0);
        set(&mut a, 1, 0, 0);
        assert_eq!(a.read(0x30, !0) & 0x4000_0000, 0, "acknowledged");
        assert!(a.load_nvram(&[0; 10]).unwrap_err().contains("1024 bytes"));
    }
}
