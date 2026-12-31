//! The CD-ROM² unit (and the Super System Card's additions): its 64 KB of RAM, the Super System Card's 192 KB, the CD
//! interface registers at `$1800-$180F` of the hardware page and the card's ID locations (facts D1-D9 in
//! `machines/nec/docs/hardware-facts.md`) and the drive behind the interface (`drive`, facts D10-D16).
//!
//! The window `$1800-$1BFF` is decoded as the reference shows it (fact D21): the registers repeat wherever address bits
//! 4, 6 and 8 are clear, the ID locations wherever bits 6 and 7 are set, and the rest reads 0 (`$FF` in the ID rows of
//! `$1A00-$1BFF`). `stop` stays for an access a later fact may leave uncovered; none is left now.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

pub mod adpcm;
mod arcade;
pub mod drive;
use adpcm::Adpcm;
use arcade::ArcadeCard;
use drive::Drive;

/// The CD unit's RAM: banks `$80-$87` (fact D1).
pub const CD_RAM: usize = 0x1_0000;
/// The Super System Card's RAM: banks `$68-$7F` (fact D1).
pub const SUPER_RAM: usize = 0x3_0000;
pub const CD_RAM_BANKS: std::ops::RangeInclusive<u8> = 0x80..=0x87;
pub const SUPER_RAM_BANKS: std::ops::RangeInclusive<u8> = 0x68..=0x7F;

/// The fade-outs: 2.5 s and 6 s of master clocks (fact D18).
const FADE_SHORT: u32 = 21_477_272 * 5 / 2;
const FADE_LONG: u32 = 21_477_272 * 6;

/// The gain of the CD audio in the mix: full scale 32768 to the output (calibrated against the reference, fact D18).
const CD_GAIN: f32 = 0.5 / 32768.0;

/// Where an address of the CD window lands (fact D21).
enum Window {
    Register(u8),
    Id(usize),
    Open(u8),
}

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

#[derive(Clone, Serialize, Deserialize)]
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
    /// `$180F`: the fade (fact D18).
    fade: u8,
    /// The CD audio's fade-out: master clocks left of it and its whole length (fact D18); `None` at full level.
    cd_fade: Option<(u32, u32)>,
    /// The ADPCM's fade-out, the same way.
    adpcm_fade: Option<(u32, u32)>,
    adpcm: Adpcm,
    /// The sector the CD audio plays, read once (its number and its 2352 bytes).
    #[serde(skip)]
    audio_sector: Option<(u32, Vec<u8>)>,
    /// The CD audio's stereo samples since the last `drain_audio`, interleaved left and right.
    #[serde(skip)]
    audio_out: Vec<f32>,
    drive: Drive,
    /// `$1804` as last written.
    #[serde(skip)]
    reset_reg: u8,
    /// `$1803` bit 1 at its next read: the channel `$1805/$1806` give (fact D26).
    #[serde(skip)]
    right: bool,
    /// The CD audio's level left and right when `$1805` or `$1806` was last written, and now.
    #[serde(skip)]
    level_latch: [u16; 2],
    #[serde(skip)]
    level_now: [u16; 2],
    #[serde(skip)]
    arcade: Option<Box<ArcadeCard>>,
    /// The disc in the drive (not saved; a state is loaded onto a machine that already has its disc).
    #[serde(skip)]
    disc: Option<SharedDisc>,
    /// The disc's identity for save states (`identity`), kept with the disc.
    #[serde(skip)]
    disc_id: Option<u64>,
    /// Why the machine stopped: an access no fact covers.
    #[serde(skip)]
    pub stop: Option<String>,
    /// A debugging log of the accesses to `$1800-$1808` (the probe's `RC_CDLOG`), when switched on.
    #[serde(skip)]
    pub log: Option<Vec<String>>,
    /// Debugging: the ADPCM output alone, one value a sample, when switched on (the probe's `ADPCMOUT`).
    #[serde(skip)]
    pub adpcm_tap: Option<Vec<f32>>,
}

