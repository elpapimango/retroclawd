//! ADF disk images and their MFM tracks (facts F1-F3).
//!
//! An ADF is 80 cylinders x 2 sides x 11 sectors x 512 bytes = 901 120 bytes. Track `t = 2 * cylinder + side` holds sectors `11 t .. 11 t + 10`.
//! The raw track the drive turns under the head is 6334 words: 350 words of gap after the index pulse, then 11 sectors of 544 words (fact F1).

use serde::{Deserialize, Serialize};

pub const ADF_SIZE: usize = 80 * 2 * 11 * 512;
pub const SECTORS: usize = 11;
/// Words in one raw track, index to index (fact F1, observed: 12 668 bytes).
pub const TRACK_WORDS: usize = 6334;
/// Words of gap between the index pulse and the first sector (fact F1).
pub const GAP_WORDS: usize = 350;
/// Words in one raw sector (fact F1).
pub const SECTOR_WORDS: usize = 544;
pub const SYNC: u16 = 0x4489;

/// What a track write found (fact F14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteReport {
    pub sectors_written: u8,
    pub sectors_bad: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Adf {
    bytes: Vec<u8>,
    pub dirty: bool,
}

/// The MFM stream writer: data bits are written as (clock, data) cells; the clock bit is 1 between two zero data bits.
struct Mfm {
    words: Vec<u16>,
    acc: u32,
    nbits: u32,
    prev: bool,
}

impl Mfm {
    fn new(prev: bool) -> Self {
        Self {
            words: Vec::with_capacity(TRACK_WORDS),
            acc: 0,
            nbits: 0,
            prev,
        }
    }

    fn raw_bit(&mut self, b: bool) {
        self.acc = self.acc << 1 | u32::from(b);
        self.nbits += 1;
        if self.nbits == 16 {
            self.words.push(self.acc as u16);
            self.acc = 0;
            self.nbits = 0;
        }
    }

    fn data_bit(&mut self, d: bool) {
        self.raw_bit(!self.prev && !d);
        self.raw_bit(d);
        self.prev = d;
    }

    /// A word written as it is (a sync word): the data bits of its cells are the odd bits.
    fn literal(&mut self, w: u16) {
        for i in (0..16).rev() {
            self.raw_bit(w >> i & 1 != 0);
        }
        self.prev = w & 1 != 0;
    }

    /// A long made of data bits only (the masked odd or even half of a value): 16 data bits, MSB first.
    fn half(&mut self, v: u32) {
        for i in (0..16).rev() {
            self.data_bit(v >> (2 * i) & 1 != 0);
        }
    }

    /// A longword split into its odd bits and then its even bits (facts F1).
    fn long_split(&mut self, v: u32) {
        self.half(v >> 1 & 0x5555_5555);
        self.half(v & 0x5555_5555);
    }
}

fn xor_masked(parts: &[u32]) -> u32 {
    parts.iter().fold(0, |a, p| a ^ (p & 0x5555_5555))
}

