//! The CD-ROM² unit (and the Super System Card's additions): its 64 KB of RAM, the Super System Card's 192 KB, the CD
//! interface registers at `$1800-$180F` of the hardware page and the card's ID locations (facts D1-D9 in
//! `machines/nec/docs/hardware-facts.md`) and the drive behind the interface (`drive`, facts D10-D16).
//!
//! An access to an address of the CD unit's window that no fact covers stops the machine with a report (`stop`), instead
//! of answering with an invented value.

use serde::{Deserialize, Serialize};

pub mod adpcm;
pub mod drive;
use adpcm::Adpcm;
use drive::Drive;

/// The CD unit's RAM: banks `$80-$87` (fact D1).
pub const CD_RAM: usize = 0x1_0000;
/// The Super System Card's RAM: banks `$68-$7F` (fact D1).
pub const SUPER_RAM: usize = 0x3_0000;
pub const CD_RAM_BANKS: std::ops::RangeInclusive<u8> = 0x80..=0x87;
pub const SUPER_RAM_BANKS: std::ops::RangeInclusive<u8> = 0x68..=0x7F;

/// What the Super System Card's ID locations `$18C0-$18C7` read (fact D8, Beetle PCE's values).
const SUPER_ID: [u8; 8] = [0x00, 0xAA, 0x55, 0x03, 0xFF, 0xFF, 0xFF, 0xFF];

/// Which System Card is in the HuCard slot: 1.x and 2.x give the CD unit's RAM only, 3.x (the Super System Card) adds
/// 192 KB and its ID locations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SystemCard {
    One,
    Two,
    Three,
}

impl SystemCard {
    /// Reads the `system_card` option: `1`, `2` or `3`.
    pub fn from_option(s: &str) -> Result<Self, String> {
        match s.trim() {
            "1" => Ok(Self::One),
            "2" => Ok(Self::Two),
            "3" => Ok(Self::Three),
            other => Err(format!(
                "option \"system_card\": \"{other}\" is not 1, 2 or 3"
            )),
        }
    }

    /// The RAM the card adds to the CD unit's: 192 KB for the Super System Card, none for the others.
    #[must_use]
    pub fn extra_ram(self) -> usize {
        if self == Self::Three { SUPER_RAM } else { 0 }
    }
}

#[derive(Serialize, Deserialize)]
pub struct CdUnit {
    card: SystemCard,
    ram: Vec<u8>,
    super_ram: Vec<u8>,
    /// `$1802`: the interrupt mask (bits 2-6, fact D3) and the ACK signal (bit 7, fact D4).
    irq_mask: u8,
    /// `$1803` bits 2-6: the interrupt sources that are up (fact D3).
    irq_flags: u8,
    /// `$1801` as last written: the byte the PC Engine drives on the SCSI data bus.
    data_out: u8,
    /// `$1800` as last written: the SCSI control signals out.
    scsi_ctl: u8,
    /// `$180B`: bits 0-1 send the drive's records into the ADPCM RAM (fact D6).
    adpcm_dma: u8,
    /// `$180F`: the fade (slice 4).
    fade: u8,
    adpcm: Adpcm,
    drive: Drive,
    /// The disc in the drive (not saved; a state is loaded onto a machine that already has its disc).
    #[serde(skip)]
    disc: Option<disc::Disc>,
    /// Why the machine stopped: an access no fact covers.
    #[serde(skip)]
    pub stop: Option<String>,
    /// A debugging log of the accesses to `$1800-$1808` (the probe's `RC_CDLOG`), when switched on.
    #[serde(skip)]
    pub log: Option<Vec<String>>,
}

impl CdUnit {
    #[must_use]
    pub fn new(disc: disc::Disc, card: SystemCard) -> Self {
        Self {
            card,
            ram: vec![0; CD_RAM],
            super_ram: vec![0; card.extra_ram()],
            irq_mask: 0,
            irq_flags: 0,
            data_out: 0,
            scsi_ctl: 0,
            adpcm_dma: 0,
            fade: 0,
            adpcm: Adpcm::new(),
            drive: Drive::new(),
            disc: Some(disc),
            stop: None,
            log: None,
        }
    }

