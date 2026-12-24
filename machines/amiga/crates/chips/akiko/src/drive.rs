//! The CD drive behind Akiko's serial link: takes command packets, answers them and turns the disc into sectors, sound and position
//! reports (facts AK4-AK7, AK10, AK11). It knows nothing of the rings and slots, which are Akiko's.

use disc::cue::TrackKind;
use disc::{Disc, RAW_SECTOR, Track};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

/// What the drive calls itself in the reply to command 7 (fact AK5).
const NAME: &[u8; 18] = b"CHINON  O-658-2 24";
/// Samples of one channel in an audio sector.
const SAMPLES: usize = RAW_SECTOR / 4;
/// The lead-in's running time starts at 99:24:00 here, as the reference's does (fact AK6).
const LEAD_IN_FRAMES: u32 = (99 * 60 + 24) * 75;
/// Sectors a scan moves on for each one it plays. The real rate is not known (fact AK7).
const SCAN_STEP: i64 = 4;
/// The most answer bytes the drive holds: more are dropped, as nobody is taking them.
const MAX_OUT: usize = 1024;

/// Status bits of a reply (fact AK5).
mod status {
    /// The drive is ready (a disc's state is known).
    pub const READY: u8 = 0x01;
    pub const RUNNING: u8 = 0x02;
    pub const AUDIO: u8 = 0x08;
    /// The command is still being carried out; report 4 follows.
    pub const BUSY: u8 = 0x40;
    /// Refused because there is no disc to run.
    pub const NO_DISC: u8 = 0xF9;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Mode {
    Idle,
    /// Reading the table of contents over and over: the packet to send next.
    LeadIn(u32),
    /// Reading data: the next sector.
    Data(u32),
    /// Playing: the sector being heard, the one it ends before, sectors to move on by (negative when scanning back).
    Audio {
        lba: u32,
        end: u32,
        step: i64,
    },
}

/// The disc in the drive: its tracks are kept so that a position is looked up without taking the lock.
#[derive(Clone)]
struct Loaded {
    disc: Arc<Mutex<Disc>>,
    tracks: Vec<Track>,
    lead_out: u32,
}

impl Loaded {
    fn new(disc: Disc) -> Self {
        // a track with no sectors in the image (a truncated copy) is not on the disc
        let tracks = disc
            .tracks()
            .iter()
            .filter(|t| t.sectors > 0)
            .copied()
            .collect();
        let lead_out = disc.lead_out();
        Self {
            disc: Arc::new(Mutex::new(disc)),
            tracks,
            lead_out,
        }
    }

    fn read(&self, lba: u32, out: &mut [u8; RAW_SECTOR]) -> bool {
        // a reader that panicked leaves the file position unknown, and every read seeks first
        let mut disc = self.disc.lock().unwrap_or_else(PoisonError::into_inner);
        lba < self.lead_out && disc.read_raw(lba, out).is_ok()
    }

    fn track_at(&self, lba: u32) -> Option<&Track> {
        self.tracks.iter().rev().find(|t| t.pregap_lba <= lba)
    }

