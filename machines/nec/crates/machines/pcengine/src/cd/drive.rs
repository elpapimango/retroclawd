//! The CD-ROM drive behind the interface: the SCSI bus phases, the commands and their replies (facts D4, D5, D10-D16).
//!
//! The PC Engine selects the drive, gives it the command a byte at a time and takes the reply, the status and the message
//! the same way: each byte with the REQ/ACK handshake. The drive is driven from `CdUnit`: `select` (`$1800`), `ack` and
//! `release` (bit 7 of `$1802` rising and falling), `data` (what `$1801` reads) and `run` (time).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// The bus phase, as `$1800` bits 7-3 show it with REQ up (fact D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Free,
    Command,
    DataIn,
    Status,
    MessageIn,
}

impl Phase {
    /// BSY, MSG, C/D and I/O for the phase (REQ is added while a byte waits).
    fn bits(self) -> u8 {
        match self {
            Phase::Free => 0,
            Phase::Command => 0x90,
            Phase::DataIn => 0x88,
            Phase::Status => 0x98,
            Phase::MessageIn => 0xB8,
        }
    }
}

/// Master clocks from the last command byte of a read to its first record (fact D16; calibrated with `cards/cddrive.asm`
/// against the reference).
pub const READ_DELAY: u32 = 1_047_324;
/// After a record the drive looks again every this many master clocks and gives the next record at the first look that
/// finds the last one taken (fact D16): a third of `READ_DELAY`, so a reader that takes each record at once gets about
/// 61 a second and one that takes 2048 bytes by hand with the handshake about 20.
pub const RECORD_STEP: u32 = 349_092;

/// Interrupt bits the drive raises in `$1803` (facts D3, D15).
pub const INT_DATA_IN: u8 = 0x40;
pub const INT_MSG_IN: u8 = 0x20;

/// The subcode interrupt bit, set while audio plays (fact D17).
pub const INT_SUBCODE: u8 = 0x10;

/// Master clocks a CD audio sector plays: 1/75 s (588 stereo samples at 44.1 kHz).
pub const AUDIO_SECTOR: u32 = 286_364;
/// Stereo samples in a CD audio sector (2352 bytes of 16-bit left/right pairs).
pub const SECTOR_SAMPLES: u32 = 588;
const MASTER_HZ: u64 = 21_477_272;
const CD_RATE: u64 = 44_100;

/// What the audio side of the drive is doing (subcode-Q's first byte, fact D17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Audio {
    Playing,
    Paused,
    Stopped,
}

/// How a play ends (fact D17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayMode {
    Mute,
    Repeat,
    Normal,
}

/// The highest LBA a state may hold (the 24-bit address of the commands); keeps the arithmetic far from overflow.
const MAX_LBA: u32 = 0x00FF_FFFF;

/// Sense codes (fact D5).
const SENSE_BAD_COMMAND: u8 = 0x20;
const SENSE_BAD_PLAY: u8 = 0x2C;
/// The tray is open; the disc was changed (fact D25).
const SENSE_TRAY_OPEN: u8 = 0x0D;
const SENSE_DISC_CHANGED: u8 = 0x28;
/// How long a change of disc keeps the tray open: a second and a half (our choice, long enough for a game to notice).
const TRAY_CLOCKS: u32 = 32_216_000;
const SENSE_BAD_PARAM: u8 = 0x22;
const SENSE_END_OF_DISC: u8 = 0x25;

#[derive(Clone, Serialize, Deserialize)]
pub struct Drive {
    /// Debugging: every command executed, when switched on (the probe's `CDCMDS`); not saved.
    #[serde(skip)]
    pub commands: Option<Vec<Vec<u8>>>,
    phase: Phase,
    /// A byte waits for the handshake (REQ up).
    req: bool,
    /// The PC Engine holds ACK up: the drive raises REQ again only after it falls (fact D4).
    ack: bool,
    command: Vec<u8>,
    /// Reply bytes ready for the data-in phase.
    reply: VecDeque<u8>,
    status: u8,
    /// The command had a data-in phase (it sets the message-in flag at its status, fact D15).
    sent_data: bool,
    /// The sense code of the last command that failed, given by request sense.
    sense: u8,
    /// Its sense key.
    #[serde(skip)]
    sense_key: u8,
    /// Master clocks until the open tray is shut again, and whether the disc that came with it has not been reported yet.
    #[serde(skip)]
    tray: u32,
    #[serde(skip)]
    changed: bool,
    /// A read in progress: the next record and how many are left, and the clocks until the next record is in.
    read_lba: u32,
    read_left: u32,
    read_wait: u32,
    /// The last record read, or the sector audio plays (for subcode-Q).
    position: u32,
    irq: u8,
    audio: Audio,
    /// Where the last search ended: a play starts there (fact D17).
    search: u32,
    play_start: u32,
    play_end: u32,
    play_mode: PlayMode,
    /// Master clocks into the sector that plays (kept for the subcode's sake; the samples count the time).
    play_clock: u32,
    /// The sample accumulator: one stereo sample each 1/44100 s of master clocks, as the sound generator counts them.
    sample_phase: u64,
    /// The sample within the sector that plays.
    sample: u32,
    /// The samples due since the last `take_samples`: the sector and sample that played, or `None` when nothing did.
    #[serde(skip)]
    due: Vec<Option<(u32, u32)>>,
}

