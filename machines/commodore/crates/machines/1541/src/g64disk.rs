//! A `.g64` image as the drive sees it: the raw GCR bytes of every half track, so that copy-protected layouts (half
//! tracks, odd sector numbers, non-standard gaps and headers) reach the DOS and the game's own loader as they are, and
//! whatever the write head lays down goes back into the same kind of file.
//!
//! The container (as VICE writes it): `GCR-1541`, a version byte, the number of half tracks, the largest track size
//! (`u16`), a table of `u32` file offsets (0 = nothing on that half track), a table of `u32` speed zones, and at each
//! offset a `u16` length and the track's bytes. A speed value above 3 is the offset of a table with one zone for every
//! group of bytes; such tracks are read at the zone the drive's program selects.

use std::collections::BTreeMap;

const MAGIC: &[u8; 8] = b"GCR-1541";
const MAX_HALF_TRACKS: usize = 84;
const NIB_TRACK: usize = 0x2000;
/// What VICE gives every track in the file.
const TRACK_SPACE: usize = 7928;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct G64Disk {
    /// By half track (0 = track 1, 1 = track 1.5): the bytes and the speed zone.
    tracks: BTreeMap<u16, (Vec<u8>, u8)>,
}

impl G64Disk {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.get(..8) != Some(MAGIC) {
            return Err("not a .g64 image (no GCR-1541 mark)".to_string());
        }
        let word = |at: usize| -> Option<u32> {
            Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
        };
        let count = usize::from(*bytes.get(9).ok_or("the .g64 header is cut short")?);
        if count > MAX_HALF_TRACKS {
            return Err(format!("a .g64 with {count} half tracks"));
        }
        let mut tracks = BTreeMap::new();
        for half_track in 0..count {
            let cut = || format!("the .g64 is cut short at half track {half_track}");
            let at = word(12 + half_track * 4).ok_or_else(cut)? as usize;
            let speed = word(12 + (count + half_track) * 4).ok_or_else(cut)?;
            if at == 0 {
                continue;
            }
            let length = bytes.get(at..at + 2).ok_or_else(cut)?;
            let length = usize::from(u16::from_le_bytes([length[0], length[1]]));
            let data = bytes.get(at + 2..at + 2 + length).ok_or_else(cut)?;
            if !data.is_empty() {
                let zone = u8::try_from(speed).ok().filter(|z| *z < 4).unwrap_or(3);
                tracks.insert(half_track as u16, (data.to_vec(), zone));
            }
        }
        if tracks.is_empty() {
            return Err("the .g64 holds no tracks".to_string());
        }
        Ok(Self { tracks })
    }

    /// Reads a `.nib` image (nibtools): what a real drive read off each track in a little more than one turn.
    ///
    /// The layout, from nibtools' own reader: `MNIB-1541-RAW`, a version byte, and from byte 16 two bytes per stored
    /// track (its number in half tracks, 2 = track 1; the speed zone in the low two bits) up to a zero; from byte 256
    /// the tracks, 8192 bytes each, in the order of that table.
    pub fn parse_nib(bytes: &[u8]) -> Result<Self, String> {
        if bytes.get(..13) != Some(b"MNIB-1541-RAW") || bytes.len() < 0x100 {
            return Err("not a .nib image (no MNIB-1541-RAW mark)".to_string());
        }
        let mut tracks = BTreeMap::new();
        let entries = bytes[0x10..0x100].as_chunks::<2>().0.iter();
        for (n, entry) in entries.take_while(|entry| entry[0] != 0).enumerate() {
            let at = 0x100 + n * NIB_TRACK;
            let data = bytes
                .get(at..at + NIB_TRACK)
                .ok_or_else(|| format!("the .nib is cut short at its track {}", n + 1))?;
            let half_track = u16::from(entry[0])
                .checked_sub(2)
                .filter(|h| usize::from(*h) < MAX_HALF_TRACKS)
                .ok_or_else(|| format!("a .nib with half track {}", entry[0]))?;
            let zone = entry[1] & 3;
            tracks.insert(half_track, (one_turn(data, zone).to_vec(), zone));
        }
        if tracks.is_empty() {
            return Err("the .nib holds no tracks".to_string());
        }
        Ok(Self { tracks })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let space = self
            .tracks
            .values()
            .map(|(t, _)| t.len())
            .max()
            .unwrap_or(0);
        let space = space.max(TRACK_SPACE);
        let mut out = MAGIC.to_vec();
        out.extend([0, MAX_HALF_TRACKS as u8]);
        out.extend((space as u16).to_le_bytes());
        let first = 12 + MAX_HALF_TRACKS * 8;
        let mut at = first;
        for half_track in 0..MAX_HALF_TRACKS as u16 {
            let offset = if self.tracks.contains_key(&half_track) {
                at += space + 2;
                at - space - 2
            } else {
                0
            };
            out.extend((offset as u32).to_le_bytes());
        }
        for half_track in 0..MAX_HALF_TRACKS as u16 {
            let zone = self.tracks.get(&half_track).map_or(0, |(_, zone)| *zone);
            out.extend(u32::from(zone).to_le_bytes());
        }
        for (data, _) in self.tracks.values() {
            out.extend((data.len() as u16).to_le_bytes());
            out.extend(data);
            out.extend(std::iter::repeat_n(0u8, space - data.len()));
        }
        out
    }

    pub fn track(&self, half_track: u16) -> Option<&[u8]> {
        self.tracks.get(&half_track).map(|(data, _)| &data[..])
    }

    pub(crate) fn set_track(&mut self, half_track: u16, data: Vec<u8>, zone: u8) {
        self.tracks.insert(half_track, (data, zone));
    }
}

