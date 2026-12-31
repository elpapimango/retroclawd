//! Relative files: fixed-length records found through side sectors.
//!
//! The directory slot holds the first side sector (bytes 21-22) and the record
//! length (byte 23). A side sector is: link to the next one, its number, the
//! record length, the places of all six side sectors of the group, then 120
//! links to data sectors. A 1581 puts a super side sector in front (`$FE` in
//! byte 2, then the first side sector of up to 126 groups).

use std::collections::HashSet;

use cbm_dos::{Entry, FileKind, Image};
use serde::{Deserialize, Serialize};

use crate::files::allocate;

const PAYLOAD: usize = 254;
const LINKS: usize = 120;
const SIDES: usize = 6;
const SUPER_MARK: u8 = 0xFE;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelFile {
    length: usize,
    /// All records, one after another.
    data: Vec<u8>,
    blocks: Vec<(u8, u8)>,
    side_sectors: Vec<(u8, u8)>,
    super_sector: Option<(u8, u8)>,
    dir_sector: (u8, u8),
    slot: usize,
    /// The record and the byte in it the next access starts at.
    record: usize,
    offset: usize,
}

pub enum Written {
    Fits,
    Overflow,
    DiskFull,
}

fn slot_bytes<I: Image>(image: &I, entry: &Entry) -> [u8; 32] {
    let (track, sector) = entry.dir_sector;
    let data = image.read(track, sector).unwrap_or([0; 256]);
    let at = entry.slot * 32;
    data[at..at + 32].try_into().expect("a slot is 32 bytes")
}

pub fn side_sectors_start<I: Image>(image: &I, entry: &Entry) -> (u8, u8) {
    let slot = slot_bytes(image, entry);
    (slot[21], slot[22])
}

/// The first side sector of each group behind a super side sector.
pub fn super_groups<I: Image>(image: &I, entry: &Entry) -> Vec<(u8, u8)> {
    let start = side_sectors_start(image, entry);
    match image.read(start.0, start.1) {
        Some(data) if data[2] == SUPER_MARK => pairs(&data[3..255]),
        _ => Vec::new(),
    }
}

fn pairs(bytes: &[u8]) -> Vec<(u8, u8)> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .take_while(|p| p.0 != 0)
        .collect()
}

fn uses_super_sector<I: Image>(image: &I) -> bool {
    image.directory_track() == 40
}

impl RelFile {
    pub fn open<I: Image>(image: &I, entry: &Entry) -> Option<RelFile> {
        let slot = slot_bytes(image, entry);
        let length = usize::from(slot[23]);
        if length == 0 || length > PAYLOAD {
            return None;
        }
        let mut blocks = Vec::new();
        let mut seen = HashSet::new();
        let mut data = Vec::new();
        let mut at = entry.first;
        while at.0 != 0 && seen.insert(at) {
            let sector = image.read(at.0, at.1)?;
            blocks.push(at);
            let end = if sector[0] == 0 {
                usize::from(sector[1]).max(1)
            } else {
                255
            };
            data.extend_from_slice(&sector[2..=end]);
            at = (sector[0], sector[1]);
        }
        data.truncate(data.len() / length * length);
        let start = (slot[21], slot[22]);
        let groups = super_groups(image, entry);
        let super_sector = (!groups.is_empty()).then_some(start);
        let starts = if groups.is_empty() {
            vec![start]
        } else {
            groups
        };
        let mut side_sectors = Vec::new();
        for mut side in starts {
            while side.0 != 0 && seen.insert(side) {
                let sector = image.read(side.0, side.1)?;
                side_sectors.push(side);
                side = (sector[0], sector[1]);
            }
        }
        // One side sector for every 120 data sectors, or the disk is damaged.
        if blocks.is_empty() || side_sectors.len() != blocks.len().div_ceil(LINKS) {
            return None;
        }
        Some(RelFile {
            length,
            data,
            blocks,
            side_sectors,
            super_sector,
            dir_sector: entry.dir_sector,
            slot: entry.slot,
            record: 0,
            offset: 0,
        })
    }

    /// A new file: one data sector of empty records, as the DOS makes it.
    pub fn create<I: Image>(image: &mut I, name: &[u8], length: u8) -> Option<RelFile> {
        if length == 0 || usize::from(length) > PAYLOAD {
            return None;
        }
        // An ordinary file takes the directory slot; its one sector becomes the first data sector.
        cbm_dos::save_file(image, name, FileKind::Rel, &[0xFF], false).ok()?;
        let entry = cbm_dos::find(image, name)?;
        let mut file = RelFile {
            length: usize::from(length),
            data: Vec::new(),
            blocks: vec![entry.first],
            side_sectors: Vec::new(),
            super_sector: None,
            dir_sector: entry.dir_sector,
            slot: entry.slot,
            record: 0,
            offset: 0,
        };
        if file.grow(image, 1) {
            return Some(file);
        }
        let _ = cbm_dos::scratch(image, name);
        None
    }

    /// Whether a file read from a save state holds together.
    pub fn is_valid(&self) -> bool {
        (1..=PAYLOAD).contains(&self.length)
            && self.data.len().is_multiple_of(self.length)
            && self.data.len() <= self.blocks.len() * PAYLOAD
            && !self.blocks.is_empty()
            && self.blocks.len() <= usize::from(u16::MAX)
            && self.side_sectors.len() == self.blocks.len().div_ceil(LINKS)
            && self.slot < 8
            && self.offset < self.length
            && self.record <= usize::from(u16::MAX)
    }

    fn records(&self) -> usize {
        self.data.len() / self.length
    }