impl Default for Drive {
    fn default() -> Self {
        Self::new()
    }
}

/// A number 0-99 as BCD.
fn bcd(v: u32) -> u8 {
    (((v / 10) << 4) | (v % 10)) as u8
}

/// A BCD byte as a number (`None` when it is not BCD).
fn from_bcd(v: u8) -> Option<u32> {
    let (hi, lo) = (u32::from(v >> 4), u32::from(v & 0x0F));
    (hi < 10 && lo < 10).then_some(hi * 10 + lo)
}

/// An LBA as BCD minutes, seconds and frames of the disc's time, which counts the 2 seconds before LBA 0 (fact D12).
fn msf(lba: u32) -> [u8; 3] {
    let t = lba + 150;
    [bcd(t / 4500), bcd(t / 75 % 60), bcd(t % 75)]
}

impl Drive {
    #[must_use]
    pub fn new() -> Self {
        Self {
            commands: None,
            phase: Phase::Free,
            req: false,
            ack: false,
            command: Vec::new(),
            reply: VecDeque::new(),
            status: 0,
            sent_data: false,
            sense: 0,
            sense_key: 0,
            tray: 0,
            changed: false,
            read_lba: 0,
            read_left: 0,
            read_wait: 0,
            position: 0,
            irq: 0,
            audio: Audio::Stopped,
            search: 0,
            play_start: 0,
            play_end: 0,
            play_mode: PlayMode::Normal,
            play_clock: 0,
            sample_phase: 0,
            sample: 0,
            due: Vec::new(),
        }
    }

    /// Starts a play from `start` to `end` as `$D8` and `$D9` would (for the unit's tests).
    #[cfg(test)]
    pub(crate) fn play_for_test(&mut self, start: u32, end: u32, mode: PlayMode) {
        self.search = start;
        self.play_start = start;
        self.play_end = end;
        self.position = start;
        self.sample = 0;
        self.play_mode = mode;
        self.audio = Audio::Playing;
    }

    /// The tray opens for another disc: what was read or played stops.
    pub fn change_disc(&mut self) {
        self.tray = TRAY_CLOCKS;
        self.changed = true;
        self.audio = Audio::Stopped;
        if self.phase == Phase::DataIn && self.read_left > 0 {
            self.read_left = 0;
            self.fail_with(0x02, SENSE_TRAY_OPEN);
        }
    }

    /// What a save state keeps apart from the rest: the tray and the sense key.
    pub(super) fn tray_state(&self) -> (u32, bool, u8) {
        (self.tray, self.changed, self.sense_key)
    }

    pub(super) fn set_tray_state(&mut self, (tray, changed, key): (u32, bool, u8)) {
        self.tray = tray.min(TRAY_CLOCKS);
        self.changed = changed;
        self.sense_key = key & 0x0F;
    }

    /// Checks a loaded state: the values a run indexes or loops by are in range.
    pub fn validate(&self) -> Result<(), String> {
        let command_open = self
            .command
            .first()
            .is_none_or(|&op| self.command.len() < command_length(op));
        if self.sample >= SECTOR_SAMPLES
            || self.sample_phase >= MASTER_HZ
            || (self.phase == Phase::Command && !command_open)
            || self.command.len() > 10
            || [self.position, self.read_lba, self.play_start, self.play_end]
                .iter()
                .any(|&lba| lba > MAX_LBA)
        {
            return Err("the CD drive's state is out of range".to_string());
        }
        Ok(())
    }

    /// The samples due since the last call, in order: the sector and the sample in it that played, or `None`.
    pub fn take_samples(&mut self) -> Vec<Option<(u32, u32)>> {
        std::mem::take(&mut self.due)
    }

    /// What the audio side is doing.
    #[must_use]
    pub fn audio(&self) -> Audio {
        self.audio
    }

    /// The sector audio plays, and how far into it (master clocks), while playing.
    #[must_use]
    pub fn playing(&self) -> Option<(u32, u32, PlayMode)> {
        (self.audio == Audio::Playing).then_some((self.position, self.play_clock, self.play_mode))
    }

    /// The drive starts afresh: bus free, nothing pending (`$1804` bit 1, or the abort signal). The sample clock goes
    /// on, so the CD audio stays in step with the sound generator.
    pub fn reset(&mut self) {
        let position = self.position;
        let phase = self.sample_phase;
        let commands = self.commands.take();
        let (tray, changed) = (self.tray, self.changed);
        *self = Self::new();
        (self.tray, self.changed) = (tray, changed);
        self.commands = commands;
        self.position = position;
        self.sample_phase = phase;
    }

