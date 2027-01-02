//! Floppy drives and sector images for the disk interfaces with a Western Digital controller.
//!
//! An image is the sectors of a disk in file order. The controller works on the bytes of a turning track, so the track
//! under the head is laid out in full (gaps, marks, CRCs). A track that was written stays as written, so that a DOS that
//! checks its own format finds it; its sectors go into the image when a file is wanted.

use std::collections::BTreeMap;
use wd1770::{Floppy, crc_byte};

/// Bytes in a revolution: 300 rpm at 250 kbit/s.
const TRACK_BYTES: usize = 6250;
/// The index hole is under the sensor for about 4 ms.
const INDEX_BYTES: usize = 128;
/// The heads stop here whatever the image holds.
const LAST_CYLINDER: u8 = 85;
const SYNC: u16 = 0x1A1;

/// The order of the tracks in an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    /// Side 0 and side 1 of a cylinder together.
    Cylinders,
    /// All of side 0, then all of side 1.
    Sides,
}

/// How a disk is divided, and the file it came from.
#[derive(Debug, Clone)]
pub(crate) struct Image {
    extension: String,
    cylinders: u8,
    sides: u8,
    sectors: u8,
    /// Sector size code: 128 << code bytes.
    size: u8,
    first_sector: u8,
    order: Order,
    data: Vec<u8>,
}

const TRD_TRACK: usize = 16 * 256;
const SCL_MAGIC: &[u8] = b"SINCLAIR";
/// A TR-DOS directory: 128 entries of 16 bytes in sectors 1-8 of track 0, the disk's facts in sector 9.
const TRD_ENTRIES: usize = 128;
const TRD_INFO: usize = 8 * 256;

impl Image {
    pub(crate) fn new(extension: &str, bytes: &[u8]) -> Result<Self, String> {
        let image = match extension {
            "trd" => Self::trd("trd", bytes.to_vec())?,
            "scl" => Self::trd("scl", scl_to_trd(bytes)?)?,
            "mgt" | "img" => {
                let (cylinders, sides) = match bytes.len() / 5120 {
                    160 => (80, 2),
                    80 => (80, 1),
                    40 => (40, 1),
                    _ => return Err(size_error(extension, bytes.len(), "409600 or 819200")),
                };
                let order = if extension == "mgt" {
                    Order::Cylinders
                } else {
                    Order::Sides
                };
                Self::plain(extension, (cylinders, sides, 10), 2, 1, order, bytes)?
            }
            "opd" | "opu" => {
                let (cylinders, sides) = match bytes.len() / 4608 {
                    40 => (40, 1),
                    80 => (40, 2),
                    160 => (80, 2),
                    _ => {
                        return Err(size_error(
                            extension,
                            bytes.len(),
                            "184320, 368640 or 737280",
                        ));
                    }
                };
                Self::plain(
                    extension,
                    (cylinders, sides, 18),
                    1,
                    0,
                    Order::Cylinders,
                    bytes,
                )?
            }
            "d40" | "d80" => {
                let (cylinders, sides) = match bytes.len() / 4608 {
                    40 => (40, 1),
                    80 => (40, 2),
                    160 => (80, 2),
                    _ => {
                        return Err(size_error(
                            extension,
                            bytes.len(),
                            "184320, 368640 or 737280",
                        ));
                    }
                };
                Self::plain(
                    extension,
                    (cylinders, sides, 9),
                    2,
                    1,
                    Order::Cylinders,
                    bytes,
                )?
            }
            other => return Err(format!("no disk interface takes a .{other} file")),
        };
        Ok(image)
    }

    /// An image from its sectors, as a save state has them: an `.scl` is a TR-DOS disk by then.
    fn from_sectors(extension: &str, data: Vec<u8>) -> Result<Self, String> {
        let size = data.len();
        let image = if extension == "scl" {
            Self::trd("scl", data)?
        } else {
            Self::new(extension, &data)?
        };
        if image.data.len() != size {
            return Err("the state holds a disk of an impossible size".to_string());
        }
        Ok(image)
    }

