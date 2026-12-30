//! File names, directory listings and the commands that work on whole files.

use cbm_dos::{Entry, FileKind, Image, matches_pattern};

use crate::{BAD_NAME, EXISTS, Message, NO_NAME, NOT_FOUND, SYNTAX, TYPE_MISMATCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Read,
    Write,
    Append,
}

/// An `OPEN` name taken apart: `[@][0]:NAME[,type][,mode]`.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub name: Vec<u8>,
    pub kind: Option<FileKind>,
    pub mode: Mode,
    pub replace: bool,
    /// `,L,` and the record length: a relative file.
    pub record_length: Option<u8>,
}

impl Request {
    pub fn parse(text: &[u8], channel: u8) -> Result<Request, Message> {
        let replace = text.first() == Some(&b'@');
        let text = &text[usize::from(replace)..];
        let (name, rest) = match text.iter().position(|&b| b == b',') {
            Some(at) => (&text[..at], Some(&text[at + 1..])),
            None => (text, None),
        };
        let name = without_drive(name);
        if name.is_empty() {
            return Err(NO_NAME);
        }
        // Channels 0 and 1 are the KERNAL's LOAD and SAVE.
        let mut request = Request {
            name: name.to_vec(),
            kind: (channel < 2).then_some(FileKind::Prg),
            mode: if channel == 1 {
                Mode::Write
            } else {
                Mode::Read
            },
            replace,
            record_length: None,
        };
        let Some(rest) = rest else {
            return Ok(request);
        };
        if rest.first() == Some(&b'L') {
            // The length is a raw byte, which may itself be a comma.
            request.record_length = Some(rest.get(2).copied().unwrap_or(0));
            return Ok(request);
        }
        for part in rest.split(|&b| b == b',') {
            match part.first() {
                Some(b'S') => request.kind = Some(FileKind::Seq),
                Some(b'P') => request.kind = Some(FileKind::Prg),
                Some(b'U') => request.kind = Some(FileKind::Usr),
                Some(b'R') => request.mode = Mode::Read,
                Some(b'W') => request.mode = Mode::Write,
                Some(b'A') => request.mode = Mode::Append,
                _ => return Err(SYNTAX),
            }
        }
        Ok(request)
    }
}

/// The name behind an optional `0:` or `:`.
fn without_drive(name: &[u8]) -> &[u8] {
    match name {
        [b'0', b':', rest @ ..] | [b':', rest @ ..] => rest,
        _ => name,
    }
}

pub fn check_new_name(name: &[u8]) -> Result<(), Message> {
    let bad = name.is_empty()
        || name.len() > cbm_dos::NAME_LEN
        || name.iter().any(|b| matches!(b, b'*' | b'?'));
    if bad { Err(BAD_NAME) } else { Ok(()) }
}

pub fn find<I: Image>(image: &I, pattern: &[u8]) -> Option<Entry> {
    cbm_dos::directory(image)
        .into_iter()
        .find(|e| matches_pattern(pattern, e.name_bytes()))
}

/// Where the disk name, id and DOS type stand: the 1581 has its own header sector.
fn header<I: Image>(image: &I) -> (u8, usize) {
    match image.directory_track() {
        40 => (40, 0x04),
        track => (track, 0x90),
    }
}

/// The directory as the BASIC program `LOAD"$",8` brings in.
pub fn listing<I: Image>(image: &I, filter: &[u8]) -> Vec<u8> {
    let filter = without_drive(filter);
    let filter = filter.strip_prefix(b"0").unwrap_or(filter);
    let (patterns, kind) = match filter.iter().position(|&b| b == b'=') {
        Some(at) => (&filter[..at], filter.get(at + 1).copied()),
        None => (filter, None),
    };
    let mut out = vec![0x01, 0x04];
    let mut line = |number: u16, text: &[u8]| {
        out.extend_from_slice(&[1, 1]);
        out.extend_from_slice(&number.to_le_bytes());
        out.extend_from_slice(text);
        out.push(0);
    };
    let (track, at) = header(image);
    let sector = image.read(track, 0).unwrap_or([0; 256]);
    let shown = |b: u8| if b == 0xA0 { b' ' } else { b };
    let mut title = vec![0x12, b'"'];
    title.extend(sector[at..at + 16].iter().map(|&b| shown(b)));
    title.extend_from_slice(b"\" ");
    title.extend(sector[at + 18..at + 23].iter().map(|&b| shown(b)));
    line(0, &title);
    for entry in cbm_dos::directory(image) {
        let name = entry.name_bytes();
        let listed = patterns.is_empty()
            || patterns
                .split(|&b| b == b',')
                .any(|p| matches_pattern(without_drive(p), name));
        let kind_name = entry.kind().map_or("???", FileKind::name);
        if !listed || kind.is_some_and(|k| kind_name.as_bytes()[0] != k) {
            continue;
        }
        let mut text =
            vec![b' '; 3usize.saturating_sub(entry.blocks.checked_ilog10().unwrap_or(0) as usize)];
        text.push(b'"');
        text.extend_from_slice(name);
        text.push(b'"');
        text.extend(std::iter::repeat_n(b' ', cbm_dos::NAME_LEN - name.len()));
        text.push(if entry.is_closed() { b' ' } else { b'*' });
        text.extend_from_slice(kind_name.as_bytes());
        text.push(if entry.is_locked() { b'<' } else { b' ' });
        text.push(b' ');
        line(entry.blocks, &text);
    }
    let mut last = b"BLOCKS FREE.".to_vec();
    last.extend_from_slice(&[b' '; 13]);
    line(cbm_dos::free_blocks(image) as u16, &last);
    out.extend_from_slice(&[0, 0]);
    out
}