    /// Audio plays on by `master` clocks: one stereo sample each 1/44100 s, 588 to a sector, to the end (then repeat or
    /// stop, fact D17). The samples are counted as the sound generator counts its own, so the two stay in step.
    fn play(&mut self, master: u32) {
        // a loaded state is checked (`validate`); the remainder keeps a bad one from looping for long
        self.sample_phase = self.sample_phase % MASTER_HZ + u64::from(master) * CD_RATE;
        while self.sample_phase >= MASTER_HZ {
            self.sample_phase -= MASTER_HZ;
            if self.audio != Audio::Playing {
                self.due.push(None);
                continue;
            }
            self.due
                .push((self.play_mode != PlayMode::Mute).then_some((self.position, self.sample)));
            self.sample += 1;
            self.play_clock = (u64::from(self.sample) * u64::from(AUDIO_SECTOR)
                / u64::from(SECTOR_SAMPLES)) as u32;
            if self.sample >= SECTOR_SAMPLES {
                self.sample = 0;
                self.play_clock = 0;
                self.position += 1;
                if self.position >= self.play_end {
                    if self.play_mode == PlayMode::Repeat {
                        self.position = self.play_start;
                    } else {
                        self.audio = Audio::Stopped;
                        self.irq &= !INT_SUBCODE;
                    }
                }
            }
        }
    }

    /// The PC Engine selects the drive: it takes the bus at once and asks for the command (fact D10).
    pub fn select(&mut self) {
        if self.phase == Phase::Free {
            self.phase = Phase::Command;
            self.req = true;
            self.command.clear();
            self.sent_data = false;
            // the subcode flag stays while audio plays (fact D17)
            self.irq &= INT_SUBCODE;
        }
    }