    fn plain(
        extension: &str,
        (cylinders, sides, sectors): (u8, u8, u8),
        size: u8,
        first_sector: u8,
        order: Order,
        bytes: &[u8],
    ) -> Result<Self, String> {
        let image = Self {
            extension: extension.to_string(),
            cylinders,
            sides,
            sectors,
            size,
            first_sector,
            order,
            data: bytes.to_vec(),
        };
        if image.data.len() != image.track_len() * usize::from(cylinders) * usize::from(sides) {
            return Err(size_error(extension, bytes.len(), "whole tracks"));
        }
        Ok(image)
    }

    /// TR-DOS: the byte at 0xE3 of the information sector says how many tracks and sides; a file may end after its last used
    /// sector.
    fn trd(extension: &str, mut data: Vec<u8>) -> Result<Self, String> {
        if data.is_empty() || !data.len().is_multiple_of(256) || data.len() > TRD_TRACK * 172 {
            return Err(size_error(
                extension,
                data.len(),
                "a multiple of 256 up to 704512",
            ));
        }
        let (cylinders, sides) = match data.get(TRD_INFO + 0xE3) {
            Some(0x17) => (40, 2),
            Some(0x18) => (80, 1),
            Some(0x19) => (40, 1),
            _ => (80, 2),
        };
        let tracks = data.len().div_ceil(TRD_TRACK);
        let cylinders = cylinders.max(tracks.div_ceil(usize::from(sides)) as u8);
        data.resize(TRD_TRACK * usize::from(cylinders) * usize::from(sides), 0);
        Self::plain(
            extension,
            (cylinders, sides, 16),
            1,
            1,
            Order::Cylinders,
            &data,
        )
    }

    /// The image as a file of the kind it came from.
    fn to_file(&self) -> Vec<u8> {
        if self.extension == "scl" {
            trd_to_scl(&self.data)
        } else {
            self.data.clone()
        }
    }

    fn sector_len(&self) -> usize {
        128 << self.size
    }

    fn track_len(&self) -> usize {
        self.sector_len() * usize::from(self.sectors)
    }

    fn sector_at(&self, cylinder: u8, side: u8, sector: u8) -> Option<usize> {
        let index = sector.checked_sub(self.first_sector)?;
        if cylinder >= self.cylinders || side >= self.sides || index >= self.sectors {
            return None;
        }
        let track = match self.order {
            Order::Cylinders => usize::from(cylinder) * usize::from(self.sides) + usize::from(side),
            Order::Sides => usize::from(side) * usize::from(self.cylinders) + usize::from(cylinder),
        };
        Some(track * self.track_len() + usize::from(index) * self.sector_len())
    }

    /// The bytes of one revolution; sync marks have bit 8 set. A track the image does not have is unformatted.
    fn lay_out(&self, cylinder: u8, side: u8) -> Vec<u16> {
        let mut track = Vec::with_capacity(TRACK_BYTES);
        let fill = |track: &mut Vec<u16>, byte: u16, count: usize| {
            track.extend(std::iter::repeat_n(byte, count));
        };
        if cylinder >= self.cylinders || side >= self.sides {
            fill(&mut track, 0, TRACK_BYTES);
            return track;
        }
        let sectors = usize::from(self.sectors);
        let sector_bytes = 12 + 4 + 6 + 22 + 12 + 4 + self.sector_len() + 2;
        let gap = ((TRACK_BYTES - 32) / sectors)
            .saturating_sub(sector_bytes)
            .min(60);
        fill(&mut track, 0x4E, 32);
        for sector in 0..self.sectors {
            let id = [cylinder, 0, sector + self.first_sector, self.size];
            fill(&mut track, 0, 12);
            push_field(&mut track, 0xFE, &id);
            fill(&mut track, 0x4E, 22);
            fill(&mut track, 0, 12);
            let at = self
                .sector_at(cylinder, side, sector + self.first_sector)
                .expect("the cylinder and side were checked");
            push_field(&mut track, 0xFB, &self.data[at..at + self.sector_len()]);
            fill(&mut track, 0x4E, gap);
        }
        track.resize(TRACK_BYTES, 0x4E);
        track
    }

