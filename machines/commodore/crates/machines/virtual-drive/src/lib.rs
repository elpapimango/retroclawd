//! A disk drive without the drive: CBM DOS as the computer sees it over the
//! serial bus (channels, the command channel and its error messages), working
//! directly on a disk image. The machine answers the KERNAL's own serial
//! routines (`TALK`, `LISTEN`, `SECOND`, `TKSA`, `CIOUT`, `ACPTR`, `UNTLK`,
//! `UNLSN`) from here, so everything built on them works with no 1541 ROM:
//! `OPEN`/`GET#`/`INPUT#`/`PRINT#` on SEQ, PRG, USR and REL files, `VERIFY`,
//! `LOAD"$"`, direct access (`#`, `U1`, `U2`, `B-P`) and the error channel.
//!
//! Not modelled: anything that runs code in the drive (`M-E`, `U3`-`U8`; they
//! are accepted and do nothing, memory reads give zeros), and the "splat" entry
//! of a file still being written: a new file reaches the image when it is
//! closed, so a full disk is reported then and not at the byte that fills it.
//!
//! Messages, commands and the REL layout: Commodore 1541 User's Guide,
//! chapters 4-6 and appendix B/C/E.

mod files;
mod rel;

use cbm_dos::{Entry, FileKind, Image};
use serde::{Deserialize, Serialize};

use rel::RelFile;

/// `$90` bits as the KERNAL's serial routines set them.
pub const STATUS_EOI: u8 = 0x40;
pub const STATUS_READ_TIMEOUT: u8 = 0x02;

const COMMAND_CHANNEL: usize = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Channel {
    Read {
        data: Vec<u8>,
        at: usize,
    },
    Write {
        name: Vec<u8>,
        kind: u8,
        data: Vec<u8>,
        replace: bool,
    },
    Rel(RelFile),
    /// `#`: a sector buffer for the block commands. `length` is where a
    /// read ends (256, or what `B-R` found in the sector's first byte).
    Buffer {
        data: Vec<u8>,
        at: usize,
        length: usize,
    },
}

/// What the bytes the computer sends are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Listening {
    No,
    /// `LISTEN` seen, no secondary address yet.
    Waiting,
    /// `OPEN` (`$Fx`): the file name, or a command for channel 15.
    Name(u8),
    Data(u8),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualDrive {
    channels: Vec<Option<Channel>>,
    listening: Listening,
    talking: Option<u8>,
    incoming: Vec<u8>,
    message: Vec<u8>,
    message_at: usize,
    /// The last file opened for reading, which `LOAD"*"` repeats.
    last_name: Option<Vec<u8>>,
    /// The 1581's message and the other drives' differ in `73`.
    dos_version: String,
}

impl Default for VirtualDrive {
    fn default() -> Self {
        Self::new("CBM DOS V2.6 1541")
    }
}