    /// `P`: record and byte from 1. False when the record is not there yet (writing to it makes it).
    pub fn position(&mut self, record: u16, byte: u8) -> bool {
        self.record = usize::from(record) - 1;
        self.offset = (usize::from(byte) - 1).min(self.length - 1);
        self.record < self.records()
    }

    /// The next byte and whether it is the record's last: a record ends at its last byte that is not zero.
    pub fn read(&mut self) -> Option<(u8, bool)> {
        let start = self.record * self.length;
        let record = self.data.get(start..start + self.length)?;
        let used = record.iter().rposition(|&b| b != 0).map_or(1, |i| i + 1);
        let byte = record[self.offset];
        self.offset += 1;
        let last = self.offset >= used;
        if last {
            self.record += 1;
            self.offset = 0;
        }
        Some((byte, last))
    }

    /// One `PRINT#`: the rest of the record is cleared, and the next access is to the next record.
    pub fn write_record<I: Image>(&mut self, image: &mut I, bytes: &[u8]) -> Written {
        if self.record >= self.records() && !self.grow(image, self.record + 1) {
            return Written::DiskFull;
        }
        let room = self.length - self.offset;
        let taken = bytes.len().min(room);
        let start = self.record * self.length;
        let from = start + self.offset;
        self.data[from..start + self.length].fill(0);
        self.data[from..from + taken].copy_from_slice(&bytes[..taken]);
        self.store_blocks(image, from / PAYLOAD, (start + self.length - 1) / PAYLOAD);
        self.record += 1;
        self.offset = 0;
        if bytes.len() > room {
            Written::Overflow
        } else {
            Written::Fits
        }
    }

    /// Makes room for `records` records and fills up the last data sector with empty ones.
    fn grow<I: Image>(&mut self, image: &mut I, records: usize) -> bool {
        let backup = image.clone();
        let old = self.clone();
        let blocks = (records * self.length).div_ceil(PAYLOAD);
        let ok = (|| {
            while self.blocks.len() < blocks {
                let next = allocate(image, self.blocks.last().copied())?;
                self.blocks.push(next);
            }
            let sides = self.blocks.len().div_ceil(LINKS);
            if uses_super_sector(image) {
                if self.super_sector.is_none() {
                    self.super_sector = Some(allocate(image, self.blocks.last().copied())?);
                }
            } else if sides > SIDES {
                return None;
            }
            while self.side_sectors.len() < sides {
                let next = allocate(image, self.blocks.last().copied())?;
                self.side_sectors.push(next);
            }
            Some(())
        })();
        if ok.is_none() {
            *image = backup;
            *self = old;
            return false;
        }
        let count = (self.blocks.len() * PAYLOAD / self.length).max(records);
        while self.records() < count {
            self.data.push(0xFF);
            self.data.resize(self.data.len() + self.length - 1, 0);
        }
        let first = (old.data.len() / PAYLOAD).min(self.blocks.len() - 1);
        self.store_blocks(image, first.saturating_sub(1), self.blocks.len() - 1);
        self.store_side_sectors(image);
        true
    }

    fn store_blocks<I: Image>(&self, image: &mut I, from: usize, to: usize) {
        for i in from..=to.min(self.blocks.len() - 1) {
            let rest = &self.data[(i * PAYLOAD).min(self.data.len())..];
            let part = &rest[..rest.len().min(PAYLOAD)];
            let mut sector = [0u8; 256];
            sector[2..2 + part.len()].copy_from_slice(part);
            (sector[0], sector[1]) = match self.blocks.get(i + 1) {
                Some(&next) => next,
                None => (0, part.len() as u8 + 1),
            };
            let (t, s) = self.blocks[i];
            image.write(t, s, &sector);
        }
    }

    fn store_side_sectors<I: Image>(&self, image: &mut I) {
        for (i, &(track, side)) in self.side_sectors.iter().enumerate() {
            let group = i / SIDES * SIDES;
            let in_group = &self.side_sectors[group..self.side_sectors.len().min(group + SIDES)];
            let links = &self.blocks[i * LINKS..self.blocks.len().min((i + 1) * LINKS)];
            let mut sector = [0u8; 256];
            (sector[0], sector[1]) = match in_group.get(i - group + 1) {
                Some(&next) => next,
                None => (0, 15 + 2 * links.len() as u8),
            };
            sector[2] = (i - group) as u8;
            sector[3] = self.length as u8;
            for (n, &(t, s)) in in_group.iter().enumerate() {
                (sector[4 + 2 * n], sector[5 + 2 * n]) = (t, s);
            }
            for (n, &(t, s)) in links.iter().enumerate() {
                (sector[16 + 2 * n], sector[17 + 2 * n]) = (t, s);
            }
            image.write(track, side, &sector);
        }
        if let Some((track, place)) = self.super_sector {
            let mut sector = [0u8; 256];
            (sector[0], sector[1]) = self.side_sectors[0];
            sector[2] = SUPER_MARK;
            for (n, &(t, s)) in self.side_sectors.iter().step_by(SIDES).enumerate() {
                (sector[3 + 2 * n], sector[4 + 2 * n]) = (t, s);
            }
            image.write(track, place, &sector);
        }
        let (track, sector) = self.dir_sector;
        if let Some(mut data) = image.read(track, sector) {
            let slot = &mut data[self.slot * 32..][..32];
            (slot[21], slot[22]) = self.super_sector.unwrap_or(self.side_sectors[0]);
            slot[23] = self.length as u8;
            let used = self.blocks.len()
                + self.side_sectors.len()
                + usize::from(self.super_sector.is_some());
            slot[30..32].copy_from_slice(&(used as u16).to_le_bytes());
            image.write(track, sector, &data);
        }
    }
}