    /// Takes the sectors found on a written track into the image. Sectors the image has no place for are dropped.
    fn take(&mut self, cylinder: u8, side: u8, track: &[u16]) {
        let at = |i: usize| track[i % track.len()];
        let mark = |i: usize, what: u16| {
            at(i) == SYNC && at(i + 1) == SYNC && at(i + 2) == SYNC && at(i + 3) == what
        };
        for start in 0..track.len() {
            if !mark(start, 0xFE) {
                continue;
            }
            let (sector, size) = (at(start + 6) as u8, at(start + 7) as u8 & 3);
            let Some(place) = self.sector_at(cylinder, side, sector) else {
                continue;
            };
            if size != self.size {
                continue;
            }
            let Some(data) = (start + 10..start + 70).find(|&i| mark(i, 0xFB) || mark(i, 0xF8))
            else {
                continue;
            };
            for i in 0..self.sector_len() {
                self.data[place + i] = at(data + 4 + i) as u8;
            }
        }
    }
}

fn size_error(extension: &str, len: usize, expected: &str) -> String {
    format!(
        "a .{extension} image of {len} bytes is not a size this interface knows (expected {expected})"
    )
}

/// Three sync marks, the address mark, the bytes and their CRC.
fn push_field(track: &mut Vec<u16>, mark: u8, bytes: &[u8]) {
    track.extend([SYNC, SYNC, SYNC, u16::from(mark)]);
    let mut crc = [0xA1, 0xA1, 0xA1, mark].into_iter().fold(0xFFFF, crc_byte);
    for &b in bytes {
        crc = crc_byte(crc, b);
        track.push(u16::from(b));
    }
    track.extend(crc.to_be_bytes().map(u16::from));
}

/// An `.scl` file holds only the files: "SINCLAIR", their number, 14-byte headers (a directory entry without its place), the
/// contents, and a 32-bit sum. It becomes the 80-track disk TR-DOS would have after copying them.
fn scl_to_trd(scl: &[u8]) -> Result<Vec<u8>, String> {
    let short = || "the .scl file ends too early".to_string();
    if !scl.starts_with(SCL_MAGIC) {
        return Err("not an .scl file (it does not start with SINCLAIR)".to_string());
    }
    let count = usize::from(*scl.get(8).ok_or_else(short)?);
    let headers = scl.get(9..9 + count * 14).ok_or_else(short)?;
    let mut contents = &scl[9 + count * 14..];
    if count > TRD_ENTRIES {
        return Err(format!(
            "the .scl file has {count} files, a TR-DOS disk holds 128"
        ));
    }
    let mut disk = vec![0u8; TRD_TRACK * 160];
    let mut free = 16usize; // in sectors, from track 1
    for (i, header) in headers.chunks(14).enumerate() {
        let len = usize::from(header[13]);
        let bytes = contents.get(..len * 256).ok_or_else(short)?;
        contents = &contents[len * 256..];
        disk.get_mut(free * 256..(free + len) * 256)
            .ok_or("the files of the .scl do not fit a TR-DOS disk")?
            .copy_from_slice(bytes);
        disk[i * 16..i * 16 + 14].copy_from_slice(header);
        disk[i * 16 + 14] = (free % 16) as u8;
        disk[i * 16 + 15] = (free / 16) as u8;
        free += len;
    }
    let left = (2560 - free) as u16;
    let info = &mut disk[TRD_INFO..TRD_INFO + 256];
    info[0xE1] = (free % 16) as u8;
    info[0xE2] = (free / 16) as u8;
    info[0xE3] = 0x16;
    info[0xE4] = count as u8;
    info[0xE5..0xE7].copy_from_slice(&left.to_le_bytes());
    info[0xE7] = 0x10;
    info[0xEA..0xF3].fill(b' ');
    info[0xF5..0xFD].copy_from_slice(b"SCL     ");
    Ok(disk)
}

fn trd_to_scl(disk: &[u8]) -> Vec<u8> {
    let files: Vec<&[u8]> = disk[..TRD_INFO]
        .chunks(16)
        .take_while(|e| e[0] != 0)
        .filter(|e| e[0] != 1) // deleted
        .collect();
    let mut scl = SCL_MAGIC.to_vec();
    scl.push(files.len() as u8);
    for e in &files {
        scl.extend(&e[..14]);
    }
    for e in &files {
        let at = (usize::from(e[15]) * 16 + usize::from(e[14])) * 256;
        for i in 0..usize::from(e[13]) * 256 {
            scl.push(disk.get(at + i).copied().unwrap_or(0));
        }
    }
    let sum = scl
        .iter()
        .fold(0u32, |sum, &b| sum.wrapping_add(u32::from(b)));
    scl.extend(sum.to_le_bytes());
    scl
}