    fn id(&self) -> u32 {
        let mut h = crc32fast::Hasher::new();
        for t in &self.tracks {
            for v in [u32::from(t.number), t.start_lba, t.pregap_lba, t.sectors] {
                h.update(&v.to_le_bytes());
            }
        }
        h.update(&self.lead_out.to_le_bytes());
        h.finalize()
    }
}

/// `Drive::second_report` before the drive has been asked for its name.
const WAITING: u8 = 255;
const REPORT_LINES: u8 = 3;

#[derive(Clone, Serialize, Deserialize)]
pub struct Drive {
    #[serde(skip)]
    loaded: Option<Loaded>,
    /// The layout of the disc the state belongs to (0: none), set when a state is taken.
    disc_id: u32,
    mode: Mode,
    paused: bool,
    /// Sectors a second asked for: 75, or 150 with the double speed flag.
    double: bool,
    /// Bytes of a command not complete yet, and answers waiting to go out.
    command: Vec<u8>,
    out: VecDeque<u8>,
    /// The audio sector being heard, and the stereo sample that comes next (`SAMPLES`: none left).
    sound: Vec<u8>,
    at: u16,
    /// A sector of what is being played has started: the next one is a step on.
    begun: bool,
    /// The drive has reported the disc since power-on.
    greeted: bool,
    /// Scan lines until the drive reports the disc a second time after its first introduction (`WAITING`: it has not been asked yet).
    second_report: u8,
    /// A data read has just been started.
    read_started: bool,
    /// The position of an audio sector that started since it was last taken, for the subcode.
    started: Option<u32>,
}

impl Default for Drive {
    fn default() -> Self {
        Self {
            loaded: None,
            disc_id: 0,
            mode: Mode::Idle,
            paused: false,
            double: false,
            command: Vec::new(),
            out: VecDeque::new(),
            sound: vec![0; RAW_SECTOR],
            at: SAMPLES as u16,
            begun: false,
            greeted: false,
            second_report: WAITING,
            read_started: false,
            started: None,
        }
    }
}

fn bcd(v: u8) -> u8 {
    ((v / 10 % 10) << 4) | (v % 10)
}

fn from_bcd(v: u8) -> u32 {
    u32::from(v >> 4) * 10 + u32::from(v & 15)
}

/// Frames since 00:00:00 as three BCD bytes.
fn msf(frames: u32) -> [u8; 3] {
    [
        bcd((frames / 4500).min(99) as u8),
        bcd((frames / 75 % 60) as u8),
        bcd((frames % 75) as u8),
    ]
}

/// The sector three BCD bytes name; the two seconds before sector 0 count as sector 0.
fn lba_of(m: &[u8]) -> u32 {
    (from_bcd(m[0]) * 4500 + from_bcd(m[1]) * 75 + from_bcd(m[2])).saturating_sub(150)
}

/// Control and address nibbles of a track's Q channel (fact AK6).
fn control(kind: TrackKind) -> u8 {
    if kind == TrackKind::Audio { 0x01 } else { 0x41 }
}

/// Bytes of a command before its checksum, by its low nibble (the ROM driver's table, fact AK4).
fn command_len(first: u8) -> usize {
    match first & 15 {
        1 | 5 => 2,
        4 => 12,
        8 | 10 => 4,
        _ => 1,
    }
}

impl Drive {
    /// Puts a disc in, or takes it out; the drive stops and tells the machine.
    pub fn set_disc(&mut self, disc: Option<Disc>) {
        self.loaded = disc.map(Loaded::new);
        self.halt();
        if self.greeted {
            self.report_disc();
        }
    }

    #[must_use]
    pub fn has_disc(&self) -> bool {
        self.loaded.is_some()
    }

    /// The same drive as at power-on, its disc still in it.
    pub fn power_cycle(&mut self) {
        let loaded = self.loaded.take();
        *self = Self::default();
        self.loaded = loaded;
    }

    /// Sectors a second now.
    #[must_use]
    pub fn rate(&self) -> u32 {
        if self.double { 150 } else { 75 }
    }

    fn halt(&mut self) {
        self.mode = Mode::Idle;
        self.paused = false;
        self.at = SAMPLES as u16;
        self.begun = false;
        self.started = None;
    }