fn longs(b: &[u8]) -> Vec<u32> {
    b.chunks(4)
        .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

impl Adf {
    /// # Errors
    /// The image is not 901 120 bytes: the message names the size.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Adf, String> {
        if bytes.len() != ADF_SIZE {
            return Err(format!(
                "a disk image of {} bytes is not an ADF (an ADF is {ADF_SIZE} bytes: 80 cylinders, 2 sides, 11 sectors of 512)",
                bytes.len()
            ));
        }
        Ok(Adf {
            bytes,
            dirty: false,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn sector(&self, track: usize, sector: usize) -> &[u8] {
        let at = (track * SECTORS + sector) * 512;
        &self.bytes[at..at + 512]
    }

    /// The raw MFM words of one track as they pass under the head, from the index pulse (fact F1).
    #[must_use]
    pub fn mfm_track(&self, cyl: u8, side: u8) -> Vec<u16> {
        let track = usize::from(cyl) * 2 + usize::from(side);
        // The track is a loop: the gap's first clock bit follows the last data bit of the last sector. Encode the sectors first to learn it.
        let mut sectors = Mfm::new(false);
        for s in 0..SECTORS {
            self.encode_sector(&mut sectors, track, s);
        }
        let last = sectors.prev;
        let mut out = Mfm::new(last);
        for _ in 0..GAP_WORDS * 8 {
            out.data_bit(false);
        }
        for s in 0..SECTORS {
            self.encode_sector(&mut out, track, s);
        }
        debug_assert_eq!(out.words.len(), TRACK_WORDS);
        out.words
    }

    fn encode_sector(&self, m: &mut Mfm, track: usize, s: usize) {
        // two words of zero bits, then the sync pair
        for _ in 0..16 {
            m.data_bit(false);
        }
        m.literal(SYNC);
        m.literal(SYNC);
        let info = 0xFF00_0000 | (track as u32) << 16 | (s as u32) << 8 | (SECTORS - s) as u32;
        let label = [0u32; 4];
        m.long_split(info);
        // the label: all odd halves, then all even halves
        for l in label {
            m.half(l >> 1 & 0x5555_5555);
        }
        for l in label {
            m.half(l & 0x5555_5555);
        }
        let mut hdr = vec![info >> 1, info];
        hdr.extend(label.iter().map(|l| l >> 1));
        hdr.extend(label);
        m.long_split(xor_masked(&hdr));
        let data = longs(self.sector(track, s));
        let dsum = xor_masked(
            &data
                .iter()
                .map(|d| d >> 1)
                .chain(data.iter().copied())
                .collect::<Vec<_>>(),
        );
        m.long_split(dsum);
        for d in &data {
            m.half(d >> 1 & 0x5555_5555);
        }
        for d in &data {
            m.half(d & 0x5555_5555);
        }
    }

    /// Takes the sectors found in a raw track (as a loop of words) into the image. A sector with a bad header or data checksum, a wrong track
    /// number or a sector number past 10 is counted and left alone (fact F14).
    ///
    /// # Errors
    /// The cylinder or side is out of range.
    pub fn write_track(&mut self, cyl: u8, side: u8, words: &[u16]) -> Result<WriteReport, String> {
        if cyl >= 80 || side >= 2 {
            return Err(format!("track {cyl}/{side} is outside an 80 x 2 disk"));
        }
        let track = usize::from(cyl) * 2 + usize::from(side);
        let n = words.len();
        let mut rep = WriteReport::default();
        let mut seen = [false; SECTORS];
        let at = |i: usize| words[i % n];
        // a long made of the odd and even halves at `i` (two groups of two words), or a half
        let half = |i: usize| -> u32 { u32::from(at(i)) << 16 | u32::from(at(i + 1)) };
        let mut i = 0;
        while i < n {
            if at(i) == SYNC && at(i + 1) == SYNC {
                let mut p = i + 2;
                // skip a third sync word some writers leave
                // (bounded: a track that is all sync words must not loop for ever)
                while at(p) == SYNC && p - i < n {
                    p += 1;
                }
                if p - i >= n {
                    break;
                }
                let info_o = half(p) & 0x5555_5555;
                let info_e = half(p + 2) & 0x5555_5555;
                let info = info_o << 1 | info_e;
                let label_o: Vec<u32> = (0..4).map(|k| half(p + 4 + 2 * k) & 0x5555_5555).collect();
                let label_e: Vec<u32> =
                    (0..4).map(|k| half(p + 12 + 2 * k) & 0x5555_5555).collect();
                let hsum = (half(p + 20) & 0x5555_5555) << 1 | half(p + 22) & 0x5555_5555;
                let dsum = (half(p + 24) & 0x5555_5555) << 1 | half(p + 26) & 0x5555_5555;
                let mut hdr = vec![info_o, info_e];
                hdr.extend(&label_o);
                hdr.extend(&label_e);
                let sector = (info >> 8 & 0xFF) as usize;
                let header_ok = xor_masked(&hdr) == hsum
                    && usize::from((info >> 16) as u8) == track
                    && info >> 24 == 0xFF
                    && sector < SECTORS;
                let d0 = p + 28;
                let odd: Vec<u32> = (0..128).map(|k| half(d0 + 2 * k) & 0x5555_5555).collect();
                let even: Vec<u32> = (0..128)
                    .map(|k| half(d0 + 256 + 2 * k) & 0x5555_5555)
                    .collect();
                let all: Vec<u32> = odd.iter().chain(even.iter()).copied().collect();
                if header_ok && xor_masked(&all) == dsum {
                    let at_byte = (track * SECTORS + sector) * 512;
                    for k in 0..128 {
                        let v = odd[k] << 1 | even[k];
                        self.bytes[at_byte + 4 * k..at_byte + 4 * k + 4]
                            .copy_from_slice(&v.to_be_bytes());
                    }
                    self.dirty = true;
                    if !seen[sector] {
                        rep.sectors_written += 1;
                        seen[sector] = true;
                    }
                } else {
                    rep.sectors_bad += 1;
                }
                i = p + 28 + 256 * 2;
            } else {
                i += 1;
            }
        }
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(seed: u32) -> Adf {
        let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(12345);
        let bytes = (0..ADF_SIZE)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 8) as u8
            })
            .collect();
        Adf::from_bytes(bytes).unwrap()
    }

    #[test]
    fn an_adf_of_the_wrong_size_is_refused_with_its_size() {
        let e = Adf::from_bytes(vec![0; 819_200]).unwrap_err();
        assert!(e.contains("819200"), "{e}");
        assert!(e.contains("901120"), "{e}");
    }

    #[test]
    fn mfm_track_has_11_sectors_each_starting_with_two_4489_syncs() {
        let t = disk(1).mfm_track(3, 1);
        assert_eq!(t.len(), TRACK_WORDS);
        let syncs: Vec<usize> = (0..t.len() - 1)
            .filter(|&i| t[i] == SYNC && t[i + 1] == SYNC)
            .collect();
        assert_eq!(syncs.len(), 11);
        for (k, s) in syncs.iter().enumerate() {
            assert_eq!(*s, GAP_WORDS + 2 + k * SECTOR_WORDS);
        }
    }

    #[test]
    fn decoding_an_encoded_track_gives_the_adf_back() {
        for seed in 1..=5 {
            let a = disk(seed);
            let mut b = Adf::from_bytes(vec![0; ADF_SIZE]).unwrap();
            for t in 0..160usize {
                let cyl = (t / 2) as u8;
                let side = (t % 2) as u8;
                let rep = b.write_track(cyl, side, &a.mfm_track(cyl, side)).unwrap();
                assert_eq!(
                    rep,
                    WriteReport {
                        sectors_written: 11,
                        sectors_bad: 0
                    }
                );
            }
            assert_eq!(a.bytes(), b.bytes(), "seed {seed}");
        }
    }

    #[test]
    fn a_bad_header_checksum_is_counted_not_written() {
        let a = disk(7);
        let mut t = a.mfm_track(0, 0);
        // damage a label word of sector 4 (inside the header checksum's cover)
        t[GAP_WORDS + 4 * SECTOR_WORDS + 3 + 8] ^= 0x0100;
        let mut b = Adf::from_bytes(vec![0; ADF_SIZE]).unwrap();
        let rep = b.write_track(0, 0, &t).unwrap();
        assert_eq!(
            rep,
            WriteReport {
                sectors_written: 10,
                sectors_bad: 1
            }
        );
        assert!(b.bytes()[4 * 512..5 * 512].iter().all(|&x| x == 0));
        assert_eq!(&b.bytes()[3 * 512..4 * 512], &a.bytes()[3 * 512..4 * 512]);
    }

    #[test]
    fn a_bad_data_checksum_is_counted_not_written() {
        let a = disk(9);
        let mut t = a.mfm_track(5, 0);
        t[GAP_WORDS + 2 * SECTOR_WORDS + 3 + 28 + 40] ^= 0x0040;
        let mut b = Adf::from_bytes(vec![0; ADF_SIZE]).unwrap();
        let rep = b.write_track(5, 0, &t).unwrap();
        assert_eq!(rep.sectors_bad, 1);
        assert_eq!(rep.sectors_written, 10);
    }

    #[test]
    fn a_track_of_nothing_but_sync_words_ends_and_writes_nothing() {
        let mut b = Adf::from_bytes(vec![0; ADF_SIZE]).unwrap();
        let rep = b.write_track(0, 0, &vec![SYNC; TRACK_WORDS]).unwrap();
        assert_eq!(rep.sectors_written, 0);
        assert!(b.bytes().iter().all(|&x| x == 0));
    }

    #[test]
    fn a_track_that_wraps_the_index_decodes_too() {
        let a = disk(11);
        let t = a.mfm_track(2, 1);
        // rotate so a sector straddles the end of the buffer
        let k = GAP_WORDS + 6 * SECTOR_WORDS + 100;
        let rot: Vec<u16> = t[k..].iter().chain(&t[..k]).copied().collect();
        let mut b = Adf::from_bytes(vec![0; ADF_SIZE]).unwrap();
        let rep = b.write_track(2, 1, &rot).unwrap();
        assert_eq!(
            rep,
            WriteReport {
                sectors_written: 11,
                sectors_bad: 0
            }
        );
    }
}