/// A track by cylinder and side.
type Place = (u8, u8);

#[derive(Clone, Default)]
struct Drive {
    cylinder: u8,
    image: Option<Image>,
    /// The tracks written since the disk was inserted.
    written: BTreeMap<Place, Vec<u16>>,
    modified: bool,
    /// The last track laid out from the image.
    cached: Option<(Place, Vec<u16>)>,
}

impl Drive {
    fn insert(&mut self, image: Option<Image>) {
        *self = Self {
            cylinder: self.cylinder,
            image,
            ..Self::default()
        };
    }

    /// The bytes of a track, `None` without a disk.
    fn track(&mut self, place: Place) -> Option<&[u16]> {
        if self.written.contains_key(&place) {
            return self.written.get(&place).map(Vec::as_slice);
        }
        if self.cached.as_ref().is_none_or(|(p, _)| *p != place) {
            self.cached = Some((place, self.image.as_ref()?.lay_out(place.0, place.1)));
        }
        self.cached.as_ref().map(|(_, bytes)| bytes.as_slice())
    }

    fn write(&mut self, place: Place, position: usize, byte: u16) {
        if !self.written.contains_key(&place) {
            let Some(track) = self.track(place).map(<[u16]>::to_vec) else {
                return;
            };
            self.written.insert(place, track);
        }
        if let Some(track) = self.written.get_mut(&place) {
            track[position] = byte;
            self.modified = true;
        }
    }
}

/// Up to four drives on one controller.
#[derive(Clone)]
pub(crate) struct Drives {
    drives: Vec<Drive>,
    selected: Option<usize>,
    side: u8,
    /// The motor line, for a controller without one.
    motor: bool,
    position: usize,
    index_count: u32,
}

/// The geometry follows from the extension and the size, so a state cannot hold an impossible one.
#[derive(serde::Serialize, serde::Deserialize)]
struct DiskState {
    extension: String,
    data: Vec<u8>,
    written: BTreeMap<Place, Vec<u16>>,
}