    /// Queues an answer with its checksum: all bytes add up to `$FF`.
    fn send(&mut self, bytes: &[u8]) {
        if self.out.len() + bytes.len() < MAX_OUT {
            self.out.extend(bytes);
            let sum = bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b));
            self.out.push_back(0xFF - sum);
        }
    }

    /// The door report: whether there is a disc.
    fn report_disc(&mut self) {
        self.send(&[0x0A, u8::from(self.has_disc())]);
    }

    /// A scan line has passed: the second door report after power-on comes by itself, `REPORT_LINES` after the drive said its name (fact AK5).
    pub fn line(&mut self) {
        if self.second_report == WAITING || self.second_report == 0 {
            return;
        }
        self.second_report -= 1;
        if self.second_report == 0 {
            self.report_disc();
        }
    }

    /// The next answer byte.
    pub fn take_out(&mut self) -> Option<u8> {
        self.out.pop_front()
    }

    #[must_use]
    pub fn has_out(&self) -> bool {
        !self.out.is_empty()
    }

    /// Takes one byte of a command and carries the command out with its last. True when a command has just been carried out.
    pub fn receive(&mut self, byte: u8) -> bool {
        self.command.push(byte);
        if self.command.len() <= command_len(self.command[0]) {
            return false;
        }
        let c = std::mem::take(&mut self.command);
        if !self.greeted {
            // the door report of a drive that has just been switched on waits for the first command (fact AK5)
            self.greeted = true;
            self.report_disc();
        }
        if c.iter().fold(0u8, |s, b| s.wrapping_add(*b)) == 0xFF {
            self.execute(&c);
        }
        true
    }

    /// The status of a drive that is not running a command.
    fn rest_status(&self) -> u8 {
        status::READY
            | match self.mode {
                Mode::Audio { .. } => status::AUDIO,
                _ => 0,
            }
    }

    fn execute(&mut self, c: &[u8]) {
        let tag = c[0];
        match tag & 15 {
            1 => {
                self.halt();
                self.send(&[tag, status::READY]);
            }
            2 => {
                let s = self.rest_status();
                if matches!(self.mode, Mode::Audio { .. }) {
                    self.paused = true;
                } else {
                    self.halt();
                }
                self.send(&[tag, s]);
            }
            3 => {
                self.paused = false;
                let s = if self.has_disc() {
                    self.rest_status()
                } else {
                    status::NO_DISC
                };
                self.send(&[tag, s]);
            }
            4 => self.play(tag, c),
            6 => {
                let q = self.position();
                let mut a = [0u8; 15];
                a[0] = tag;
                a[3..].copy_from_slice(&q);
                self.send(&a);
            }
            7 => {
                let mut a = [0u8; 20];
                a[0] = tag;
                a[1] = status::READY;
                a[2..].copy_from_slice(NAME);
                self.send(&a);
                if self.second_report == WAITING {
                    self.second_report = REPORT_LINES;
                }
            }
            // 5 is the front panel's light, which answers nothing; the others are not used by the ROM driver
            _ => {}
        }
    }

    /// Command 4: bytes 1-3 where, 4-6 up to where, 7 what (`$80` data, 3 lead-in, 4 and 8 scan), 8 bit 6 double speed.
    fn play(&mut self, tag: u8, c: &[u8]) {
        let Some(disc) = &self.loaded else {
            self.halt();
            self.send(&[tag, status::READY]);
            return;
        };
        let (from, to) = (lba_of(&c[1..4]), lba_of(&c[4..7]).min(disc.lead_out));
        self.halt();
        self.double = c[8] & 0x40 != 0;
        if c[7] & 0x80 != 0 {
            self.mode = Mode::Data(from);
            self.read_started = true;
            self.send(&[tag, status::RUNNING]);
        } else if c[7] & 3 == 3 {
            self.mode = Mode::LeadIn(0);
            self.send(&[tag, 0]);
        } else {
            self.mode = Mode::Audio {
                lba: from,
                end: to,
                step: match c[7] & 0x0C {
                    4 => SCAN_STEP,
                    8 => -SCAN_STEP,
                    _ => 1,
                },
            };
            self.send(&[tag, status::BUSY | status::RUNNING]);
            self.send(&[4, status::READY | status::RUNNING | status::AUDIO]);
        }
    }

    /// Report 4: the drive has come to the end of what it was told to play.
    fn ended(&mut self) {
        self.halt();
        self.send(&[4, status::READY]);
    }

    /// The Q channel where the head is: control, track, index, time in the track, zero, time on the disc (fact AK6); zeros when idle.
    fn position(&self) -> [u8; 12] {
        let lba = match self.mode {
            Mode::Data(lba) | Mode::Audio { lba, .. } => lba,
            _ => return [0; 12],
        };
        self.q(lba)
    }

    /// The Q channel of a sector (without its CRC).
    #[must_use]
    pub fn q(&self, lba: u32) -> [u8; 12] {
        let mut q = [0u8; 12];
        if let Some(t) = self.loaded.as_ref().and_then(|d| d.track_at(lba)) {
            // in the pregap (index 0) the track's time counts down to its start
            let index = u8::from(lba >= t.start_lba);
            q[0] = control(t.kind);
            q[1] = bcd(t.number);
            q[2] = index;
            q[3..6].copy_from_slice(&msf(lba.abs_diff(t.start_lba)));
            q[7..10].copy_from_slice(&msf(lba + 150));
        }
        q
    }

    /// One period of the drive at `rate()`: a lead-in packet goes out, or a data sector is in `sector` (true) when Akiko has room for it.
    pub fn period(&mut self, room: bool, sector: &mut [u8; RAW_SECTOR]) -> bool {
        if self.paused {
            return false;
        }
        match self.mode {
            Mode::LeadIn(n) => {
                if let Some(p) = self.lead_in(n) {
                    self.send(&p);
                }
                self.mode = Mode::LeadIn(n.wrapping_add(1) % (100 * 4500 - LEAD_IN_FRAMES));
                false
            }
            Mode::Data(lba) if room => {
                if self.loaded.as_ref().is_some_and(|d| d.read(lba, sector)) {
                    self.mode = Mode::Data(lba + 1);
                    true
                } else {
                    self.ended();
                    false
                }
            }
            _ => false,
        }
    }

    /// Packet `n` of the lead-in: first track, every track, last track, lead-out, each three times, then again (fact AK6).
    fn lead_in(&self, n: u32) -> Option<[u8; 15]> {
        let d = self.loaded.as_ref()?;
        let (first, last) = (d.tracks.first()?, d.tracks.last()?);
        let count = d.tracks.len() as u32 + 3;
        let entry = n / 3 % count;
        let (point, kind, at) = match entry {
            0 => (0xA0, last.kind, [bcd(first.number), 0, 0]),
            e if e == count - 2 => (0xA1, last.kind, [bcd(last.number), 0, 0]),
            e if e == count - 1 => (0xA2, last.kind, msf(d.lead_out + 150)),
            e => {
                let t = &d.tracks[e as usize - 1];
                (bcd(t.number), t.kind, msf(t.start_lba + 150))
            }
        };
        let now = msf(LEAD_IN_FRAMES + n);
        let mut p = [0u8; 15];
        p[..5].copy_from_slice(&[0x06, 0x0A, 0, control(kind), 0]);
        p[5] = point;
        p[6..9].copy_from_slice(&now);
        p[10..13].copy_from_slice(&at);
        Some(p)
    }

    /// The next stereo sample at 44.1 kHz; silence when nothing plays.
    pub fn sample(&mut self) -> (i16, i16) {
        if self.paused || !matches!(self.mode, Mode::Audio { .. }) {
            return (0, 0);
        }
        if usize::from(self.at) >= SAMPLES && !self.next_audio_sector() {
            return (0, 0);
        }
        let i = usize::from(self.at) * 4;
        self.at += 1;
        let s = &self.sound[i..i + 4];
        (
            i16::from_le_bytes([s[0], s[1]]),
            i16::from_le_bytes([s[2], s[3]]),
        )
    }

    /// Reads the sector to hear; false at the end.
    fn next_audio_sector(&mut self) -> bool {
        let Mode::Audio { lba, end, step } = self.mode else {
            return false;
        };
        let next = if self.begun {
            i64::from(lba) + step
        } else {
            i64::from(lba)
        };
        let over = if step < 0 {
            next < i64::from(end)
        } else {
            next >= i64::from(end)
        };
        let mut raw = [0u8; RAW_SECTOR];
        let ok = !over
            && next >= 0
            && self
                .loaded
                .as_ref()
                .is_some_and(|d| d.read(next as u32, &mut raw));
        if !ok {
            self.ended();
            return false;
        }
        let next = next as u32;
        let audio = self
            .loaded
            .as_ref()
            .and_then(|d| d.track_at(next))
            .is_some_and(|t| t.kind == TrackKind::Audio);
        if !audio {
            // a data track is not played as noise
            raw.fill(0);
        }
        self.sound.copy_from_slice(&raw);
        self.at = 0;
        self.begun = true;
        self.started = Some(next);
        self.mode = Mode::Audio {
            lba: next,
            end,
            step,
        };
        true
    }

    /// Whether a data read has been started since the last call: its sectors are numbered from 0.
    pub fn take_read_started(&mut self) -> bool {
        std::mem::take(&mut self.read_started)
    }

    /// The audio sector that has started since the last call, for its subcode.
    pub fn take_started(&mut self) -> Option<u32> {
        self.started.take()
    }

    /// Notes which disc the state is taken with.
    pub fn tag_state(&mut self) {
        self.disc_id = self.loaded.as_ref().map_or(0, Loaded::id);
    }

    /// Takes over the disc of the drive a state replaces.
    ///
    /// # Errors
    /// The state was made with another disc, or holds values a drive cannot have.
    pub fn adopt(&mut self, from: &Drive) -> Result<(), String> {
        let id = from.loaded.as_ref().map_or(0, Loaded::id);
        if id != self.disc_id {
            return Err("the save state was made with another disc in the drive".into());
        }
        let bound = 100 * 60 * 75;
        let bad = match self.mode {
            Mode::Idle => false,
            Mode::LeadIn(n) | Mode::Data(n) => n > bound,
            Mode::Audio { lba, end, step } => {
                lba > bound || end > bound || ![1, SCAN_STEP, -SCAN_STEP].contains(&step)
            }
        };
        if bad
            || self.sound.len() != RAW_SECTOR
            || usize::from(self.at) > SAMPLES
            || self.command.len() > 13
            || self.out.len() > MAX_OUT
            || self.started.is_some_and(|l| l > bound)
        {
            return Err("the CD drive's state is damaged".into());
        }
        self.loaded.clone_from(&from.loaded);
        Ok(())
    }
}