impl CdUnit {
    #[must_use]
    pub fn new(mut disc: disc::Disc, card: SystemCard) -> Self {
        let disc_id = Some(identity(&mut disc));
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
            cd_fade: None,
            adpcm_fade: None,
            adpcm: Adpcm::new(),
            audio_sector: None,
            audio_out: Vec::new(),
            drive: Drive::new(),
            reset_reg: 0,
            right: false,
            level_latch: [0; 2],
            level_now: [0; 2],
            arcade: None,
            disc: Some(Arc::new(Mutex::new(disc))),
            disc_id,
            stop: None,
            log: None,
            adpcm_tap: None,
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
        self.drive.run(master, lock(&self.disc).as_deref_mut());
        let samples = self.drive.take_samples();
        let samples_len = samples.len();
        let n = samples.len().max(1) as u64;
        for (k, s) in samples.into_iter().enumerate() {
            let (l, r) = s.map_or((0.0, 0.0), |(lba, i)| self.cd_sample(lba, i));
            // the fade's level at this sample (linear, fact D18)
            let level = self.cd_fade.map_or(1.0, |(left, whole)| {
                let at = u64::from(left).saturating_sub(u64::from(master) * k as u64 / n);
                at as f32 / whole as f32
            });
            self.audio_out.push(l * level);
            self.audio_out.push(r * level);
            self.level_now = [l, r].map(|v| (v.abs() * level / CD_GAIN) as u16);
        }
        if let Some((left, whole)) = self.cd_fade {
            self.cd_fade = Some((left.saturating_sub(master), whole));
        }
        // the ADPCM output, with its own fade (fact D18), into the same samples
        self.adpcm.run(master);
        let adpcm = self.adpcm.drain();
        let level = self
            .adpcm_fade
            .map_or(1.0, |(left, whole)| left as f32 / whole as f32);
        let start = self.audio_out.len() - 2 * samples_len;
        if let Some(tap) = &mut self.adpcm_tap {
            tap.extend(adpcm.iter().take(samples_len).map(|v| v * level));
            tap.resize(tap.len() + samples_len.saturating_sub(adpcm.len()), 0.0);
        }
        for (k, v) in adpcm.into_iter().enumerate().take(samples_len) {
            self.audio_out[start + 2 * k] += v * level;
            self.audio_out[start + 2 * k + 1] += v * level;
        }
        if let Some((left, whole)) = self.adpcm_fade {
            self.adpcm_fade = Some((left.saturating_sub(master), whole));
        }
        // the transfer into the ADPCM RAM takes each record byte as it comes (fact D6; its own timing is not modelled)
        if self.adpcm_dma & 0x03 != 0 {
            while self.drive.phase() == drive::Phase::DataIn && self.drive.requesting() {
                let v = self.drive.data();
                self.drive.ack(0, lock(&self.disc).as_deref_mut());
                self.drive.release();
                self.adpcm.dma_byte(v);
            }
        }
    }

    /// One stereo sample of CD audio: sample `i` of sector `lba`, 16-bit little-endian left and right.
    fn cd_sample(&mut self, lba: u32, i: u32) -> (f32, f32) {
        if self.audio_sector.as_ref().is_none_or(|(n, _)| *n != lba) {
            let mut raw = [0u8; disc::RAW_SECTOR];
            let ok = lock(&self.disc).is_some_and(|mut d| d.read_raw(lba, &mut raw).is_ok());
            self.audio_sector = Some((
                lba,
                if ok {
                    raw.to_vec()
                } else {
                    vec![0; disc::RAW_SECTOR]
                },
            ));
        }
        let data = &self.audio_sector.as_ref().expect("just read").1;
        let o = i as usize * 4;
        let Some(s) = data.get(o..o + 4) else {
            return (0.0, 0.0);
        };
        let l = i16::from_le_bytes([s[0], s[1]]);
        let r = i16::from_le_bytes([s[2], s[3]]);
        (f32::from(l) * CD_GAIN, f32::from(r) * CD_GAIN)
    }