/// An error message: number, text, track, sector.
type Message = (u8, &'static str, u8, u8);

const OK: Message = (0, " OK", 0, 0);
const SYNTAX: Message = (30, "SYNTAX ERROR", 0, 0);
const UNKNOWN_COMMAND: Message = (31, "SYNTAX ERROR", 0, 0);
const BAD_NAME: Message = (33, "SYNTAX ERROR", 0, 0);
const NO_NAME: Message = (34, "SYNTAX ERROR", 0, 0);
const NO_RECORD: Message = (50, "RECORD NOT PRESENT", 0, 0);
const RECORD_OVERFLOW: Message = (51, "OVERFLOW IN RECORD", 0, 0);
const NOT_OPEN: Message = (61, "FILE NOT OPEN", 0, 0);
const NOT_FOUND: Message = (62, "FILE NOT FOUND", 0, 0);
const EXISTS: Message = (63, "FILE EXISTS", 0, 0);
const TYPE_MISMATCH: Message = (64, "FILE TYPE MISMATCH", 0, 0);
const NO_CHANNEL: Message = (70, "NO CHANNEL", 0, 0);
const DISK_FULL: Message = (72, "DISK FULL", 0, 0);

fn illegal(track: u8, sector: u8) -> Message {
    (66, "ILLEGAL TRACK OR SECTOR", track, sector)
}

fn save_message(error: cbm_dos::SaveError) -> Message {
    match error {
        cbm_dos::SaveError::InvalidName => BAD_NAME,
        cbm_dos::SaveError::FileExists => EXISTS,
        cbm_dos::SaveError::DiskFull | cbm_dos::SaveError::DirectoryFull => DISK_FULL,
    }
}

impl VirtualDrive {
    /// A drive that names itself `version` in message 73.
    pub fn new(version: &str) -> Self {
        let mut drive = Self {
            channels: vec![None; 16],
            listening: Listening::No,
            talking: None,
            incoming: Vec::new(),
            message: Vec::new(),
            message_at: 0,
            last_name: None,
            dos_version: version.to_string(),
        };
        drive.power_on_message();
        drive
    }

    /// Whether a drive read from a save state holds together.
    pub fn is_valid(&self) -> bool {
        let channel = |n: u8| usize::from(n) <= COMMAND_CHANNEL;
        self.channels.len() == COMMAND_CHANNEL + 1
            && self.message_at < self.message.len()
            && self.talking.is_none_or(channel)
            && match self.listening {
                Listening::Name(n) | Listening::Data(n) => channel(n),
                _ => true,
            }
            && self.channels.iter().flatten().all(|c| match c {
                Channel::Read { data, at } => *at <= data.len(),
                Channel::Write { .. } => true,
                Channel::Rel(file) => file.is_valid(),
                Channel::Buffer { data, at, length } => {
                    data.len() == 256 && *at < 256 && (1..=256).contains(length)
                }
            })
    }

    fn power_on_message(&mut self) {
        self.message = format!("73,{},00,00\r", self.dos_version).into_bytes();
        self.message_at = 0;
    }

    fn report(&mut self, (number, text, track, sector): Message) {
        self.message = format!("{number:02},{text},{track:02},{sector:02}\r").into_bytes();
        self.message_at = 0;
    }

    /// The message waiting on the error channel, for the host's own reports.
    pub fn message(&self) -> String {
        String::from_utf8_lossy(&self.message)
            .trim_end()
            .to_string()
    }

    /// What a `SAVE` done outside the bus (the machine's fast trap) came to.
    pub fn report_save(&mut self, result: Result<(), cbm_dos::SaveError>) {
        self.report(result.map_or_else(save_message, |()| OK));
    }

    /// What a `LOAD` done outside the bus came to.
    pub fn report_load(&mut self, name: Option<&[u8]>) {
        match name {
            Some(name) => {
                self.last_name = Some(name.to_vec());
                self.report(OK);
            }
            None => self.report(NOT_FOUND),
        }
    }

    // --- the bus, one call for each KERNAL routine

    pub fn listen(&mut self) {
        self.talking = None;
        self.listening = Listening::Waiting;
        self.incoming.clear();
    }

    pub fn is_listening(&self) -> bool {
        self.listening != Listening::No
    }

    pub fn is_talking(&self) -> bool {
        self.talking.is_some()
    }

    /// The secondary address after `LISTEN`: `$6x` data, `$Ex` close, `$Fx` open.
    pub fn second<I: Image>(&mut self, image: &mut I, address: u8) -> bool {
        let channel = address & 0x0F;
        let mut changed = false;
        self.listening = match address & 0xF0 {
            0xF0 => Listening::Name(channel),
            0xE0 => {
                changed = self.close(image, channel);
                Listening::Waiting
            }
            _ => Listening::Data(channel),
        };
        self.incoming.clear();
        changed
    }

    pub fn receive(&mut self, byte: u8) {
        match self.listening {
            Listening::Name(_) => self.incoming.push(byte),
            Listening::Data(15) => self.incoming.push(byte),
            Listening::Data(channel) => match &mut self.channels[usize::from(channel)] {
                Some(Channel::Write { data, .. }) => data.push(byte),
                Some(Channel::Rel(_)) => self.incoming.push(byte),
                Some(Channel::Buffer { data, at, .. }) => {
                    data[*at] = byte;
                    *at = (*at + 1) & 0xFF;
                }
                _ => self.report(NOT_OPEN),
            },
            Listening::No | Listening::Waiting => {}
        }
    }

    /// `UNLSN`: a name or a command is complete. Returns whether the image changed.
    pub fn unlisten<I: Image>(&mut self, image: &mut I) -> bool {
        let state = std::mem::replace(&mut self.listening, Listening::No);
        let bytes = std::mem::take(&mut self.incoming);
        match state {
            Listening::Name(15) | Listening::Data(15) if bytes.is_empty() => false,
            Listening::Name(15) | Listening::Data(15) => self.command(image, &bytes),
            Listening::Name(channel) => self.open(image, channel, &bytes),
            Listening::Data(channel) if !bytes.is_empty() => {
                let Some(Channel::Rel(file)) = &mut self.channels[usize::from(channel)] else {
                    return false;
                };
                // A record that fits leaves the last message alone: the 50 of a `P` past the end is still there.
                match file.write_record(image, &bytes) {
                    rel::Written::Fits => {}
                    rel::Written::Overflow => self.report(RECORD_OVERFLOW),
                    rel::Written::DiskFull => self.report(DISK_FULL),
                }
                true
            }
            _ => false,
        }
    }

    pub fn talk(&mut self) {
        self.listening = Listening::No;
        self.talking = Some(0);
    }

    pub fn talk_second(&mut self, address: u8) {
        self.talking = Some(address & 0x0F);
    }

    pub fn untalk(&mut self) {
        self.talking = None;
    }

    /// The next byte for the computer and what the KERNAL adds to its status
    /// byte: end of file with the last byte, a read timeout when there is
    /// nothing to send.
    pub fn send(&mut self) -> (u8, u8) {
        let Some(channel) = self.talking.map(usize::from) else {
            return (0x0D, STATUS_READ_TIMEOUT);
        };
        if channel == COMMAND_CHANNEL {
            let byte = self.message[self.message_at];
            self.message_at += 1;
            if self.message_at == self.message.len() {
                self.report(OK);
                return (byte, STATUS_EOI);
            }
            return (byte, 0);
        }
        match &mut self.channels[channel] {
            Some(Channel::Read { data, at }) if *at < data.len() => {
                *at += 1;
                (
                    data[*at - 1],
                    if *at == data.len() { STATUS_EOI } else { 0 },
                )
            }
            Some(Channel::Buffer { data, at, length }) => {
                let byte = data[*at];
                *at += 1;
                if *at >= *length {
                    *at = 0;
                    return (byte, STATUS_EOI);
                }
                (byte, 0)
            }
            Some(Channel::Rel(file)) => match file.read() {
                Some((byte, last)) => (byte, if last { STATUS_EOI } else { 0 }),
                None => {
                    self.report(NO_RECORD);
                    (0x0D, STATUS_EOI)
                }
            },
            Some(Channel::Read { .. }) => (0x0D, STATUS_EOI | STATUS_READ_TIMEOUT),
            Some(Channel::Write { .. }) | None => (0x0D, STATUS_READ_TIMEOUT),
        }
    }

    // --- files

    /// Drops the drive's part of an exchange: nothing half open may reach
    /// another disk.
    pub fn disk_changed(&mut self) {
        self.channels.fill(None);
        self.last_name = None;
        self.report(OK);
    }

    fn open<I: Image>(&mut self, image: &mut I, channel: u8, name: &[u8]) -> bool {
        let mut changed = self.close(image, channel);
        let result = self.open_file(image, channel, name, &mut changed);
        self.report(result.err().unwrap_or(OK));
        changed
    }

    fn open_file<I: Image>(
        &mut self,
        image: &mut I,
        channel: u8,
        name: &[u8],
        changed: &mut bool,
    ) -> Result<(), Message> {
        let slot = usize::from(channel);
        if name.first() == Some(&b'#') {
            self.channels[slot] = Some(Channel::Buffer {
                data: vec![0; 256],
                at: 1,
                length: 256,
            });
            return Ok(());
        }
        if name.first() == Some(&b'$') {
            let data = if channel == 0 {
                files::listing(image, &name[1..])
            } else {
                files::raw_directory(image)
            };
            self.channels[slot] = Some(Channel::Read { data, at: 0 });
            return Ok(());
        }
        let request = files::Request::parse(name, channel)?;
        let entry = if request.name == b"*" {
            self.last_name
                .as_ref()
                .and_then(|last| cbm_dos::find(image, last))
                .or_else(|| files::find(image, b"*"))
        } else {
            files::find(image, &request.name)
        };
        if let Some(length) = request.record_length {
            let file = match entry {
                Some(entry) if entry.kind() == Some(FileKind::Rel) => {
                    RelFile::open(image, &entry).ok_or(TYPE_MISMATCH)?
                }
                Some(_) => return Err(TYPE_MISMATCH),
                None => {
                    // A length of 0 asks for a file that has to be there.
                    if length == 0 {
                        return Err(NOT_FOUND);
                    }
                    files::check_new_name(&request.name)?;
                    *changed = true;
                    RelFile::create(image, &request.name, length).ok_or(DISK_FULL)?
                }
            };
            self.channels[slot] = Some(Channel::Rel(file));
            return Ok(());
        }
        match request.mode {
            files::Mode::Read => {
                let entry = entry.ok_or(NOT_FOUND)?;
                if entry.kind() == Some(FileKind::Rel) {
                    let file = RelFile::open(image, &entry).ok_or(TYPE_MISMATCH)?;
                    self.channels[slot] = Some(Channel::Rel(file));
                    return Ok(());
                }
                if request.kind.is_some_and(|k| entry.kind() != Some(k)) {
                    return Err(TYPE_MISMATCH);
                }
                if !entry.is_closed() {
                    return Err((60, "WRITE FILE OPEN", 0, 0));
                }
                self.last_name = Some(entry.name_bytes().to_vec());
                let data = read_entry(image, &entry)?;
                self.channels[slot] = Some(Channel::Read { data, at: 0 });
            }
            files::Mode::Write => {
                files::check_new_name(&request.name)?;
                if entry.is_some() && !request.replace {
                    return Err(EXISTS);
                }
                self.channels[slot] = Some(Channel::Write {
                    name: request.name,
                    kind: request.kind.unwrap_or(FileKind::Seq).code(),
                    data: Vec::new(),
                    replace: request.replace,
                });
            }
            files::Mode::Append => {
                let entry = entry.ok_or(NOT_FOUND)?;
                let kind = entry.kind().filter(|&k| k != FileKind::Rel);
                let kind = kind.ok_or(TYPE_MISMATCH)?;
                self.channels[slot] = Some(Channel::Write {
                    name: entry.name_bytes().to_vec(),
                    kind: kind.code(),
                    data: read_entry(image, &entry)?,
                    replace: true,
                });
            }
        }
        Ok(())
    }

    /// Closes a channel (15 closes them all, as the DOS does). Returns whether the image changed.
    fn close<I: Image>(&mut self, image: &mut I, channel: u8) -> bool {
        if usize::from(channel) == COMMAND_CHANNEL {
            let changed = (0..COMMAND_CHANNEL as u8).fold(false, |c, n| self.close(image, n) | c);
            // Only an error is still there for whoever opens the channel again.
            if self.message.starts_with(b"01") || self.message.starts_with(b"73") {
                self.report(OK);
            }
            return changed;
        }
        match self.channels[usize::from(channel)].take() {
            Some(Channel::Write {
                name,
                kind,
                data,
                replace,
            }) => {
                let kind = FileKind::from_code(kind).unwrap_or(FileKind::Seq);
                // An empty file holds one carriage return, as the DOS leaves it.
                let data = if data.is_empty() { vec![0x0D] } else { data };
                let result = cbm_dos::save_file(image, &name, kind, &data, replace);
                self.report_save(result);
                result.is_ok()
            }
            _ => false,
        }
    }

    // --- the command channel

    fn command<I: Image>(&mut self, image: &mut I, line: &[u8]) -> bool {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b"M-R") {
            // The bytes come back on the error channel as they are.
            let count = usize::from(line.get(5).copied().unwrap_or(1).max(1));
            self.message = vec![0; count];
            self.message_at = 0;
            return false;
        }
        if let [b'U', b'9' | b'I' | b':' | b'J', rest @ ..] = line {
            // `UI+` and `UI-` only set the bus speed; the others are a reset.
            if matches!(rest, [b'+' | b'-', ..]) {
                self.report(OK);
            } else {
                self.channels.fill(None);
                self.power_on_message();
            }
            return false;
        }
        let mut changed = false;
        let result = self.run_command(image, line, &mut changed);
        self.report(result.unwrap_or_else(|error| error));
        changed
    }

    fn run_command<I: Image>(
        &mut self,
        image: &mut I,
        line: &[u8],
        changed: &mut bool,
    ) -> Result<Message, Message> {
        let Some(&first) = line.first() else {
            return Ok(OK);
        };
        let argument = line
            .iter()
            .position(|&b| b == b':')
            .map_or(&[][..], |at| &line[at + 1..]);
        match first {
            b'I' => {
                self.channels.fill(None);
                Ok(OK)
            }
            b'V' => {
                *changed = true;
                files::validate(image);
                Ok(OK)
            }
            b'N' => {
                if argument.is_empty() {
                    return Err(NO_NAME);
                }
                *changed = true;
                self.channels.fill(None);
                self.last_name = None;
                files::format(image, argument);
                Ok(OK)
            }
            b'S' => {
                if argument.is_empty() {
                    return Err(NO_NAME);
                }
                let count = files::scratch(image, argument);
                *changed |= count > 0;
                Ok((1, "FILES SCRATCHED", count, 0))
            }
            b'R' => {
                *changed = true;
                files::rename(image, argument).map(|()| OK)
            }
            b'C' => {
                *changed = true;
                files::copy(image, argument).map(|()| OK)
            }
            b'P' => {
                let channel = usize::from(line.get(1).copied().unwrap_or(0) & 0x0F);
                let at = |i: usize| line.get(i).copied();
                let record = u16::from_le_bytes([at(2).unwrap_or(1), at(3).unwrap_or(0)]);
                let Some(Channel::Rel(file)) = &mut self.channels[channel] else {
                    return Err(NO_CHANNEL);
                };
                if file.position(record.max(1), at(4).unwrap_or(1).max(1)) {
                    Ok(OK)
                } else {
                    Err(NO_RECORD)
                }
            }
            b'U' => match line.get(1) {
                Some(b'1' | b'A') => self.block(image, &line[2..], BlockOp::Read, changed),
                Some(b'2' | b'B') => self.block(image, &line[2..], BlockOp::Write, changed),
                Some(b'0' | b'3'..=b'8' | b'C'..=b'H') => Ok(OK),
                _ => Err(UNKNOWN_COMMAND),
            },
            b'B' => {
                let after = line.iter().position(|&b| b == b'-').ok_or(SYNTAX)?;
                let rest = line.get(after + 2..).unwrap_or(&[]);
                match line.get(after + 1) {
                    Some(b'R') => self.block(image, rest, BlockOp::ReadCounted, changed),
                    Some(b'W') => self.block(image, rest, BlockOp::WriteCounted, changed),
                    Some(b'P') => {
                        let [channel, at] = numbers(rest)?;
                        match self.channels.get_mut(usize::from(channel)) {
                            Some(Some(Channel::Buffer { at: pointer, .. })) => {
                                *pointer = usize::from(at);
                                Ok(OK)
                            }
                            _ => Err(NO_CHANNEL),
                        }
                    }
                    Some(b'A') => {
                        let [_, track, sector] = numbers(rest)?;
                        if sector >= image.sectors_per_track(track) {
                            return Err(illegal(track, sector));
                        }
                        if image.is_free(track, sector) {
                            *changed = true;
                            image.mark(track, sector, false);
                            return Ok(OK);
                        }
                        // Taken: the message names the next free one.
                        let (t, s) = files::next_free(image, track, sector).unwrap_or((0, 0));
                        Err((65, "NO BLOCK", t, s))
                    }
                    Some(b'F') => {
                        let [_, track, sector] = numbers(rest)?;
                        if sector >= image.sectors_per_track(track) {
                            return Err(illegal(track, sector));
                        }
                        *changed = true;
                        image.mark(track, sector, true);
                        Ok(OK)
                    }
                    _ => Ok(OK),
                }
            }
            b'M' => Ok(OK),
            _ => Err(UNKNOWN_COMMAND),
        }
    }

    fn block<I: Image>(
        &mut self,
        image: &mut I,
        arguments: &[u8],
        op: BlockOp,
        changed: &mut bool,
    ) -> Result<Message, Message> {
        let [channel, _drive, track, sector] = numbers(arguments)?;
        let Some(Some(Channel::Buffer { data, at, length })) =
            self.channels.get_mut(usize::from(channel))
        else {
            return Err(NO_CHANNEL);
        };
        match op {
            BlockOp::Read | BlockOp::ReadCounted => {
                let found = image.read(track, sector);
                *data = found.ok_or(illegal(track, sector))?.to_vec();
                (*at, *length) = match op {
                    BlockOp::ReadCounted => (1, usize::from(data[0]).max(1) + 1),
                    _ => (0, 256),
                };
                *length = (*length).min(256);
            }
            BlockOp::Write | BlockOp::WriteCounted => {
                if op == BlockOp::WriteCounted {
                    data[0] = (*at).saturating_sub(1) as u8;
                }
                let sector_data: &[u8; 256] = data[..].try_into().expect("a buffer is 256 bytes");
                if !image.write(track, sector, sector_data) {
                    return Err(illegal(track, sector));
                }
                *changed = true;
            }
        }
        Ok(OK)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockOp {
    Read,
    Write,
    ReadCounted,
    WriteCounted,
}

/// The decimal numbers of a block command, separated by spaces, commas, colons or cursor-right.
fn numbers<const N: usize>(text: &[u8]) -> Result<[u8; N], Message> {
    let mut found = text
        .split(|b| !b.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.iter()
                .fold(0u32, |n, d| n.saturating_mul(10) + u32::from(d - b'0'))
        });
    let mut out = [0u8; N];
    for value in &mut out {
        *value = u8::try_from(found.next().ok_or(SYNTAX)?).map_err(|_| SYNTAX)?;
    }
    Ok(out)
}

fn read_entry<I: Image>(image: &I, entry: &Entry) -> Result<Vec<u8>, Message> {
    cbm_dos::read_file(image, entry).map_err(|_| (71, "DIR ERROR", entry.first.0, entry.first.1))
}

#[cfg(test)]
mod tests;