    #[must_use]
    pub fn card(&self) -> SystemCard {
        self.card
    }

    /// The 8 KB of RAM a bank holds, if the CD unit or the Super System Card puts RAM there (fact D1).
    pub fn ram(&mut self, bank: u8) -> Option<&mut [u8]> {
        if CD_RAM_BANKS.contains(&bank) {
            let i = usize::from(bank - 0x80) * 0x2000;
            Some(&mut self.ram[i..i + 0x2000])
        } else if SUPER_RAM_BANKS.contains(&bank) && !self.super_ram.is_empty() {
            let i = usize::from(bank - 0x68) * 0x2000;
            Some(&mut self.super_ram[i..i + 0x2000])
        } else {
            None
        }
    }

    /// The CD unit's interrupt (IRQ2, fact D3): a source that is up and enabled.
    #[must_use]
    pub fn irq(&self) -> bool {
        self.flags() & self.irq_mask & 0x7C != 0
    }

    /// The interrupt sources that are up: the unit's, the drive's and the ADPCM block's (fact D3).
    fn flags(&self) -> u8 {
        self.irq_flags | self.drive.irq_bits() | self.adpcm.irq_bits()
    }

    /// Brings the unit up to date by `master` clocks.
    pub fn run(&mut self, master: u32) {
        self.drive.run(master, self.disc.as_mut());
        self.adpcm.run(master);
        // the transfer into the ADPCM RAM takes each record byte as it comes (fact D6; its own timing is not modelled)
        if self.adpcm_dma & 0x03 != 0 {
            while self.drive.phase() == drive::Phase::DataIn && self.drive.requesting() {
                let v = self.drive.data();
                self.drive.ack(0, self.disc.as_mut());
                self.drive.release();
                self.adpcm.dma_byte(v);
            }
        }
    }

    /// The ADPCM block (for the debugger and tests).
    #[must_use]
    pub fn adpcm(&self) -> &Adpcm {
        &self.adpcm
    }

    /// The drive (for the debugger and tests).
    #[must_use]
    pub fn drive(&self) -> &Drive {
        &self.drive
    }

    /// The SCSI handshake: ACK up takes or gives the byte, ACK down lets the drive ask for the next (fact D4).
    fn set_ack(&mut self, on: bool) {
        let was = self.irq_mask & 0x80 != 0;
        if on && !was {
            self.drive.ack(self.data_out, self.disc.as_mut());
        } else if !on && was {
            self.drive.release();
        }
    }

    fn unsourced(&mut self, what: &str, offset: u16) -> u8 {
        if self.stop.is_none() {
            self.stop = Some(format!(
                "the CD unit's {what} of ${:04X} has no hardware fact (machines/nec/docs/hardware-facts.md, D rows)",
                0x1800 | (offset & 0x3FF)
            ));
        }
        0xFF
    }

    /// A read of the CD unit's window `$1800-$1BFF` of the hardware page (`offset` within the page).
    pub fn read(&mut self, offset: u16) -> u8 {
        let v = self.read_inner(offset);
        if let Some(log) = &mut self.log
            && offset & 0x3FF <= 8
        {
            log.push(format!(
                "r {:04X} {v:02X} {:?}",
                0x1800 | (offset & 0x3FF),
                self.drive.phase()
            ));
        }
        v
    }