/// Cuts a `.nib` track to one turn: the length, within 3 % of the zone's, after which the bytes repeat best. A track
/// that never repeats (unformatted, or nothing but sync) gets the nominal length.
fn one_turn(data: &[u8], zone: u8) -> &[u8] {
    let nominal = [6250usize, 6666, 7142, 7692][usize::from(zone)];
    let margin = nominal * 3 / 100;
    let same = |length: usize| {
        let overlap = (NIB_TRACK - length).min(1000);
        let same = (0..overlap)
            .filter(|&i| data[i] == data[i + length])
            .count();
        (same * 1000 / overlap, usize::MAX - length.abs_diff(nominal))
    };
    let best = (nominal - margin..=nominal + margin)
        .max_by_key(|&length| same(length))
        .unwrap_or(nominal);
    let length = if same(best).0 >= 700 { best } else { nominal };
    &data[..length]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_with_half_tracks_survives_a_round_trip_and_a_cut_file_is_an_error() {
        let mut disk = G64Disk {
            tracks: BTreeMap::new(),
        };
        disk.set_track(0, vec![0xFF; 7692], 3);
        disk.set_track(35, vec![0x55; 7141], 2);
        disk.set_track(83, vec![0x12; 8100], 0);
        let bytes = disk.to_bytes();
        assert_eq!(G64Disk::parse(&bytes), Ok(disk));
        assert!(G64Disk::parse(&bytes[..bytes.len() - 9]).is_err());
        assert!(G64Disk::parse(&bytes[..100]).is_err());
        assert!(G64Disk::parse(b"not one").is_err());
    }

    #[test]
    fn a_nib_track_is_cut_to_one_turn() {
        // Two tracks of different bytes, read from any angle for longer than a turn.
        let noise = |seed: u32, length: usize| -> Vec<u8> {
            let mut x = seed;
            (0..length)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x >> 24) as u8
                })
                .collect()
        };
        let (first, last) = (noise(1, 7650), noise(2, 6290));
        let mut nib = b"MNIB-1541-RAW\x03\0\0".to_vec();
        nib.extend([2, 3, 70, 0x40]);
        nib.resize(0x100, 0);
        for track in [&first, &last] {
            nib.extend(track.iter().cycle().take(NIB_TRACK));
        }
        let disk = G64Disk::parse_nib(&nib).unwrap();
        assert_eq!(disk.track(0), Some(&first[..]));
        assert_eq!(disk.track(68), Some(&last[..]));
        assert!(G64Disk::parse_nib(&nib[..nib.len() - 1]).is_err());
    }
}