/// A drive's cylinder, and its disk once something was written to it.
#[derive(serde::Serialize, serde::Deserialize)]
struct DriveState {
    cylinder: u8,
    disk: Option<DiskState>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct DrivesState {
    drives: Vec<DriveState>,
    selected: Option<usize>,
    side: u8,
    motor: bool,
    position: usize,
    index_count: u32,
}

impl Drives {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            drives: vec![Drive::default(); count],
            selected: None,
            side: 0,
            motor: true,
            position: 0,
            index_count: 0,
        }
    }

    /// The selected drive (255: none), where its head is and how far the disk has turned.
    pub(crate) fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        let drive = self.selected.and_then(|d| self.drives.get(d));
        vec![
            ("drive", self.selected.map_or(255, |d| d as u64)),
            ("side", self.side.into()),
            ("motor_line", self.motor.into()),
            ("cylinder", drive.map_or(0, |d| d.cylinder.into())),
            ("disk_in", drive.is_some_and(|d| d.image.is_some()).into()),
            ("disk_changed", drive.is_some_and(|d| d.modified).into()),
            ("position", self.position as u64),
        ]
    }

    pub(crate) fn count(&self) -> usize {
        self.drives.len()
    }

    pub(crate) fn select(&mut self, drive: Option<usize>, side: u8) {
        self.selected = drive.filter(|&d| d < self.drives.len());
        self.side = side;
    }

    pub(crate) fn select_drive(&mut self, drive: Option<usize>) {
        self.select(drive, self.side);
    }

    pub(crate) fn set_side(&mut self, side: u8) {
        self.side = side;
    }

    pub(crate) fn set_motor(&mut self, on: bool) {
        self.motor = on;
    }

    pub(crate) fn insert(&mut self, drive: usize, image: Image) -> Result<(), String> {
        self.drives
            .get_mut(drive)
            .ok_or_else(|| format!("the interface has no drive {drive}"))?
            .insert(Some(image));
        Ok(())
    }

    pub(crate) fn eject(&mut self, drive: usize) {
        if let Some(slot) = self.drives.get_mut(drive) {
            slot.insert(None);
        }
    }

    /// The disk as a file, with everything written to it.
    pub(crate) fn file(&self, drive: usize) -> Option<Vec<u8>> {
        let slot = self.drives.get(drive)?;
        let mut image = slot.image.clone()?;
        for (&(cylinder, side), track) in &slot.written {
            image.take(cylinder, side, track);
        }
        Some(image.to_file())
    }

    pub(crate) fn modified(&self, drive: usize) -> bool {
        self.drives.get(drive).is_some_and(|d| d.modified)
    }

    pub(crate) fn mark_saved(&mut self, drive: usize) {
        if let Some(slot) = self.drives.get_mut(drive) {
            slot.modified = false;
        }
    }

    pub(crate) fn state(&self) -> DrivesState {
        DrivesState {
            drives: self
                .drives
                .iter()
                .map(|d| DriveState {
                    cylinder: d.cylinder,
                    disk: d
                        .image
                        .as_ref()
                        .filter(|_| !d.written.is_empty())
                        .map(|image| DiskState {
                            extension: image.extension.clone(),
                            data: image.data.clone(),
                            written: d.written.clone(),
                        }),
                })
                .collect(),
            selected: self.selected,
            side: self.side,
            motor: self.motor,
            position: self.position,
            index_count: self.index_count,
        }
    }

    pub(crate) fn restore(&mut self, state: DrivesState) -> Result<(), String> {
        // All of it is checked before any of it is used.
        let mut disks = Vec::new();
        for drive in state.drives {
            let disk = match drive.disk {
                Some(d) if d.written.values().any(|t| t.len() != TRACK_BYTES) => {
                    return Err("the state holds a track of an impossible length".to_string());
                }
                Some(d) => Some((Image::from_sectors(&d.extension, d.data)?, d.written)),
                None => None,
            };
            disks.push((drive.cylinder, disk));
        }
        for (slot, (cylinder, disk)) in self.drives.iter_mut().zip(disks) {
            if let Some((image, written)) = disk {
                slot.insert(Some(image));
                slot.written = written;
                slot.modified = true;
            } else {
                let image = slot.image.take();
                slot.insert(image);
            }
            slot.cylinder = cylinder.min(LAST_CYLINDER);
        }
        self.selected = state.selected.filter(|&d| d < self.drives.len());
        self.side = state.side & 1;
        self.motor = state.motor;
        self.position = state.position % TRACK_BYTES;
        self.index_count = state.index_count;
        Ok(())
    }

    fn drive(&self) -> Option<&Drive> {
        self.drives.get(self.selected?)
    }

    fn turn(&mut self, bytes: u64) {
        let position = self.position as u64 + bytes;
        self.index_count = self
            .index_count
            .wrapping_add((position / TRACK_BYTES as u64) as u32);
        self.position = (position % TRACK_BYTES as u64) as usize;
    }
}

impl Floppy for Drives {
    fn ready(&self) -> bool {
        self.motor && self.drive().is_some_and(|d| d.image.is_some())
    }

    fn index(&self) -> bool {
        self.ready() && self.position < INDEX_BYTES
    }

    fn index_count(&self) -> u32 {
        self.index_count
    }

    fn index_count_reset(&mut self) {
        self.index_count = 0;
    }

    fn rotate(&mut self, bytes: u64) {
        // Without a disk no index pulse comes.
        if self.ready() {
            self.turn(bytes);
        }
    }

    fn track0(&self) -> bool {
        self.drive().is_some_and(|d| d.cylinder == 0)
    }

    fn write_protect(&self) -> bool {
        false
    }

    fn seek_pulse(&mut self, inward: bool) {
        if let Some(drive) = self.selected {
            let cylinder = &mut self.drives[drive].cylinder;
            *cylinder = if inward {
                (*cylinder + 1).min(LAST_CYLINDER)
            } else {
                cylinder.saturating_sub(1)
            };
        }
    }