/// `$` on another channel than 0: the header and directory sectors as they are.
pub fn raw_directory<I: Image>(image: &I) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut track, mut sector) = (header(image).0, 0);
    let mut next = Some(image.directory_start());
    for _ in 0..256 {
        let Some(data) = image.read(track, sector) else {
            break;
        };
        out.extend_from_slice(&data[2..]);
        (track, sector) = next.take().unwrap_or((data[0], data[1]));
        if track == 0 {
            break;
        }
    }
    out
}

/// Every sector an entry uses, side sectors included.
fn sectors_of<I: Image>(image: &I, entry: &Entry) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut follow = |mut at: (u8, u8)| {
        while at.0 != 0 && !out.contains(&at) {
            let Some(data) = image.read(at.0, at.1) else {
                break;
            };
            out.push(at);
            at = (data[0], data[1]);
        }
    };
    follow(entry.first);
    if entry.kind() == Some(FileKind::Rel) {
        follow(crate::rel::side_sectors_start(image, entry));
        for group in crate::rel::super_groups(image, entry) {
            follow(group);
        }
    }
    out
}

fn mark_whole_disk<I: Image>(image: &mut I, free: bool) {
    for track in 1..=u8::MAX {
        for sector in 0..image.sectors_per_track(track) {
            image.mark(track, sector, free);
        }
    }
}

fn mark_system<I: Image>(image: &mut I) {
    for (track, sector) in image.system_sectors() {
        image.mark(track, sector, false);
    }
    // The directory's own chain.
    let mut at = image.directory_start();
    for _ in 0..256 {
        let Some(data) = image.read(at.0, at.1) else {
            break;
        };
        image.mark(at.0, at.1, false);
        at = (data[0], data[1]);
        if at.0 == 0 {
            break;
        }
    }
}

/// `V`: the BAM is made again from the directory; files left open are dropped.
pub fn validate<I: Image>(image: &mut I) {
    let entries = cbm_dos::directory(image);
    mark_whole_disk(image, true);
    mark_system(image);
    for entry in entries {
        if entry.is_closed() {
            for (track, sector) in sectors_of(image, &entry) {
                image.mark(track, sector, false);
            }
        } else {
            clear_slot(image, &entry);
        }
    }
}

fn clear_slot<I: Image>(image: &mut I, entry: &Entry) {
    let (track, sector) = entry.dir_sector;
    if let Some(mut data) = image.read(track, sector) {
        data[entry.slot * 32 + 2] = 0;
        image.write(track, sector, &data);
    }
}