    /// The CD audio since the last call: stereo samples at the sound generator's rate, as many as it made.
    pub fn drain_audio(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.audio_out)
    }

    /// The ADPCM block (for the debugger and tests).
    #[must_use]
    pub fn adpcm(&self) -> &Adpcm {
        &self.adpcm
    }

    /// The drive (for the debugger and tests).
    #[must_use]
    /// The drive, to switch on its debugging list of commands.
    pub fn drive_mut(&mut self) -> &mut Drive {
        &mut self.drive
    }

    pub fn drive(&self) -> &Drive {
        &self.drive
    }

    /// The SCSI handshake: ACK up takes or gives the byte, ACK down lets the drive ask for the next (fact D4).
    fn set_ack(&mut self, on: bool) {
        let was = self.irq_mask & 0x80 != 0;
        if on && !was {
            self.drive
                .ack(self.data_out, lock(&self.disc).as_deref_mut());
        } else if !on && was {
            self.drive.release();
        }
    }

    /// The register (`$00-$0F`) an address of the window reaches, if any (fact D21).
    pub(crate) fn register_at(offset: u16) -> Option<u8> {
        match Self::decode(offset) {
            Window::Register(r) => Some(r),
            _ => None,
        }
    }

    /// Where an address of the window lands (fact D21): a register (`$00-$0F`), an ID location, or nothing.
    fn decode(offset: u16) -> Window {
        let o = offset & 0x3FF;
        if o & 0x200 != 0 {
            return if o & 0xC0 == 0xC0 {
                Window::Open(0xFF)
            } else {
                Window::Open(0)
            };
        }
        if o & 0xC0 == 0xC0 {
            return Window::Id((o & 7) as usize);
        }
        if o & 0x150 != 0 {
            return Window::Open(0);
        }
        Window::Register((o & 0x0F) as u8)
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
        if let (Some(card), 0x200) = (&mut self.arcade, offset & 0x300) {
            return card.read(offset as u8);
        }
        let reg = match Self::decode(offset) {
            Window::Open(v) => return v,
            Window::Id(i) => {
                return if self.card == SystemCard::Three {
                    SUPER_ID[i]
                } else {
                    // without the Super System Card nothing answers here (as undecoded addresses read, fact M1)
                    0xFF
                };
            }
            Window::Register(r) => u16::from(r),
        };
        match reg {
            // the SCSI signals and the data bus (facts D2, D4)
            0x000 => self.drive.bus_status(),
            0x001 => self.drive.data(),
            0x002 => self.irq_mask,
            // every read turns bit 1 over (fact D26)
            0x003 => {
                let bit1 = u8::from(self.right) << 1;
                self.right = !self.right;
                self.flags() | bit1
            }
            0x004 => self.reset_reg,
            0x005 | 0x006 => {
                self.level_latch[usize::from(self.right)].to_le_bytes()[usize::from(reg - 5)]
            }
            // the subcode (none is read from the disc) and the ADPCM register that only writes
            0x007 | 0x009 => 0,
            0x00B => self.adpcm_dma,
            0x00C..=0x00E => self.adpcm.read((offset & 0x0F) as u8),
            0x00F => self.fade,
            // a data byte with the automatic handshake (fact D2); outside a transfer it only shows the bus
            0x008 => {
                let v = self.drive.data();
                if self.drive.phase() == drive::Phase::DataIn {
                    self.drive.ack(0, lock(&self.disc).as_deref_mut());
                    self.drive.release();
                }
                v
            }
            0x00A => self.adpcm.read(0x0A),
            _ => unreachable!("decode gives registers 0-15"),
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
        if let (Some(card), 0x200) = (&mut self.arcade, offset & 0x300) {
            return card.write(offset as u8, v);
        }
        // a write to an ID location or to an address where nothing answers changes nothing (facts D8, D21)
        let Window::Register(reg) = Self::decode(offset) else {
            return;
        };
        match u16::from(reg) {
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
                self.reset_reg = v;
                if v & 0x02 != 0 {
                    self.irq_flags = 0;
                    self.scsi_ctl = 0;
                    self.drive.reset();
                }
            }
            0x008..=0x00A | 0x00D | 0x00E => self.adpcm.write((offset & 0x0F) as u8, v),
            0x00B => self.adpcm_dma = v,
            // bit 3 starts a fade-out, of the CD audio when bit 1 is clear; bit 2 makes it short (fact D18)
            0x00F => {
                self.fade = v;
                let whole = if v & 0x04 != 0 { FADE_SHORT } else { FADE_LONG };
                self.cd_fade = (v & 0x0A == 0x08).then_some((whole, whole));
                self.adpcm_fade = (v & 0x0A == 0x0A).then_some((whole, whole));
            }
            // a write takes the CD audio's level at this moment for both registers (fact D26)
            0x005 | 0x006 => self.level_latch = self.level_now,
            // the read-only ADPCM status `$180C`, which System Card 2.x (US) writes as it clears the registers: no effect
            _ => {}
        }
    }

    /// Raises interrupt sources (bits of `$1803`) as a test would need before the drive exists.
    #[cfg(test)]
    pub(crate) fn raise_for_test(&mut self, bits: u8) {
        self.irq_flags |= bits;
    }

    /// Checks a loaded state: the RAMs have their sizes and the drive's values are in range.
    pub fn validate(&self) -> Result<(), String> {
        if self.ram.len() != CD_RAM
            || self.super_ram.len() != self.card.extra_ram()
            || self.adpcm.ram().len() != adpcm::ADPCM_RAM
        {
            return Err("the CD unit's RAM in the save state has the wrong size".to_string());
        }
        // a fade is one of the two lengths with no more left than its length (else its level is not 0-1, fact D18)
        let fade_ok = |f: Option<(u32, u32)>| {
            f.is_none_or(|(left, whole)| {
                (whole == FADE_SHORT || whole == FADE_LONG) && left <= whole
            })
        };
        if !fade_ok(self.cd_fade) || !fade_ok(self.adpcm_fade) {
            return Err("the CD unit's fade in the save state is out of range".to_string());
        }
        self.adpcm.validate()?;
        self.drive.validate()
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
            cd_fade: self.cd_fade,
            adpcm_fade: self.adpcm_fade,
            adpcm: self.adpcm.clone(),
            audio_sector: None,
            audio_out: Vec::new(),
            drive: self.drive.clone(),
            reset_reg: self.reset_reg,
            right: self.right,
            level_latch: self.level_latch,
            level_now: self.level_now,
            arcade: self.arcade.clone(),
            disc: None,
            disc_id: self.disc_id,
            stop: None,
            log: None,
            adpcm_tap: None,
        }
    }

    /// Puts the Arcade Card in the slot (its System Card is a card 3).
    pub fn set_arcade_card(&mut self, on: bool) {
        self.arcade = on.then(Box::default);
    }

    /// The Arcade Card's port whose data a bank gives, if there is one (fact A2).
    pub(crate) fn arcade_port(&mut self, bank: u8) -> Option<(&mut ArcadeCard, usize)> {
        let card = self.arcade.as_deref_mut()?;
        (0x40..=0x43)
            .contains(&bank)
            .then(|| (card, usize::from(bank & 3)))
    }

    /// Opens the tray and puts another disc in (fact D25).
    pub fn change_disc(&mut self, disc: disc::Disc) {
        self.put_disc(Arc::new(Mutex::new(disc)));
        self.audio_sector = None;
        self.drive.change_disc();
    }

    /// What save states since format 5 carry behind the rest.
    pub(crate) fn extra(&self) -> CdExtra {
        CdExtra {
            reset_reg: self.reset_reg,
            right: self.right,
            level_latch: self.level_latch,
            tray: self.drive.tray_state(),
            arcade: self.arcade.clone(),
        }
    }

    pub(crate) fn set_extra(&mut self, extra: CdExtra) {
        self.reset_reg = extra.reset_reg;
        self.right = extra.right;
        self.level_latch = extra.level_latch;
        self.drive.set_tray_state(extra.tray);
        self.arcade = extra.arcade;
    }

    pub(crate) fn has_arcade_card(&self) -> bool {
        self.arcade.is_some()
    }

    pub(crate) fn take_disc(&mut self) -> Option<SharedDisc> {
        self.disc.take()
    }

    pub(crate) fn put_disc(&mut self, disc: SharedDisc) {
        self.disc_id = Some(identity(&mut lock_one(&disc)));
        self.disc = Some(disc);
    }

    /// The disc's identity for save states (`identity`).
    #[must_use]
    pub fn disc_id(&self) -> Option<u64> {
        self.disc_id
    }

    /// The disc in the drive.
    #[must_use]
    pub fn has_disc(&self) -> bool {
        self.disc.is_some()
    }
}