    /// `$1800` bits 7-3: BSY, REQ, MSG, C/D, I/O (fact D4).
    #[must_use]
    pub fn bus_status(&self) -> u8 {
        self.phase.bits() | if self.req { 0x40 } else { 0 }
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// REQ is up: a byte waits for the handshake.
    #[must_use]
    pub fn requesting(&self) -> bool {
        self.req
    }

    /// The interrupt bits the drive raises (facts D3, D15).
    #[must_use]
    pub fn irq_bits(&self) -> u8 {
        self.irq
    }

    /// What the drive puts on the data bus: the reply byte, the status or the message.
    #[must_use]
    pub fn data(&self) -> u8 {
        match self.phase {
            Phase::DataIn => self.reply.front().copied().unwrap_or(0),
            Phase::Status => self.status,
            _ => 0,
        }
    }

    /// ACK rises while REQ is up: the drive takes the byte on the bus (`out`) or the byte it gave has been read, and drops
    /// REQ (fact D4).
    pub fn ack(&mut self, out: u8, disc: Option<&mut disc::Disc>) {
        self.ack = true;
        if !self.req {
            return;
        }
        self.req = false;
        match self.phase {
            Phase::Command => {
                self.command.push(out);
                if self.command.len() == command_length(self.command[0]) {
                    self.execute(disc);
                }
            }
            Phase::DataIn => {
                self.reply.pop_front();
            }
            Phase::Status => self.phase = Phase::MessageIn,
            Phase::MessageIn => {
                // the bus is free again: the message-in flag goes (fact D15: a new command's data finds it clear)
                self.phase = Phase::Free;
                self.irq &= !INT_MSG_IN;
            }
            Phase::Free => {}
        }
        // whatever the byte started, REQ stays down until ACK falls (fact D4)
        self.req = false;
    }

    /// ACK falls: the drive asks for the next byte when it has one.
    pub fn release(&mut self) {
        self.ack = false;
        if self.req {
            return;
        }
        match self.phase {
            Phase::Command => self.req = true,
            Phase::DataIn => {
                if !self.reply.is_empty() {
                    self.req = true;
                } else if self.read_left == 0 {
                    self.end_data();
                }
            }
            Phase::Status | Phase::MessageIn => self.req = true,
            Phase::Free => {}
        }
    }

    fn end_data(&mut self) {
        self.phase = Phase::Status;
        self.req = true;
        self.irq &= !INT_DATA_IN;
        if self.sent_data {
            self.irq |= INT_MSG_IN;
        }
    }

    /// Brings the drive up to date by `master` clocks: records of a read come in (fact D16).
    pub fn run(&mut self, master: u32, disc: Option<&mut disc::Disc>) {
        self.tray = self.tray.saturating_sub(master);
        self.play(master);
        if self.read_left == 0 {
            return;
        }
        if self.read_wait > master {
            self.read_wait -= master;
            return;
        }
        let over = master - self.read_wait;
        if !self.reply.is_empty() {
            // the last record is still being taken: look again a step later (fact D16)
            self.read_wait = RECORD_STEP.saturating_sub(over % RECORD_STEP).max(1);
            return;
        }
        let Some(disc) = disc else {
            return;
        };
        let mut record = [0u8; disc::USER_SECTOR];
        if disc.read_user(self.read_lba, &mut record).is_err() {
            self.read_left = 0;
            self.fail(SENSE_END_OF_DISC);
            return;
        }
        self.reply.extend(record);
        self.position = self.read_lba;
        self.read_lba += 1;
        self.read_left -= 1;
        self.read_wait = RECORD_STEP.saturating_sub(over % RECORD_STEP).max(1);
        if self.phase == Phase::DataIn {
            // the record is there whatever the handshake is doing; REQ waits for ACK to fall (`release`, fact D4)
            self.irq |= INT_DATA_IN;
            if !self.req && !self.ack {
                self.req = true;
            }
        }
    }

    fn status_only(&mut self) {
        self.status = 0;
        self.phase = Phase::Status;
        self.req = true;
    }

    fn fail(&mut self, sense: u8) {
        self.fail_with(0x05, sense);
    }

    fn fail_with(&mut self, key: u8, sense: u8) {
        self.sense = sense;
        self.sense_key = key;
        self.status = 0x01;
        self.reply.clear();
        self.phase = Phase::Status;
        self.req = true;
    }

    fn reply_with(&mut self, bytes: &[u8]) {
        self.reply.extend(bytes);
        self.status = 0;
        self.sent_data = true;
        self.phase = Phase::DataIn;
        self.req = true;
        // the data-in flag is for records read from the disc only (fact D15)
    }

    fn execute(&mut self, disc: Option<&mut disc::Disc>) {
        let c = self.command.clone();
        if let Some(log) = &mut self.commands {
            log.push(c.clone());
        }
        let Some(disc) = disc else {
            return self.fail(SENSE_BAD_COMMAND);
        };
        // the commands that need a disc notice the open tray, and the first of them after it the new disc (fact D25)
        if matches!(c[0], 0x00 | 0x08 | 0xD8..=0xDE) {
            if self.tray > 0 {
                return self.fail_with(0x02, SENSE_TRAY_OPEN);
            }
            if std::mem::take(&mut self.changed) {
                return self.fail_with(0x06, SENSE_DISC_CHANGED);
            }
        }
        match c[0] {
            // test unit ready (fact D10)
            0x00 => {
                self.status = 0;
                self.phase = Phase::Status;
                self.req = true;
            }
            // request sense: 18 bytes, the code at byte 12 (fact D11)
            0x03 => {
                let mut r = [0u8; 18];
                r[0] = 0x70;
                if self.sense != 0 {
                    r[2] = self.sense_key;
                }
                r[7] = 0x0A;
                r[12] = self.sense;
                self.sense = 0;
                self.reply_with(&r);
            }
            // read: the LBA and the record count; the first record comes after a delay (facts D13, D16)
            0x08 => {
                let lba = u32::from(c[1] & 0x1F) << 16 | u32::from(c[2]) << 8 | u32::from(c[3]);
                let count = if c[4] == 0 { 256 } else { u32::from(c[4]) };
                if lba + count > disc.lead_out() {
                    return self.fail(SENSE_END_OF_DISC);
                }
                self.audio = Audio::Stopped;
                self.irq &= !INT_SUBCODE;
                self.read_lba = lba;
                self.read_left = count;
                self.read_wait = READ_DELAY;
                self.status = 0;
                self.sent_data = true;
                self.phase = Phase::DataIn;
                self.req = false;
            }
            // read disc information (fact D12)
            0xDE => {
                let tracks = disc.tracks();
                let first = tracks.first().map_or(1, |t| u32::from(t.number));
                let last = tracks.last().map_or(1, |t| u32::from(t.number));
                match c[1] & 3 {
                    0 => self.reply_with(&[bcd(first), bcd(last)]),
                    1 => self.reply_with(&msf(disc.lead_out())),
                    2 => {
                        let track = from_bcd(c[2])
                            .and_then(|n| tracks.iter().find(|t| u32::from(t.number) == n));
                        match track {
                            Some(t) => {
                                let [m, s, f] = msf(t.start_lba);
                                let data = if t.kind == disc::cue::TrackKind::Audio {
                                    0
                                } else {
                                    0x04
                                };
                                self.reply_with(&[m, s, f, data]);
                            }
                            None => self.fail(SENSE_BAD_PARAM),
                        }
                    }
                    _ => self.fail(SENSE_BAD_PARAM),
                }
            }
            // audio track search: status at once; paused (byte 1 = 0) or stopped there (fact D17)
            // any address is taken, even one off the disc: nothing plays from there (fact D23)
            0xD8 => match address(disc, c[9], c[2], c[3], c[4]) {
                Some(lba) => {
                    self.search = lba;
                    self.audio = if c[1] == 0 {
                        Audio::Paused
                    } else {
                        Audio::Stopped
                    };
                    self.irq &= !INT_SUBCODE;
                    self.status_only();
                }
                None => self.fail(SENSE_BAD_PARAM),
            },
            // play audio from the searched point to the end given (fact D17)
            0xD9 => {
                match address(disc, c[9], c[2], c[3], c[4]) {
                    // it starts only when the end is past the search point and that is on the disc; else the status is
                    // still good and nothing plays (fact D23)
                    Some(end) if end <= self.search || self.search >= disc.lead_out() => {
                        self.audio = Audio::Stopped;
                        self.irq &= !INT_SUBCODE;
                        self.status_only();
                    }
                    Some(end) => {
                        self.play_mode = match c[1] {
                            0 => PlayMode::Mute,
                            1 => PlayMode::Repeat,
                            _ => PlayMode::Normal,
                        };
                        self.play_start = self.search;
                        self.play_end = end.min(disc.lead_out());
                        self.position = self.search;
                        self.play_clock = 0;
                        self.sample = 0;
                        self.audio = Audio::Playing;
                        self.irq |= INT_SUBCODE;
                        self.status_only();
                    }
                    None => self.fail(SENSE_BAD_PARAM),
                }
            }
            // pause: only while playing (fact D17)
            0xDA => {
                if self.audio == Audio::Playing {
                    self.audio = Audio::Paused;
                    self.search = self.position;
                    self.irq &= !INT_SUBCODE;
                    self.status_only();
                } else {
                    self.fail(SENSE_BAD_PLAY);
                }
            }
            // read subcode-Q: the play state and the position of the last record read or of the audio (facts D14, D17)
            0xDD => {
                let pos = self.position;
                let track = disc
                    .tracks()
                    .iter()
                    .rev()
                    .find(|t| t.start_lba <= pos)
                    .or(disc.tracks().first());
                let (number, start) = track.map_or((1, 0), |t| (u32::from(t.number), t.start_lba));
                let rel = pos.saturating_sub(start);
                let [am, as_, af] = msf(pos);
                let state = match self.audio {
                    Audio::Playing => 0x00,
                    Audio::Paused => 0x02,
                    Audio::Stopped => 0x03,
                };
                self.reply_with(&[
                    state,
                    0x00,
                    bcd(number),
                    0x01,
                    bcd(rel / 4500),
                    bcd(rel / 75 % 60),
                    bcd(rel % 75),
                    am,
                    as_,
                    af,
                ]);
            }
            _ => self.fail(SENSE_BAD_COMMAND),
        }
    }
}

/// An audio command's address (fact D17): an LBA, BCD disc time, a BCD track's start, or (`$C0`) the end of the disc.
fn address(disc: &disc::Disc, kind: u8, a: u8, b: u8, c: u8) -> Option<u32> {
    // as the reference reads them (fact D23): an LBA from the last two bytes only, an MSF less the 150-frame lead-in
    // wrapping round below it (so a lead-in address is far past the end), a track's start or the lead-out for none
    match kind & 0xC0 {
        0x40 => {
            let t = from_bcd(a)? * 4500 + from_bcd(b)? * 75 + from_bcd(c)?;
            Some(t.wrapping_sub(150))
        }
        0x80 => {
            let n = from_bcd(a)?;
            Some(
                disc.tracks()
                    .iter()
                    .find(|t| u32::from(t.number) == n)
                    .map_or(disc.lead_out(), |t| t.start_lba),
            )
        }
        _ => Some(u32::from(b) << 8 | u32::from(c)),
    }
}

/// The command's length from its first byte (fact D5): 10 bytes for mode select (`$15`) and for `$20` and up, else 6.
fn command_length(op: u8) -> usize {
    if op < 0x20 && op != 0x15 { 6 } else { 10 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc() -> disc::Disc {
        super::super::test_disc()
    }

    /// Runs a command through the handshake, letting time pass while it waits; gives the status and the data.
    fn exec(d: &mut Drive, disc: &mut disc::Disc, cmd: &[u8]) -> (u8, Vec<u8>) {
        d.select();
        let mut data = Vec::new();
        let mut sent = 0;
        for _ in 0..1_000_000 {
            if d.phase() == Phase::Free {
                break;
            }
            if !d.req {
                d.run(10_000, Some(disc));
                continue;
            }
            match d.phase() {
                Phase::Command => {
                    let b = cmd[sent];
                    sent += 1;
                    d.ack(b, Some(disc));
                }
                Phase::DataIn => {
                    data.push(d.data());
                    d.ack(0, Some(disc));
                }
                Phase::Status => {
                    data.push(0xEE); // marks where the status came
                    let s = d.data();
                    d.ack(0, Some(disc));
                    d.release();
                    assert_eq!(d.phase(), Phase::MessageIn);
                    d.ack(0, Some(disc));
                    d.release();
                    data.pop();
                    return (s, data);
                }
                _ => d.ack(0, Some(disc)),
            }
            d.release();
        }
        panic!("the command did not finish");
    }

    #[test]
    fn test_unit_ready_reports_good_status() {
        let (mut d, mut disc) = (Drive::new(), disc());
        assert_eq!(exec(&mut d, &mut disc, &[0, 0, 0, 0, 0, 0]), (0, vec![]));
        assert_eq!(d.phase(), Phase::Free);
    }

    #[test]
    fn a_change_of_disc_opens_the_tray_then_reports_the_new_disc_once() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let ready = [0u8; 6];
        let sense = [0x03, 0, 0, 0, 10, 0];
        d.change_disc();
        assert_ne!(exec(&mut d, &mut disc, &ready).0, 0);
        let (_, s) = exec(&mut d, &mut disc, &sense);
        assert_eq!((s[2], s[12]), (0x02, SENSE_TRAY_OPEN));
        d.run(TRAY_CLOCKS, Some(&mut disc));
        assert_ne!(exec(&mut d, &mut disc, &ready).0, 0);
        let (_, s) = exec(&mut d, &mut disc, &sense);
        assert_eq!((s[2], s[12]), (0x06, SENSE_DISC_CHANGED));
        assert_eq!(exec(&mut d, &mut disc, &ready).0, 0);
    }

    #[test]
    fn the_toc_reply_gives_first_last_track_and_lead_out() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let ten = |a, b| [0xDE, a, b, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(exec(&mut d, &mut disc, &ten(0, 0)), (0, vec![0x01, 0x02]));
        // 20 sectors + 150 = 170 = 00:02:20
        assert_eq!(
            exec(&mut d, &mut disc, &ten(1, 0)),
            (0, vec![0x00, 0x02, 0x20])
        );
    }

    #[test]
    fn the_toc_reply_gives_each_track_start() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let ten = |a, b| [0xDE, a, b, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            exec(&mut d, &mut disc, &ten(2, 0x01)),
            (0, vec![0x00, 0x02, 0x00, 0x00])
        );
        assert_eq!(
            exec(&mut d, &mut disc, &ten(2, 0x02)),
            (0, vec![0x00, 0x02, 0x10, 0x04])
        );
    }