/// `N:name[,id]`: an empty directory and BAM; with an id every sector is cleared too.
pub fn format<I: Image>(image: &mut I, argument: &[u8]) {
    let (name, id) = match argument.iter().position(|&b| b == b',') {
        Some(at) => (&argument[..at], Some(&argument[at + 1..])),
        None => (argument, None),
    };
    let (header_track, at) = header(image);
    let system = image.system_sectors();
    if id.is_some() {
        // What the 1541's DOS leaves in every sector it formats.
        let mut filler = [u8::from(header_track != 40); 256];
        for track in 1..=u8::MAX {
            // The first track is written before the buffer's first byte is spoilt.
            filler[0] = if track == 1 { 0 } else { filler[1] * 0x4B };
            for sector in 0..image.sectors_per_track(track) {
                if !system.contains(&(track, sector)) {
                    image.write(track, sector, &filler);
                }
            }
        }
    }
    mark_whole_disk(image, true);
    let start = image.directory_start();
    let mut empty = [0u8; 256];
    empty[1] = 0xFF;
    image.write(start.0, start.1, &empty);
    mark_system(image);
    if let Some(mut data) = image.read(header_track, 0) {
        let id_now = [data[at + 18], data[at + 19]];
        data[at..at + 27].fill(0xA0);
        data[at + 18..at + 20].copy_from_slice(&id_now);
        // The DOS version, and the format letter behind the link to the directory: `2A` on a 1541, `3D` on a 1581.
        let version = if header_track == 40 { *b"3D" } else { *b"2A" };
        data[at + 21..at + 23].copy_from_slice(&version);
        data[..3].copy_from_slice(&[start.0, start.1, version[1]]);
        for (to, &from) in data[at..at + 16].iter_mut().zip(name) {
            *to = from;
        }
        if let Some(id) = id {
            for (to, &from) in data[at + 18..at + 20].iter_mut().zip(id) {
                *to = from;
            }
        }
        image.write(header_track, 0, &data);
    }
}

/// `S:pattern[,pattern...]`: how many files went.
pub fn scratch<I: Image>(image: &mut I, argument: &[u8]) -> u8 {
    let mut count = 0u8;
    for pattern in argument.split(|&b| b == b',') {
        let pattern = without_drive(pattern);
        for entry in cbm_dos::directory(image) {
            if entry.is_locked() || !matches_pattern(pattern, entry.name_bytes()) {
                continue;
            }
            for (track, sector) in sectors_of(image, &entry) {
                image.mark(track, sector, true);
            }
            clear_slot(image, &entry);
            count = count.saturating_add(1);
        }
    }
    count
}

fn split_assignment(argument: &[u8]) -> Result<(&[u8], &[u8]), Message> {
    let at = argument.iter().position(|&b| b == b'=').ok_or(SYNTAX)?;
    let new = without_drive(&argument[..at]);
    check_new_name(new)?;
    Ok((new, &argument[at + 1..]))
}

/// `R:new=old`.
pub fn rename<I: Image>(image: &mut I, argument: &[u8]) -> Result<(), Message> {
    let (new, old) = split_assignment(argument)?;
    cbm_dos::rename(image, without_drive(old), new).map_err(|error| match error {
        cbm_dos::FsError::Exists => EXISTS,
        cbm_dos::FsError::InvalidName => BAD_NAME,
        _ => NOT_FOUND,
    })
}

/// `C:new=old[,old...]`: a copy, or several files one after another.
pub fn copy<I: Image>(image: &mut I, argument: &[u8]) -> Result<(), Message> {
    let (new, sources) = split_assignment(argument)?;
    let mut data = Vec::new();
    let mut kind = None;
    for source in sources.split(|&b| b == b',') {
        let entry = find(image, without_drive(source)).ok_or(NOT_FOUND)?;
        let this = entry.kind().filter(|&k| k != FileKind::Rel);
        kind = kind.or(Some(this.ok_or(TYPE_MISMATCH)?));
        data.extend(crate::read_entry(image, &entry)?);
    }
    let kind = kind.unwrap_or(FileKind::Seq);
    cbm_dos::save_file(image, new, kind, &data, false).map_err(crate::save_message)
}

/// The next free sector from (track, sector) on, for `B-A`.
pub fn next_free<I: Image>(image: &I, track: u8, sector: u8) -> Option<(u8, u8)> {
    let directory = image.directory_track();
    (track..=u8::MAX)
        .filter(|&t| t != directory)
        .flat_map(|t| (0..image.sectors_per_track(t)).map(move |s| (t, s)))
        .find(|&(t, s)| (t, s) > (track, sector) && image.is_free(t, s))
}

/// Takes a free sector for file data, on the file's last track first.
pub fn allocate<I: Image>(image: &mut I, previous: Option<(u8, u8)>) -> Option<(u8, u8)> {
    let mut tracks = image.allocation_order();
    if let Some((track, _)) = previous {
        tracks.retain(|&t| t != track);
        tracks.insert(0, track);
    }
    for track in tracks {
        let count = image.sectors_per_track(track);
        if count == 0 {
            continue;
        }
        let start = match previous {
            Some((t, s)) if t == track => s + image.file_interleave(),
            _ => 0,
        };
        for step in 0..count {
            let sector = (start + step) % count;
            if image.is_free(track, sector) {
                image.mark(track, sector, false);
                return Some((track, sector));
            }
        }
    }
    None
}