/// The parts of the CD unit that came with save state format 5.
#[derive(Serialize, Deserialize)]
pub(crate) struct CdExtra {
    reset_reg: u8,
    right: bool,
    level_latch: [u16; 2],
    tray: (u32, bool, u8),
    pub(crate) arcade: Option<Box<ArcadeCard>>,
}

/// The open disc, shared with the copies of the unit made for run-ahead: the files are open once, and every read names
/// its sector.
pub(crate) type SharedDisc = Arc<Mutex<disc::Disc>>;

fn lock_one(disc: &SharedDisc) -> MutexGuard<'_, disc::Disc> {
    // a panic while reading leaves nothing half-changed: every read names its sector
    disc.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock(disc: &Option<SharedDisc>) -> Option<MutexGuard<'_, disc::Disc>> {
    disc.as_ref().map(lock_one)
}

/// Records of the first data track hashed into a disc's identity: the IPL records (0 and 1) and a little more.
const ID_RECORDS: u32 = 16;

/// A disc's identity for save states: a hash of its table of contents (numbers, kinds, starts, lengths, lead-out) and
/// of the first records of its first data track, so two pressings with the same tracks but other programs differ.
fn identity(d: &mut disc::Disc) -> u64 {
    let mut bytes = Vec::new();
    let mut data_track = None;
    for tr in d.tracks() {
        let data = tr.kind != disc::cue::TrackKind::Audio;
        bytes.push(tr.number);
        bytes.push(u8::from(data));
        bytes.extend(tr.start_lba.to_le_bytes());
        bytes.extend(tr.sectors.to_le_bytes());
        if data && data_track.is_none() {
            data_track = Some((tr.start_lba, tr.sectors));
        }
    }
    bytes.extend(d.lead_out().to_le_bytes());
    if let Some((start, sectors)) = data_track {
        let mut record = [0u8; disc::USER_SECTOR];
        for lba in start..start + sectors.min(ID_RECORDS) {
            if d.read_user(lba, &mut record).is_ok() {
                bytes.extend_from_slice(&record);
            }
        }
    }
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A folder of its own for a test's generated files: `<temp>/retroclawd-pce-tests/<process>-<tag>-<n>`. The first call
/// of a process removes what earlier processes left there (a folder another test run still has open stays).
#[cfg(test)]
pub(crate) fn scratch_dir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join("retroclawd-pce-tests");
    let pid = std::process::id();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    if n == 0
        && let Ok(entries) = std::fs::read_dir(&root)
    {
        let mine = format!("{pid}-");
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(&mine) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let dir = root.join(format!("{pid}-{tag}-{n}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small generated disc (an audio track and a data track) for the tests.
#[cfg(test)]
pub(crate) fn test_disc() -> disc::Disc {
    test_disc_with(disc::builder::Fill::Pattern)
}

/// The test disc with its data track filled with `data`: the same table of contents whatever the fill.
#[cfg(test)]
pub(crate) fn test_disc_with(data: disc::builder::Fill) -> disc::Disc {
    use disc::builder::{self, BuildTrack, Fill};
    use disc::cue::TrackKind;
    let cue = builder::write_disc(
        &scratch_dir("disc"),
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
                fill: data,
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
        assert_eq!(regs, [0; 14]);
        let ids: Vec<u8> = (0..8).map(|i| cd.read(0x18C0 + i)).collect();
        assert_eq!(ids, [0x00, 0xAA, 0x55, 0x03, 0xFF, 0xFF, 0xFF, 0xFF]);
        let mut two = CdUnit::new(a_disc(), SystemCard::Two);
        assert_eq!(two.read(0x18C1), 0xFF);
        assert!(cd.stop.is_none() && two.stop.is_none());
    }

    #[test]
    fn a_read_of_1808_outside_a_transfer_takes_no_byte() {
        // fact D2: `$1808` reads a data byte with the automatic handshake; at the status phase the byte is the
        // status, which the program reads at `$1801` and acknowledges itself
        let mut cd = CdUnit::new(a_disc(), SystemCard::Three);
        cd.drive.select();
        for _ in 0..6 {
            cd.drive.ack(0, lock(&cd.disc).as_deref_mut());
            cd.drive.release();
        }
        assert_eq!(cd.drive.phase(), drive::Phase::Status);
        cd.read(0x1808);
        assert_eq!(
            cd.drive.phase(),
            drive::Phase::Status,
            "the status is still to be read"
        );
        assert_ne!(cd.drive.bus_status() & 0x40, 0, "REQ is still up");
    }

    /// A disc whose audio track 1 holds a known pattern (10 sectors), then a data track.
    fn audio_disc() -> disc::Disc {
        use disc::builder::{self, BuildTrack, Fill};
        use disc::cue::TrackKind;
        let dir = scratch_dir("audio");
        let cue = builder::write_disc(
            &dir,
            "a",
            &[
                BuildTrack {
                    kind: TrackKind::Audio,
                    sectors: 10,
                    fill: Fill::Pattern,
                },
                BuildTrack {
                    kind: TrackKind::Mode1Raw,
                    sectors: 4,
                    fill: Fill::Pattern,
                },
            ],
        )
        .unwrap();
        disc::Disc::open(&cue).unwrap()
    }

    #[test]
    fn a_played_track_gives_its_samples() {
        let mut d = audio_disc();
        let mut want = [0u8; disc::RAW_SECTOR];
        d.read_raw(2, &mut want).unwrap();
        let mut cd = CdUnit::new(d, SystemCard::Three);
        cd.drive.play_for_test(2, 5, drive::PlayMode::Normal);
        // a little over one sector of time
        cd.run(drive::AUDIO_SECTOR + 2000);
        let out = cd.drain_audio();
        assert!(out.len() >= 2 * 588, "{}", out.len());
        let l0 = i16::from_le_bytes([want[0], want[1]]);
        let r5 = i16::from_le_bytes([want[22], want[23]]);
        assert_eq!(out[0], f32::from(l0) * CD_GAIN);
        assert_eq!(out[11], f32::from(r5) * CD_GAIN);
    }

    #[test]
    fn nothing_playing_gives_silence_as_long_as_the_sound_generator() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        cd.run(21_477_272 / 100 + 100);
        let out = cd.drain_audio();
        // 441 stereo samples in a little over 1/100 s
        assert_eq!(out.len(), 2 * 441);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn the_fade_lowers_the_level() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        cd.drive.play_for_test(0, 1, drive::PlayMode::Repeat);
        cd.run(drive::AUDIO_SECTOR);
        let full = cd.drain_audio().iter().fold(0f32, |m, s| m.max(s.abs()));
        cd.write(0x180F, 0x0C);
        // half of the short fade later the level is half
        cd.run(FADE_SHORT / 2);
        cd.drain_audio();
        cd.run(drive::AUDIO_SECTOR);
        let half = cd.drain_audio().iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((half / full - 0.5).abs() < 0.02, "{half} of {full}");
        cd.write(0x180F, 0x0A);
        assert!(
            cd.cd_fade.is_none(),
            "an ADPCM fade leaves the CD audio alone"
        );
    }

    #[test]
    fn a_state_with_wrong_ram_sizes_is_refused() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        assert!(cd.validate().is_ok());
        cd.ram.truncate(10);
        assert!(cd.validate().is_err());
    }

    #[test]
    fn adpcm_playback_reaches_the_output() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        for (r, v) in [(0x1808, 0), (0x1809, 0), (0x180D, 0x03), (0x180D, 0)] {
            cd.write(r, v);
        }
        for _ in 0..64 {
            cd.write(0x180A, 0x77);
        }
        for (r, v) in [
            (0x180D, 0x08),
            (0x180D, 0),
            (0x1808, 64),
            (0x1809, 0),
            (0x180D, 0x10),
            (0x180D, 0),
        ] {
            cd.write(r, v);
        }
        cd.write(0x180E, 0x0F);
        cd.write(0x180D, 0x60);
        cd.run(21_477_272 / 100);
        let out = cd.drain_audio();
        assert!(out.iter().any(|&s| s != 0.0), "ADPCM is heard");
    }

    #[test]
    fn a_state_with_a_broken_fade_is_refused() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        cd.cd_fade = Some((5, 0));
        assert!(cd.validate().is_err(), "a zero-length fade");
        cd.cd_fade = Some((FADE_LONG + 1, FADE_LONG));
        assert!(cd.validate().is_err(), "more left than its length");
        cd.cd_fade = None;
        cd.adpcm_fade = Some((1, 77));
        assert!(cd.validate().is_err(), "not one of the two lengths");
    }

    #[test]
    fn a_muted_play_is_silent() {
        let mut cd = CdUnit::new(audio_disc(), SystemCard::Three);
        cd.drive.play_for_test(0, 10, drive::PlayMode::Mute);
        cd.run(drive::AUDIO_SECTOR);
        assert!(cd.drain_audio().iter().all(|&s| s == 0.0));
    }

    #[test]
    fn the_window_repeats_as_the_reference_shows() {
        let mut cd = CdUnit::new(a_disc(), SystemCard::Three);
        // fact D21: $1823 and $1883 are $1803; $1813, $1843, $1850, $1903, $1A03 read 0; the ID at $18D1 and $19C1;
        // $1AC1 reads $FF
        let reads: Vec<u8> = [
            0x1803, 0x1823, 0x1883, 0x1813, 0x1843, 0x1850, 0x1903, 0x1A03, 0x18D1, 0x19C1, 0x1AC1,
        ]
        .iter()
        .map(|&a| cd.read(a))
        .collect();
        assert_eq!(
            reads,
            [0, 2, 0, 0, 0, 0, 0, 0, 0xAA, 0xAA, 0xFF],
            "bit 1 of $1803 turns over at every read"
        );
        cd.write(0x18C0, 0x12);
        assert_eq!(
            cd.read(0x18C1),
            0xAA,
            "writes to the ID locations change nothing"
        );
        cd.write(0x182F, 0x0C);
        assert!(cd.cd_fade.is_some(), "$182F is $180F");
        assert!(cd.stop.is_none());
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
