//! An MFM track as the bytes under the head: built from a list of sectors and read back into one.

use wd1770::{CRC_AFTER_DAM, CRC_AFTER_IDAM, crc_byte};

/// Bytes in one revolution: 250 kbit/s at 300 RPM.
pub(crate) const TRACK_BYTES: usize = 6250;

/// One sector: its ID field (cylinder, head, number, size code) and its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sector {
    pub id: [u8; 4],
    pub data: Vec<u8>,
    pub deleted: bool,
}

/// The bytes of a track and which of them are sync marks.
#[derive(Clone)]
pub(crate) struct Track {
    pub raw: Vec<u8>,
    pub sync: Vec<bool>,
}

impl Track {
    pub fn blank() -> Self {
        Self {
            raw: vec![0x4E; TRACK_BYTES],
            sync: vec![false; TRACK_BYTES],
        }
    }

    pub fn build(sectors: &[Sector]) -> Self {
        // Everything of a sector but the gap behind it.
        let used: usize = sectors.iter().map(|s| 62 + s.data.len()).sum();
        let room = TRACK_BYTES.saturating_sub(32 + used);
        let gap = (room / sectors.len().max(1)).min(35);
        let mut out: Vec<(u8, bool)> = vec![(0x4E, false); 32];
        fn mark(out: &mut Vec<(u8, bool)>, mark: u8, mut crc: u16, bytes: &[u8]) {
            out.extend([(0, false); 12]);
            out.extend([(0xA1, true); 3]);
            out.push((mark, false));
            for &byte in bytes {
                out.push((byte, false));
                crc = crc_byte(crc, byte);
            }
            out.extend(crc.to_be_bytes().map(|byte| (byte, false)));
        }
        for sector in sectors {
            mark(&mut out, 0xFE, CRC_AFTER_IDAM, &sector.id);
            out.extend([(0x4E, false); 22]);
            // The CRC covers the mark, and a deleted sector has another one.
            let (byte, crc) = match sector.deleted {
                true => (0xF8, crc_after(0xF8)),
                false => (0xFB, CRC_AFTER_DAM),
            };
            mark(&mut out, byte, crc, &sector.data);
            out.extend(std::iter::repeat_n((0x4E, false), gap));
        }
        out.resize(TRACK_BYTES, (0x4E, false));
        let (raw, sync) = out.into_iter().unzip();
        Self { raw, sync }
    }

    /// The sectors that read without an error, in the order they pass.
    pub fn sectors(&self) -> Vec<Sector> {
        let n = self.raw.len();
        let at = |i: usize| (self.raw[i % n], self.sync[i % n]);
        // Behind the sync marks at `i`, if there are any.
        let after_sync = |i: usize| {
            let count = (0..16).take_while(|&k| at(i + k) == (0xA1, true)).count();
            (count >= 2).then_some(i + count)
        };
        let good = |start: usize, len: usize, crc: u16| {
            (0..len + 2).fold(crc, |crc, k| crc_byte(crc, at(start + k).0)) == 0
        };
        let mut found = Vec::new();
        let mut i = 0;
        while i < n {
            let Some(id_at) = after_sync(i) else {
                i += 1;
                continue;
            };
            i = id_at;
            if at(id_at).0 != 0xFE || !good(id_at + 1, 4, CRC_AFTER_IDAM) {
                continue;
            }
            let id = [1, 2, 3, 4].map(|k| at(id_at + k).0);
            // The data field follows within the next few dozen bytes.
            let Some(data_at) = (id_at + 7..id_at + 67).find_map(after_sync) else {
                continue;
            };
            let mark = at(data_at).0;
            let length = 128usize << (id[3] & 3);
            if matches!(mark, 0xF8 | 0xFB) && good(data_at + 1, length, crc_after(mark)) {
                found.push(Sector {
                    id,
                    data: (0..length).map(|k| at(data_at + 1 + k).0).collect(),
                    deleted: mark == 0xF8,
                });
                i = data_at + length;
            }
        }
        found
    }
}

fn crc_after(mark: u8) -> u16 {
    [0xA1, 0xA1, 0xA1, mark].into_iter().fold(0xFFFF, crc_byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_reads_back_as_it_was_built() {
        assert_eq!(crc_after(0xFB), CRC_AFTER_DAM);
        for (count, code) in [(16, 1), (10, 2), (9, 2), (5, 3), (26, 0)] {
            let sector = |n: u8| Sector {
                id: [7, 1, n, code],
                data: (0..128usize << code).map(|k| (k * 3) as u8 ^ n).collect(),
                deleted: n == 3,
            };
            let sectors: Vec<Sector> = (0..count).map(sector).collect();
            let mut track = Track::build(&sectors);
            assert_eq!(track.raw.len(), TRACK_BYTES);
            assert_eq!(track.sectors(), sectors);
            let at = track.sync.iter().rposition(|&sync| sync).unwrap();
            track.raw[at + 20] ^= 1;
            assert_eq!(track.sectors().len(), sectors.len() - 1, "a bad CRC");
        }
    }
}