    fn read_inner(&mut self, offset: u16) -> u8 {
        match offset & 0x3FF {
            // the SCSI signals and the data bus (facts D2, D4)
            0x000 => self.drive.bus_status(),
            0x001 => self.drive.data(),
            0x002 => self.irq_mask,
            // bit 1 reads set, except while data comes in (facts D9, D15: at the status phase it varies in the reference with
            // no pattern found)
            0x003 => {
                let bit1 = if self.drive.phase() == drive::Phase::DataIn {
                    0
                } else {
                    0x02
                };
                self.flags() | bit1
            }
            // the CD audio sample, the subcode, the ADPCM registers: nothing plays yet (fact D9)
            0x004..=0x007 | 0x009 => 0,
            0x00B => self.adpcm_dma,
            0x00C..=0x00E => self.adpcm.read((offset & 0x0F) as u8),
            0x00F => self.fade,
            // a data byte with the automatic handshake (fact D2)
            0x008 => {
                let v = self.drive.data();
                self.drive.ack(0, self.disc.as_mut());
                self.drive.release();
                v
            }
            0x00A => self.adpcm.read(0x0A),
            r @ 0x0C0..=0x0C7 => {
                if self.card == SystemCard::Three {
                    SUPER_ID[usize::from(r - 0x0C0)]
                } else {
                    // without the Super System Card nothing answers here (as undecoded addresses read, fact M1)
                    0xFF
                }
            }
            _ => self.unsourced("read", offset),
        }
    }

    /// A write to the CD unit's window `$1800-$1BFF` of the hardware page.
    pub fn write(&mut self, offset: u16, v: u8) {
        self.write_inner(offset, v);
        if let Some(log) = &mut self.log
            && offset & 0x3FF <= 8
        {
            log.push(format!(
                "w {:04X} {v:02X} {:?}",
                0x1800 | (offset & 0x3FF),
                self.drive.phase()
            ));
        }
    }

    fn write_inner(&mut self, offset: u16, v: u8) {
        match offset & 0x3FF {
            // `$81` selects the drive; `$60` aborts the command (fact D2)
            0x000 => {
                self.scsi_ctl = v;
                if v & 0x60 == 0x60 {
                    self.drive.reset();
                } else if v & 0x81 == 0x81 {
                    self.drive.select();
                }
            }
            0x001 => self.data_out = v,
            0x002 => {
                self.set_ack(v & 0x80 != 0);
                self.irq_mask = v;
            }
            // `$1803` locks and `$1807` unlocks the backup RAM: the hardware page's backup unit does that (fact M9)
            0x003 | 0x007 => {}
            // reset (bit 1): the drive and the interface start afresh
            0x004 => {
                if v & 0x02 != 0 {
                    self.irq_flags = 0;
                    self.scsi_ctl = 0;
                    self.drive.reset();
                }
            }
            0x008..=0x00A | 0x00D | 0x00E => self.adpcm.write((offset & 0x0F) as u8, v),
            0x00B => self.adpcm_dma = v,
            0x00F => self.fade = v,
            // the ID locations: a write changes nothing (fact D8)
            0x0C0..=0x0C7 => {}
            _ => {
                self.unsourced("write", offset);
            }
        }
    }

    /// Raises interrupt sources (bits of `$1803`) as a test would need before the drive exists.
    #[cfg(test)]
    pub(crate) fn raise_for_test(&mut self, bits: u8) {
        self.irq_flags |= bits;
    }

    /// A copy of the unit's state for a save state: everything but the disc.
    #[must_use]
    pub fn snapshot(&self) -> Self {
        Self {
            card: self.card,
            ram: self.ram.clone(),
            super_ram: self.super_ram.clone(),
            irq_mask: self.irq_mask,
            irq_flags: self.irq_flags,
            data_out: self.data_out,
            scsi_ctl: self.scsi_ctl,
            adpcm_dma: self.adpcm_dma,
            fade: self.fade,
            adpcm: self.adpcm.clone(),
            drive: self.drive.clone(),
            disc: None,
            stop: None,
            log: None,
        }
    }

    pub fn take_disc(&mut self) -> Option<disc::Disc> {
        self.disc.take()
    }

    pub fn put_disc(&mut self, disc: disc::Disc) {
        self.disc = Some(disc);
    }

    /// The disc in the drive.
    #[must_use]
    pub fn disc(&self) -> Option<&disc::Disc> {
        self.disc.as_ref()
    }
}

