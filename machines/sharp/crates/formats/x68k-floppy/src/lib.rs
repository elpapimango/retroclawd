//! X68000 floppy images: sectors with their ID fields, read from `.xdf` / `.hdm` / `.2hd` (a plain sector dump), `.dim` (DIFC) and
//! `.d88`, and written back in the format they came in.
//!
//! Every byte of a file is untrusted: sizes are checked before anything is allocated, and the errors say what is wrong.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const MAX_CYLINDERS: usize = 85;
/// Sectors a track may have: more than fit on one, of the smallest size.
pub const MAX_SECTORS: usize = 96;
const DIM_HEADER: usize = 256;
const DIM_SIGNATURE: &[u8; 13] = b"DIFC HEADER  ";
const DIM_SIGNATURE_AT: usize = 0xAB;
const DIM_TRACKS: usize = 170;
const D88_HEADER: usize = 0x2B0;
const D88_TRACKS: usize = 164;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sector {
    pub c: u8,
    pub h: u8,
    pub r: u8,
    pub n: u8,
    /// A deleted data address mark.
    pub deleted: bool,
    /// The data field has a CRC error.
    pub bad: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Xdf,
    Dim,
    D88,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Floppy {
    /// Two per cylinder: head 0, head 1; the sectors in the order they pass the head.
    tracks: Vec<Vec<Sector>>,
    pub write_protected: bool,
    format: Format,
    /// The file's own header, given back on a save (DIM: 256 bytes, D88: the first 32).
    header: Vec<u8>,
}

/// Sectors a track, size code and tracks of a plain geometry, and the first sector's number.
#[derive(Clone, Copy)]
struct Geometry {
    sectors: u8,
    n: u8,
    tracks: usize,
}

impl Geometry {
    fn track_len(self) -> usize {
        usize::from(self.sectors) * (128 << self.n)
    }
}

/// The DIM media types (byte 0): 2HD, 2HS, 2HC, 2HDE and 2HQ.
fn dim_geometry(media: u8) -> Option<Geometry> {
    let g = |sectors, n, tracks| Some(Geometry { sectors, n, tracks });
    match media {
        0 => g(8, 3, 154),
        1 | 3 => g(9, 3, 160),
        2 => g(15, 2, 160),
        9 => g(18, 2, 160),
        _ => None,
    }
}

/// The sector number in the ID field: 2HS and 2HDE disks number their sectors apart from an ordinary disk's.
fn dim_sector_id(media: u8, track: usize, s: u8) -> (u8, u8, u8) {
    let (c, h) = ((track / 2) as u8, (track % 2) as u8);
    match media {
        1 if track == 0 && s == 0 => (c, h, 1),
        1 => (c, h, s + 10),
        3 => (c, h + if track == 0 && s == 0 { 0 } else { 128 }, s + 1),
        _ => (c, h, s + 1),
    }
}

fn plain_track(media: u8, g: Geometry, track: usize, bytes: &[u8]) -> Vec<Sector> {
    let size = 128usize << g.n;
    (0..g.sectors)
        .map(|s| {
            let (c, h, r) = dim_sector_id(media, track, s);
            let at = usize::from(s) * size;
            Sector {
                c,
                h,
                r,
                n: g.n,
                deleted: false,
                bad: false,
                data: bytes[at..at + size].to_vec(),
            }
        })
        .collect()
}

impl Floppy {
    /// An unformatted disk, saved as `.xdf`.
    #[must_use]
    pub fn unformatted() -> Self {
        Self {
            tracks: vec![Vec::new(); 2 * MAX_CYLINDERS],
            write_protected: false,
            format: Format::Xdf,
            header: Vec::new(),
        }
    }

    /// Recognises the image by its signature, its name and its size.
    ///
    /// # Errors
    /// What is wrong with the file.
    pub fn parse(name: Option<&str>, data: &[u8]) -> Result<Self, String> {
        let ext = name
            .and_then(|n| n.rsplit_once('.'))
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        if data.get(DIM_SIGNATURE_AT..DIM_SIGNATURE_AT + 13) == Some(DIM_SIGNATURE) {
            Self::from_dim(data)
        } else if ext == "dim" {
            Err("not a DIM image: it has no DIFC HEADER signature".into())
        } else if matches!(ext.as_str(), "d88" | "88d" | "d68") {
            Self::from_d88(data)
        } else {
            Self::from_plain(data)
        }
    }

    fn from_plain(data: &[u8]) -> Result<Self, String> {
        let media = [0u8, 1, 2, 9]
            .into_iter()
            .find(|&m| dim_geometry(m).is_some_and(|g| g.track_len() * g.tracks == data.len()))
            .ok_or_else(|| {
                format!(
                    "{} bytes is no X68000 floppy size (a 2HD disk is 1261568 bytes)",
                    data.len()
                )
            })?;
        let g = dim_geometry(media).ok_or("no such medium")?;
        let mut f = Self::unformatted();
        for (t, bytes) in data.chunks_exact(g.track_len()).enumerate() {
            f.tracks[t] = plain_track(media, g, t, bytes);
        }
        Ok(f)
    }

    fn from_dim(data: &[u8]) -> Result<Self, String> {
        if data.len() < DIM_HEADER {
            return Err("the DIM image is shorter than its header".into());
        }
        let media = data[0];
        let g =
            dim_geometry(media).ok_or_else(|| format!("DIM medium type {media} is not known"))?;
        let mut f = Self::unformatted();
        f.format = Format::Dim;
        f.header = data[..DIM_HEADER].to_vec();
        let mut at = DIM_HEADER;
        for t in 0..DIM_TRACKS {
            if data[1 + t] == 0 {
                // a track the maker of the image found empty: formatted, all $E5
                if t < g.tracks {
                    f.tracks[t] = plain_track(media, g, t, &vec![0xE5; g.track_len()]);
                }
                continue;
            }
            let Some(bytes) = data.get(at..at + g.track_len()) else {
                return Err(format!("the DIM image is cut short in track {t}"));
            };
            f.tracks[t] = plain_track(media, g, t, bytes);
            at += g.track_len();
        }
        Ok(f)
    }

    fn from_d88(data: &[u8]) -> Result<Self, String> {
        let long = |at: usize| -> Option<usize> {
            let b = data.get(at..at + 4)?;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        if data.len() < D88_HEADER {
            return Err("the D88 image is shorter than its header".into());
        }
        let mut f = Self::unformatted();
        f.format = Format::D88;
        f.header = data[..0x20].to_vec();
        f.write_protected = data[0x1A] != 0;
        // tracks that overlap could make a small file a huge disk
        let mut total = 0;
        for (t, place) in f.tracks.iter_mut().enumerate().take(D88_TRACKS) {
            let mut at = long(0x20 + 4 * t).unwrap_or(0);
            if at == 0 {
                continue;
            }
            let cut = || format!("the D88 image is cut short in track {t}");
            let mut left = 1usize;
            let mut track = Vec::new();
            while left > 0 {
                let h = data.get(at..at + 16).ok_or_else(cut)?;
                let count = usize::from(u16::from_le_bytes([h[4], h[5]]));
                if track.is_empty() {
                    left = count.min(64);
                    if left == 0 {
                        break;
                    }
                }
                let size = usize::from(u16::from_le_bytes([h[14], h[15]]));
                let body = data.get(at + 16..at + 16 + size).ok_or_else(cut)?;
                total += size;
                if total > data.len() {
                    return Err(format!("the D88 image's tracks overlap (track {t})"));
                }
                track.push(Sector {
                    c: h[0],
                    h: h[1],
                    r: h[2],
                    n: h[3],
                    deleted: h[7] != 0,
                    bad: h[8] != 0,
                    data: body.to_vec(),
                });
                at += 16 + size;
                left -= 1;
            }
            *place = track;
        }
        Ok(f)
    }

    /// Whether a deserialized disk is one this crate could have made.
    #[must_use]
    pub fn valid(&self) -> bool {
        let header = match self.format {
            Format::Xdf => self.header.is_empty(),
            Format::Dim => self.header.len() == DIM_HEADER,
            Format::D88 => self.header.len() == 0x20,
        };
        header
            && self.tracks.len() == 2 * MAX_CYLINDERS
            && self.tracks.iter().all(|t| t.len() <= MAX_SECTORS)
    }

    #[must_use]
    pub fn track(&self, cylinder: usize, head: usize) -> &[Sector] {
        self.tracks
            .get(cylinder * 2 + head)
            .map_or(&[], Vec::as_slice)
    }

    pub fn track_mut(&mut self, cylinder: usize, head: usize) -> Option<&mut Vec<Sector>> {
        self.tracks.get_mut(cylinder * 2 + head)
    }

    /// The disk as a file of the format it came from.
    ///
    /// # Errors
    /// A track that a sector dump cannot hold (another number or size of sectors than the format's).
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        match self.format {
            Format::D88 => Ok(self.to_d88()),
            Format::Dim => self.to_dim(),
            Format::Xdf => self.to_plain(),
        }
    }

    fn flat(&self, media: u8, g: Geometry, t: usize, out: &mut Vec<u8>) -> Result<(), String> {
        for s in 0..g.sectors {
            let (c, h, r) = dim_sector_id(media, t, s);
            let found = self.tracks[t]
                .iter()
                .find(|x| (x.c, x.h, x.r, x.n) == (c, h, r, g.n) && x.data.len() == 128 << g.n)
                .ok_or_else(|| {
                    format!(
                        "track {t} was formatted in a way this image format cannot hold (no sector {r}); use a .d88 disk"
                    )
                })?;
            out.extend_from_slice(&found.data);
        }
        Ok(())
    }

    fn to_plain(&self) -> Result<Vec<u8>, String> {
        let first = self.tracks.iter().flatten().next();
        let media = match (
            first.map(|s| s.n),
            self.tracks.iter().map(Vec::len).max().unwrap_or(0),
        ) {
            (Some(3), 9) => 1,
            (Some(2), 15) => 2,
            (Some(2), 18) => 9,
            _ => 0,
        };
        let g = dim_geometry(media).ok_or("no such medium")?;
        let mut out = Vec::with_capacity(g.track_len() * g.tracks);
        for t in 0..g.tracks {
            self.flat(media, g, t, &mut out)?;
        }
        Ok(out)
    }

    fn to_dim(&self) -> Result<Vec<u8>, String> {
        let media = self.header[0];
        let g = dim_geometry(media).ok_or("no such medium")?;
        let mut out = self.header.clone();
        for t in 0..DIM_TRACKS {
            let keep = !self.tracks[t].is_empty();
            out[1 + t] = u8::from(keep);
            if keep {
                self.flat(media, g, t, &mut out)?;
            }
        }
        Ok(out)
    }

    fn to_d88(&self) -> Vec<u8> {
        let mut out = self.header.clone();
        out.resize(D88_HEADER, 0);
        for t in 0..D88_TRACKS {
            let track = &self.tracks[t];
            if track.is_empty() {
                continue;
            }
            let at = out.len() as u32;
            out[0x20 + 4 * t..0x24 + 4 * t].copy_from_slice(&at.to_le_bytes());
            for s in track {
                out.extend_from_slice(&[s.c, s.h, s.r, s.n]);
                out.extend_from_slice(&(track.len() as u16).to_le_bytes());
                out.extend_from_slice(&[
                    0,
                    if s.deleted { 0x10 } else { 0 },
                    if s.bad { 0xB0 } else { 0 },
                ]);
                out.extend_from_slice(&[0; 5]);
                out.extend_from_slice(&(s.data.len() as u16).to_le_bytes());
                out.extend_from_slice(&s.data);
            }
        }
        let len = out.len() as u32;
        out[0x1C..0x20].copy_from_slice(&len.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_images_are_refused_in_words() {
        let mut dim = vec![0u8; DIM_SIGNATURE_AT + 13];
        dim[DIM_SIGNATURE_AT..].copy_from_slice(DIM_SIGNATURE);
        assert!(
            Floppy::parse(Some("x.dim"), &dim)
                .unwrap_err()
                .contains("shorter")
        );
        // every track of a D88 at the same place, with one sector of nearly the whole file
        let mut d88 = vec![0u8; D88_HEADER + 16 + 0xF000];
        for t in 0..D88_TRACKS {
            d88[0x20 + 4 * t..][..4].copy_from_slice(&(D88_HEADER as u32).to_le_bytes());
        }
        d88[D88_HEADER + 4] = 1;
        d88[D88_HEADER + 14..][..2].copy_from_slice(&0xF000u16.to_le_bytes());
        assert!(
            Floppy::parse(Some("x.d88"), &d88)
                .unwrap_err()
                .contains("overlap")
        );
    }

    fn xdf() -> Vec<u8> {
        (0..1_261_568usize)
            .map(|i| (i / 1024 % 251) as u8)
            .collect()
    }

    fn dim(tracks: usize) -> Vec<u8> {
        let mut d = vec![0u8; DIM_HEADER];
        d[1..=tracks].fill(1);
        d[DIM_SIGNATURE_AT..DIM_SIGNATURE_AT + 13].copy_from_slice(DIM_SIGNATURE);
        d.extend((0..tracks * 8192).map(|i| (i / 1024 % 241) as u8));
        d
    }

    #[test]
    fn an_xdf_round_trips_and_numbers_its_sectors_from_one() {
        let f = Floppy::parse(Some("a.xdf"), &xdf()).unwrap();
        let t = f.track(1, 1);
        assert_eq!((t.len(), t[0].c, t[0].h, t[0].r, t[0].n), (8, 1, 1, 1, 3));
        assert_eq!(t[2].data[0], (3 * 8 + 2) as u8);
        assert_eq!(f.to_bytes().unwrap(), xdf());
    }

    #[test]
    fn dim_images_with_154_and_170_tracks_round_trip() {
        for n in [154, 170] {
            let d = dim(n);
            let f = Floppy::parse(Some("a.dim"), &d).unwrap();
            assert_eq!(f.track(n / 2 - 1, 1).len(), 8);
            assert!(f.to_bytes().unwrap() == d, "{n}");
        }
    }

    #[test]
    fn a_track_a_dim_leaves_out_reads_as_e5() {
        let mut d = dim(154);
        d[1 + 5] = 0;
        d.truncate(d.len() - 8192);
        let f = Floppy::parse(Some("a.dim"), &d).unwrap();
        assert_eq!(f.track(2, 1)[0].data[0], 0xE5);
    }

    #[test]
    fn a_d88_round_trips_with_its_sector_flags() {
        let mut f = Floppy::parse(None, &xdf()).unwrap();
        f.format = Format::D88;
        f.header = vec![0; 32];
        f.track_mut(0, 0).unwrap()[3].deleted = true;
        let bytes = f.to_bytes().unwrap();
        let g = Floppy::parse(Some("a.d88"), &bytes).unwrap();
        assert!(g.track(0, 0)[3].deleted);
        assert_eq!(g.track(76, 1), f.track(76, 1));
        assert_eq!(g.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn damaged_files_are_refused_in_words() {
        assert!(
            Floppy::parse(Some("a.xdf"), &[0; 1000])
                .unwrap_err()
                .contains("1000 bytes")
        );
        assert!(
            Floppy::parse(Some("a.dim"), &[0; 1000])
                .unwrap_err()
                .contains("DIFC")
        );
        assert!(
            Floppy::parse(Some("a.dim"), &dim(154)[..5000])
                .unwrap_err()
                .contains("cut short")
        );
        assert!(
            Floppy::parse(Some("a.d88"), &[1; 0x300])
                .unwrap_err()
                .contains("cut short")
        );
        let mut d = dim(154);
        d[0] = 77;
        assert!(Floppy::parse(None, &d).unwrap_err().contains("77"));
    }
}