    fn read(&mut self) -> u16 {
        let (position, side) = (self.position, self.side);
        let mut byte = 0;
        if self.ready()
            && let Some(drive) = self.selected.map(|d| &mut self.drives[d])
            && let Some(track) = drive.track((drive.cylinder, side))
        {
            byte = track[position];
        }
        self.rotate(1);
        byte
    }

    fn write(&mut self, byte: u16) {
        if self.ready()
            && let Some(drive) = self.selected.map(|d| &mut self.drives[d])
        {
            drive.write((drive.cylinder, self.side), self.position, byte);
        }
        self.rotate(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_track_of_every_kind_survives_a_round_trip() {
        for (extension, len) in [
            ("trd", 655_360),
            ("mgt", 819_200),
            ("img", 819_200),
            ("opd", 184_320),
            ("opd", 737_280),
            ("d40", 368_640),
            ("d80", 737_280),
        ] {
            let mut bytes: Vec<u8> = (0..len).map(|i| (i * 7 + i / 251) as u8).collect();
            if extension == "trd" {
                bytes[TRD_INFO + 0xE3] = 0x16;
            }
            let image = Image::new(extension, &bytes).unwrap();
            let mut copy = image.clone();
            copy.data.fill(0);
            for cylinder in 0..image.cylinders {
                for side in 0..image.sides {
                    let track = image.lay_out(cylinder, side);
                    assert_eq!(track.len(), TRACK_BYTES);
                    copy.take(cylinder, side, &track);
                }
            }
            assert!(copy.data == bytes, "{extension} {len}");
        }
    }

    #[test]
    fn an_scl_becomes_a_disk_and_an_scl_again() {
        let mut scl = b"SINCLAIR\x02".to_vec();
        scl.extend(b"first   C\x00\x80\x00\x02\x02");
        scl.extend(b"second  B\x10\x00\x10\x00\x01");
        scl.extend(vec![0x11; 512]);
        scl.extend(vec![0x22; 256]);
        let sum: u32 = scl.iter().map(|&b| u32::from(b)).sum();
        scl.extend(sum.to_le_bytes());
        let image = Image::new("scl", &scl).unwrap();
        // The second file starts at track 1, sector 2.
        assert_eq!(image.data[16 + 14..32], [2, 1]);
        assert_eq!(image.data[18 * 256], 0x22);
        assert_eq!(image.to_file(), scl);
    }

    #[test]
    fn broken_images_are_refused() {
        for (extension, bytes) in [
            ("scl", b"SINCLAIR\x05abc".to_vec()),
            ("scl", b"nope".to_vec()),
            ("scl", Vec::new()),
            ("trd", vec![0; 100]),
            ("trd", Vec::new()),
            ("mgt", vec![0; 819_201]),
            ("opd", vec![0; 5]),
            ("d80", vec![0; 1]),
        ] {
            assert!(Image::new(extension, &bytes).is_err(), "{extension}");
        }
    }

    #[test]
    fn a_state_with_an_impossible_disk_is_refused() {
        let state = |extension: &str, data: usize, track: usize| DrivesState {
            drives: vec![DriveState {
                cylinder: 255,
                disk: Some(DiskState {
                    extension: extension.to_string(),
                    data: vec![0; data],
                    written: BTreeMap::from([((255, 255), vec![0; track])]),
                }),
            }],
            ..Drives::new(1).state()
        };
        for (extension, data, track) in [
            ("trd", 0, TRACK_BYTES),
            ("trd", 256, TRACK_BYTES),
            ("scl", 4096, TRACK_BYTES),
            ("mgt", 100, TRACK_BYTES),
            ("xyz", 655_360, TRACK_BYTES),
            ("trd", 655_360, 1),
        ] {
            assert!(
                Drives::new(1)
                    .restore(state(extension, data, track))
                    .is_err()
            );
        }
        for extension in ["trd", "scl"] {
            let mut drives = Drives::new(1);
            drives
                .restore(state(extension, 655_360, TRACK_BYTES))
                .unwrap();
            assert!(drives.file(0).is_some());
        }
    }
}