/// A small generated disc (an audio track and a data track) for the tests.
#[cfg(test)]
pub(crate) fn test_disc() -> disc::Disc {
    use disc::builder::{self, BuildTrack, Fill};
    use disc::cue::TrackKind;
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pce-cd-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cue = builder::write_disc(
        &dir,
        "t",
        &[
            BuildTrack {
                kind: TrackKind::Audio,
                sectors: 10,
                fill: Fill::Byte(0),
            },
            BuildTrack {
                kind: TrackKind::Mode1Raw,
                sectors: 10,
                fill: Fill::Pattern,
            },
        ],
    )
    .unwrap();
    disc::Disc::open(&cue).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_disc() -> disc::Disc {
        test_disc()
    }

    #[test]
    fn the_cd_ram_banks_hold_what_is_written() {
        let mut cd = CdUnit::new(a_disc(), SystemCard::Two);
        for bank in 0x80..=0x87u8 {
            cd.ram(bank).unwrap()[0x1234] = bank;
        }
        for bank in 0x80..=0x87u8 {
            assert_eq!(cd.ram(bank).unwrap()[0x1234], bank);
        }
        assert!(cd.ram(0x88).is_none() && cd.ram(0x7F).is_none());
    }

    #[test]
    fn the_super_ram_is_there_only_with_card_3() {
        let mut three = CdUnit::new(a_disc(), SystemCard::Three);
        for bank in 0x68..=0x7Fu8 {
            three.ram(bank).unwrap()[5] = bank;
        }
        assert_eq!(three.ram(0x68).unwrap()[5], 0x68);
        assert_eq!(three.ram(0x7F).unwrap()[5], 0x7F);
        assert!(three.ram(0x67).is_none());
        let mut one = CdUnit::new(a_disc(), SystemCard::One);
        assert!(one.ram(0x68).is_none());
    }

    #[test]
    fn the_registers_read_their_reset_values() {
        let mut cd = CdUnit::new(a_disc(), SystemCard::Three);
        let regs: Vec<u8> = [0, 1, 2, 3, 4, 5, 6, 7, 9, 0xB, 0xC, 0xD, 0xE, 0xF]
            .iter()
            .map(|&r| cd.read(0x1800 + r))
            .collect();
        assert_eq!(regs, [0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let ids: Vec<u8> = (0..8).map(|i| cd.read(0x18C0 + i)).collect();
        assert_eq!(ids, [0x00, 0xAA, 0x55, 0x03, 0xFF, 0xFF, 0xFF, 0xFF]);
        let mut two = CdUnit::new(a_disc(), SystemCard::Two);
        assert_eq!(two.read(0x18C1), 0xFF);
        assert!(cd.stop.is_none() && two.stop.is_none());
    }

    #[test]
    fn a_register_without_a_fact_stops_the_machine() {
        let mut cd = CdUnit::new(a_disc(), SystemCard::Three);
        assert_eq!(cd.read(0x1850), 0xFF);
        let report = cd.stop.clone().unwrap();
        assert!(report.contains("$1850"), "{report}");
        cd.write(0x1A00, 1);
        assert_eq!(cd.stop.unwrap(), report, "the first report is kept");
        let mut ok = CdUnit::new(a_disc(), SystemCard::Three);
        ok.write(0x18C0, 0x12);
        assert_eq!(
            ok.read(0x18C1),
            0xAA,
            "writes to the ID locations change nothing"
        );
        assert!(ok.stop.is_none());
    }

    #[test]
    fn an_enabled_interrupt_raises_irq2() {
        let mut cd = CdUnit::new(a_disc(), SystemCard::Three);
        cd.irq_flags = 0x40;
        assert!(!cd.irq());
        cd.write(0x1802, 0x40);
        assert!(cd.irq());
        cd.write(0x1802, 0x80);
        assert!(!cd.irq(), "bit 7 is the ACK signal, not a mask bit");
    }
}