    #[test]
    fn read_delivers_the_sectors_in_order() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let (status, data) = exec(&mut d, &mut disc, &[0x08, 0, 0, 10, 2, 0]);
        assert_eq!((status, data.len()), (0, 4096));
        let mut want = [0u8; disc::USER_SECTOR];
        disc.read_user(11, &mut want).unwrap();
        assert_eq!(&data[2048..], &want[..]);
        assert_eq!(
            d.irq_bits() & INT_MSG_IN,
            0,
            "set at the status of a data command, clear once the bus is free"
        );
    }

    #[test]
    fn a_read_past_the_lead_out_reports_an_error() {
        let (mut d, mut disc) = (Drive::new(), disc());
        assert_eq!(
            exec(&mut d, &mut disc, &[0x08, 0x0F, 0xFF, 0, 1, 0]),
            (1, vec![])
        );
        let (s, sense) = exec(&mut d, &mut disc, &[0x03, 0, 0, 0, 10, 0]);
        assert_eq!((s, sense.len(), sense[12]), (0, 18, 0x25));
    }

    #[test]
    fn an_unknown_command_reports_an_error() {
        let (mut d, mut disc) = (Drive::new(), disc());
        assert_eq!(exec(&mut d, &mut disc, &[0x12, 0, 0, 0, 0, 0]), (1, vec![]));
        let (_, sense) = exec(&mut d, &mut disc, &[0x03, 0, 0, 0, 10, 0]);
        assert_eq!(
            (sense[0], sense[2], sense[7], sense[12]),
            (0x70, 0x05, 0x0A, 0x20)
        );
        let (_, sense) = exec(&mut d, &mut disc, &[0x03, 0, 0, 0, 10, 0]);
        assert_eq!(sense[12], 0, "the sense is cleared once read");
    }

    #[test]
    fn request_sense_after_an_error_gives_its_code() {
        let (mut d, mut disc) = (Drive::new(), disc());
        exec(&mut d, &mut disc, &[0xDE, 2, 0x09, 0, 0, 0, 0, 0, 0, 0]);
        let (_, sense) = exec(&mut d, &mut disc, &[0x03, 0, 0, 0, 10, 0]);
        assert_eq!(sense[12], SENSE_BAD_PARAM);
    }

    #[test]
    fn the_subcode_gives_the_last_record_read() {
        let (mut d, mut disc) = (Drive::new(), disc());
        exec(&mut d, &mut disc, &[0x08, 0, 0, 12, 1, 0]);
        let (_, q) = exec(&mut d, &mut disc, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
        // LBA 12 is 2 records into track 2 (LBA 10); absolute 162 = 00:02:12
        assert_eq!(
            q,
            [0x03, 0x00, 0x02, 0x01, 0x00, 0x00, 0x02, 0x00, 0x02, 0x12]
        );
    }

    #[test]
    fn search_pauses_and_play_plays_from_the_search() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let q = |d: &mut Drive, disc: &mut disc::Disc| {
            exec(d, disc, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]).1
        };
        assert_eq!(
            exec(&mut d, &mut disc, &[0xD8, 0, 0x01, 0, 0, 0, 0, 0, 0, 0x80]).0,
            0
        );
        assert_eq!(q(&mut d, &mut disc)[0], 0x02, "paused");
        assert_eq!(
            exec(&mut d, &mut disc, &[0xD8, 1, 0x01, 0, 0, 0, 0, 0, 0, 0x80]).0,
            0
        );
        assert_eq!(q(&mut d, &mut disc)[0], 0x03, "stopped");
        assert_eq!(
            exec(&mut d, &mut disc, &[0xDA, 0, 0, 0, 0, 0, 0, 0, 0, 0]).0,
            1,
            "nothing plays"
        );
        // play track 1 (LBA 0) to 00:02:05 = LBA 5
        assert_eq!(
            exec(
                &mut d,
                &mut disc,
                &[0xD9, 2, 0x00, 0x02, 0x05, 0, 0, 0, 0, 0x40]
            )
            .0,
            0
        );
        assert_eq!(
            q(&mut d, &mut disc),
            [0x00, 0x00, 0x01, 0x01, 0, 0, 0, 0x00, 0x02, 0x00]
        );
        assert_eq!(d.irq_bits() & INT_SUBCODE, INT_SUBCODE);
        d.run(AUDIO_SECTOR * 5, Some(&mut disc));
        assert_eq!(d.audio(), Audio::Stopped, "a normal play stops at its end");
    }

    /// Fact D23: a search into the lead-in (an MSF before 00:02:00) is accepted but leaves nothing to play: the next play
    /// answers good status and does not start, and a pause then fails as nothing plays; a search to a real address clears it.
    #[test]
    fn a_search_into_the_lead_in_leaves_nothing_to_play() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let q = |d: &mut Drive, disc: &mut disc::Disc| {
            exec(d, disc, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]).1
        };
        let before = q(&mut d, &mut disc);
        // search MSF 00:00:03
        assert_eq!(
            exec(
                &mut d,
                &mut disc,
                &[0xD8, 0, 0x00, 0x00, 0x03, 0, 0, 0, 0, 0x40]
            )
            .0,
            0
        );
        assert_eq!(q(&mut d, &mut disc)[0], 0x02, "paused, as after any search");
        // play to 00:02:05 (LBA 5, inside the test disc)
        assert_eq!(
            exec(
                &mut d,
                &mut disc,
                &[0xD9, 3, 0x00, 0x02, 0x05, 0, 0, 0, 0, 0x40]
            )
            .0,
            0
        );
        let after = q(&mut d, &mut disc);
        assert_eq!(after[0], 0x03, "nothing plays");
        assert_eq!(after[2..], before[2..], "the position is where it was");
        assert_eq!(
            exec(&mut d, &mut disc, &[0xDA, 0, 0, 0, 0, 0, 0, 0, 0, 0]).0,
            1
        );
        // a search to LBA 0 plays again
        assert_eq!(
            exec(
                &mut d,
                &mut disc,
                &[0xD8, 0, 0x00, 0x02, 0x00, 0, 0, 0, 0, 0x40]
            )
            .0,
            0
        );
        assert_eq!(
            exec(
                &mut d,
                &mut disc,
                &[0xD9, 3, 0x00, 0x02, 0x05, 0, 0, 0, 0, 0x40]
            )
            .0,
            0
        );
        assert_eq!(q(&mut d, &mut disc)[0], 0x00, "playing");
        assert!(d.validate().is_ok());
    }

    #[test]
    fn repeat_play_starts_again() {
        let (mut d, mut disc) = (Drive::new(), disc());
        exec(&mut d, &mut disc, &[0xD8, 0, 0, 0, 2, 0, 0, 0, 0, 0x00]);
        exec(&mut d, &mut disc, &[0xD9, 1, 0, 0, 4, 0, 0, 0, 0, 0x00]);
        d.run(AUDIO_SECTOR * 3, Some(&mut disc));
        assert_eq!(d.playing().map(|p| p.0), Some(3));
        d.run(AUDIO_SECTOR, Some(&mut disc));
        assert_eq!(d.playing().map(|p| p.0), Some(2), "back to the start");
    }

    #[test]
    fn a_state_out_of_range_is_refused() {
        let mut d = Drive::new();
        assert!(d.validate().is_ok());
        d.sample = SECTOR_SAMPLES;
        assert!(d.validate().is_err());
        let mut d = Drive::new();
        d.sample_phase = u64::MAX;
        assert!(d.validate().is_err());
        // even unchecked, a run neither panics nor loops for long
        d.play(1000);
    }

    #[test]
    fn mode_select_is_a_ten_byte_command() {
        // fact D5: $15 has 10 bytes; it is not implemented, so it fails, but only after all ten
        let (mut d, mut disc) = (Drive::new(), disc());
        d.select();
        for b in [0x15u8, 0, 0, 0, 0, 0] {
            d.ack(b, Some(&mut disc));
            d.release();
        }
        assert_eq!(
            d.phase(),
            Phase::Command,
            "still taking the command after 6 bytes"
        );
        assert_eq!(
            exec(
                &mut Drive::new(),
                &mut disc,
                &[0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0]
            )
            .0,
            1
        );
    }

    /// Fact D23, the cases measured in Beetle PCE Fast and Beetle PCE: search and play never fail on an address; an LBA is
    /// the last two bytes; a play starts only when its end is past the search point and that is on the disc.
    #[test]
    fn audio_command_addresses_follow_the_reference() {
        let (mut d, mut disc) = (Drive::new(), disc());
        let q = |d: &mut Drive, disc: &mut disc::Disc| {
            exec(d, disc, &[0xDD, 10, 0, 0, 0, 0, 0, 0, 0, 0]).1[0]
        };
        let mut case = |seek: [u8; 4], play: [u8; 4]| {
            let s = exec(
                &mut d,
                &mut disc,
                &[0xD8, 0, seek[1], seek[2], seek[3], 0, 0, 0, 0, seek[0]],
            )
            .0;
            let p = exec(
                &mut d,
                &mut disc,
                &[0xD9, 3, play[1], play[2], play[3], 0, 0, 0, 0, play[0]],
            )
            .0;
            let state = q(&mut d, &mut disc);
            exec(&mut d, &mut disc, &[0xDA, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            (s, p, state)
        };
        // the end at the start: nothing plays
        assert_eq!(case([0x00, 0, 0, 0], [0x00, 0, 0, 0]), (0, 0, 0x03));
        // LBA 65536 ends at 0 (two bytes); 01 00 01 at 1
        assert_eq!(case([0x00, 0, 0, 0], [0x00, 1, 0, 0]), (0, 0, 0x03));
        assert_eq!(case([0x00, 0, 0, 0], [0x00, 1, 0, 1]), (0, 0, 0x00));
        // an end past the disc plays (to its end): MSF 59:00:00, a missing track, LBA 65535
        assert_eq!(case([0x00, 0, 0, 0], [0x40, 0x59, 0, 0]), (0, 0, 0x00));
        assert_eq!(case([0x00, 0, 0, 0], [0x80, 0x09, 0, 0]), (0, 0, 0x00));
        assert_eq!(case([0x00, 0, 0, 0], [0x00, 0, 0xFF, 0xFF]), (0, 0, 0x00));
        // a search off the disc is taken, and nothing plays from it
        assert_eq!(
            case([0x00, 0, 0xFF, 0xFF], [0x00, 0, 0, 0x05]),
            (0, 0, 0x03)
        );
        assert_eq!(case([0x40, 0x59, 0, 0], [0x00, 0, 0, 0x05]), (0, 0, 0x03));
        assert_eq!(case([0x80, 0x09, 0, 0], [0x00, 0, 0, 0x05]), (0, 0, 0x03));
        // a search of 01 00 00 is LBA 0
        assert_eq!(case([0x00, 1, 0, 0], [0x00, 0, 0, 0x05]), (0, 0, 0x00));
        assert!(d.validate().is_ok());
    }

    #[test]
    fn a_hostile_command_or_position_is_refused() {
        let mut d = Drive::new();
        d.phase = Phase::Command;
        d.command = vec![0x00; 7];
        assert!(
            d.validate().is_err(),
            "a group-0 command cannot have 7 bytes"
        );
        let mut d = Drive::new();
        d.position = u32::MAX;
        assert!(d.validate().is_err());
    }

    #[test]
    fn the_first_record_comes_after_the_read_delay() {
        let (mut d, mut disc) = (Drive::new(), disc());
        d.select();
        for b in [0x08, 0, 0, 10, 1, 0] {
            d.ack(b, Some(&mut disc));
            d.release();
        }
        assert!(!d.req);
        d.run(READ_DELAY - 1, Some(&mut disc));
        assert!(!d.req);
        d.run(1, Some(&mut disc));
        assert!(d.req && d.irq_bits() & INT_DATA_IN != 0);
    }

    /// Fact D16: after a record the drive looks every `RECORD_STEP` and gives the next one at the first look that finds
    /// the last one taken: a reader that empties it at once gets one a step, a slower one the next step after it is done.
    #[test]
    fn the_next_record_comes_at_the_first_step_after_the_last_one_is_taken() {
        let (mut d, mut disc) = (Drive::new(), disc());
        d.select();
        for b in [0x08, 0, 0, 10, 3, 0] {
            d.ack(b, Some(&mut disc));
            d.release();
        }
        d.run(READ_DELAY, Some(&mut disc));
        let take = |d: &mut Drive, disc: &mut disc::Disc| {
            for _ in 0..disc::USER_SECTOR {
                d.ack(0, Some(disc));
                d.release();
            }
        };
        // taken at once: the second record one step later
        take(&mut d, &mut disc);
        d.run(RECORD_STEP - 1, Some(&mut disc));
        assert!(!d.req, "not before the step");
        d.run(1, Some(&mut disc));
        assert!(d.req, "the second record");
        // left untaken for one and a half steps: the third comes at the second step
        d.run(RECORD_STEP + RECORD_STEP / 2, Some(&mut disc));
        take(&mut d, &mut disc);
        assert!(!d.req);
        d.run(RECORD_STEP / 2 - 1, Some(&mut disc));
        assert!(!d.req, "not before the second step");
        d.run(1, Some(&mut disc));
        assert!(d.req, "the third record at the second step");
    }

    #[test]
    fn a_record_that_comes_while_ack_is_up_still_raises_the_data_in_flag() {
        let (mut d, mut disc) = (Drive::new(), disc());
        d.select();
        for b in [0x08, 0, 0, 10, 1] {
            d.ack(b, Some(&mut disc));
            d.release();
        }
        // the last command byte's ACK is still up when the first record comes
        d.ack(0, Some(&mut disc));
        d.run(READ_DELAY, Some(&mut disc));
        assert!(!d.req, "REQ waits for ACK to fall (fact D4)");
        assert_ne!(d.irq_bits() & INT_DATA_IN, 0, "the record is there");
        d.release();
        assert!(d.req && d.irq_bits() & INT_DATA_IN != 0);
    }
}
