//! An MFM floppy turning at 300 RPM under a head, modelled as the raw byte
//! stream of the current track (6250 bytes, one per 32 us) that
//! [`wd1770::Wd1770`] reads and writes: the 1581's 3.5" drive with a `.d81`,
//! and the 1570/1571's 5.25" drive with a CPCEMU `.dsk`, whose tracks hold
//! sectors of any size with their own IDs.
//!
//! A `.d81` image is a list of 256-byte DOS sectors; the drive stores 512-byte
//! MFM sectors, 10 per side per cylinder. Following VICE's `fdd.c` (reference
//! only): the head select line that reaches the WD1770 is the inverse of CIA
//! Port A bit 0, and the ID field's head byte and the half of the cylinder
//! the data comes from are both that value inverted again, so **Port A bit 0
//! selects the cylinder's first (0) or second (1) half of the image**. A
//! physical sector with ID `R` (1-10) holds the two DOS sectors starting at
//! `(cylinder * 2 + half) * 20 + 2 * (R - 1)`.
//!
//! The track is synthesized from the image when the head arrives (gap 4a,
//! then per sector: 12 zero bytes, three `A1` sync bytes, `FE`, C H R N, CRC,
//! gap 2, 12 zeros, three `A1` sync bytes, `FB`, 512 data bytes, CRC, gap 3)
//! and decoded back into the image when the head leaves it after the
//! controller wrote to it.

use wd1770::Floppy;

use crate::mfm::{Sector, TRACK_BYTES, Track};

const SECTORS_PER_SIDE: u8 = 10;
const SECTOR_CODE: u8 = 2; // 512 bytes
const CYLINDERS: u8 = d81::TRACK_COUNT;
/// How many bytes after the index the hole sensor stays active.
const INDEX_LEN: usize = 16;
const MAX_CYLINDER: u8 = 85;

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Image {
    D81(d81::D81),
    Dsk(dsk::Disk),
}

impl Image {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::D81(disk) => disk.to_bytes(),
            Self::Dsk(disk) => disk.to_bytes(),
        }
    }

    /// What passes under the head there.
    fn sectors(&self, cylinder: u8, head: u8) -> Vec<Sector> {
        match self {
            Self::D81(_) if cylinder >= CYLINDERS => Vec::new(),
            Self::D81(disk) => (0..SECTORS_PER_SIDE)
                .map(|s| {
                    let data = |half| {
                        let (track, sector) = dos_sector(cylinder, head, s, half);
                        disk.read_sector(track, sector).unwrap_or(&[0; 256])
                    };
                    Sector {
                        id: [cylinder, head ^ 1, s + 1, SECTOR_CODE],
                        data: [data(0), data(1)].concat(),
                        deleted: false,
                    }
                })
                .collect(),
            Self::Dsk(disk) => (0..disk.sector_count(cylinder, head))
                .filter_map(|index| disk.sector_at(cylinder, head, index))
                .map(|s| {
                    let mut data = s.data.clone();
                    data.resize(128 << (s.size_code & 3), 0);
                    Sector {
                        id: [s.cylinder, s.head, s.sector, s.size_code & 3],
                        data,
                        deleted: s.st2 & 0x40 != 0,
                    }
                })
                .collect(),
        }
    }

    /// Takes over what the controller wrote; whether that changed anything.
    fn store(&mut self, cylinder: u8, head: u8, sectors: &[Sector]) -> bool {
        let old = self.sectors(cylinder, head);
        if old == sectors {
            return false;
        }
        match self {
            Self::D81(disk) => {
                let mut changed = false;
                for sector in sectors {
                    let [c, h, r, size] = sector.id;
                    if cylinder >= CYLINDERS
                        || (c, h, size) != (cylinder, head ^ 1, SECTOR_CODE)
                        || !(1..=SECTORS_PER_SIDE).contains(&r)
                    {
                        continue;
                    }
                    for (half, chunk) in sector.data.as_chunks::<256>().0.iter().enumerate() {
                        let (track, number) = dos_sector(cylinder, head, r - 1, half);
                        let same = disk
                            .read_sector(track, number)
                            .is_ok_and(|old| old == chunk);
                        changed |= !same && disk.write_sector(track, number, chunk).is_ok();
                    }
                }
                changed
            }
            Self::Dsk(disk) => {
                let ids: Vec<[u8; 4]> = sectors.iter().map(|s| s.id).collect();
                if !old.iter().map(|s| s.id).eq(ids.iter().copied())
                    && !disk.format_track(cylinder, head, &ids, 0x4E, 0xE5)
                {
                    return false;
                }
                for (index, s) in sectors.iter().enumerate() {
                    if old.get(index) != Some(s) {
                        disk.write_sector_at(cylinder, head, index, &s.data, s.deleted);
                    }
                }
                true
            }
        }
    }
}

/// The DOS track and sector of one half of a physical sector of a 1581 disk.
fn dos_sector(cylinder: u8, head: u8, sector: u8, half: usize) -> (u8, u8) {
    let side = usize::from(cylinder) * 2 + usize::from(head ^ 1);
    let linear = (side * usize::from(SECTORS_PER_SIDE) + usize::from(sector)) * 2 + half;
    ((linear / 40 + 1) as u8, (linear % 40) as u8)
}

#[derive(Clone)]
pub(crate) struct MfmFloppy {
    disk: Option<Image>,
    motor: bool,
    cylinder: u8,
    /// The head line as the WD1770 sees it (inverse of CIA Port A bit 0).
    head: u8,
    track: Track,
    pos: usize,
    index_count: u32,
    /// `(cylinder, head)` the raw buffer holds.
    built_for: Option<(u8, u8)>,
    dirty: bool,
    /// The disk-change line: set on insert/eject, cleared by the first step.
    disk_change: bool,
    modified: bool,
    /// The controller's step line moves the head (not on a 1571, whose VIA has the stepper).
    steps: bool,
}

/// What survives a save state (the media stays external).
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct MfmFloppyState {
    motor: bool,
    cylinder: u8,
    head: u8,
    pos: usize,
    index_count: u32,
    disk_change: bool,
}

impl Default for MfmFloppy {
    fn default() -> Self {
        Self {
            disk: None,
            motor: false,
            cylinder: 0,
            head: 0,
            track: Track::blank(),
            pos: 0,
            index_count: 0,
            built_for: None,
            dirty: false,
            disk_change: true,
            modified: false,
            steps: true,
        }
    }
}

impl MfmFloppy {
    pub(crate) fn without_stepper() -> Self {
        Self {
            steps: false,
            ..Self::default()
        }
    }

    pub(crate) fn attach(&mut self, disk: Image) {
        self.flush();
        self.disk = Some(disk);
        self.built_for = None;
        self.disk_change = true;
    }

    pub(crate) fn detach(&mut self) {
        self.flush();
        self.disk = None;
        self.built_for = None;
        self.disk_change = true;
    }

    pub(crate) fn has_disk(&self) -> bool {
        self.disk.is_some()
    }

    pub(crate) fn disk_change(&self) -> bool {
        self.disk_change
    }

    pub(crate) fn set_motor(&mut self, on: bool) {
        self.motor = on;
    }

    /// `head` as the WD1770 sees it.
    pub(crate) fn set_head(&mut self, head: u8) {
        self.head = head & 1;
    }

    /// Where another part of the drive has put the head.
    pub(crate) fn set_cylinder(&mut self, cylinder: u8) {
        self.cylinder = cylinder;
    }

    pub(crate) fn cylinder(&self) -> u8 {
        self.cylinder
    }

    /// Head, motor and position, for the debugger's dumps.
    pub(crate) fn debug_fields(&self) -> Vec<(&'static str, u64)> {
        vec![
            ("cylinder", self.cylinder.into()),
            ("head", self.head.into()),
            ("motor", self.motor.into()),
            ("position", self.pos as u64),
            ("disk_change", self.disk_change.into()),
            ("disk_in", self.has_disk().into()),
            ("disk_modified", self.modified().into()),
        ]
    }

    pub(crate) fn disk_bytes(&self) -> Option<Vec<u8>> {
        self.disk.as_ref().map(Image::to_bytes)
    }

    pub(crate) fn modified(&self) -> bool {
        self.modified
    }

    /// Writes whatever the controller laid on the current track back into
    /// the image.
    pub(crate) fn commit(&mut self) {
        self.flush();
    }

    pub(crate) fn mark_saved(&mut self) {
        self.modified = false;
    }

    pub(crate) fn dump_state(&self) -> MfmFloppyState {
        MfmFloppyState {
            motor: self.motor,
            cylinder: self.cylinder,
            head: self.head,
            pos: self.pos,
            index_count: self.index_count,
            disk_change: self.disk_change,
        }
    }

    pub(crate) fn restore_state(&mut self, state: MfmFloppyState) {
        self.flush();
        self.motor = state.motor;
        self.cylinder = state.cylinder;
        self.head = state.head;
        self.pos = state.pos % TRACK_BYTES;
        self.index_count = state.index_count;
        self.disk_change = state.disk_change;
        self.built_for = None;
    }

    fn update(&mut self) {
        if self.built_for != Some((self.cylinder, self.head)) {
            self.flush();
            let sectors = self
                .disk
                .as_ref()
                .map(|disk| disk.sectors(self.cylinder, self.head));
            self.track = Track::build(&sectors.unwrap_or_default());
            self.built_for = Some((self.cylinder, self.head));
        }
    }

    /// Decodes what the controller wrote back into the image.
    fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let (Some((cylinder, head)), Some(disk)) = (self.built_for, &mut self.disk) {
            self.modified |= disk.store(cylinder, head, &self.track.sectors());
        }
    }
}

impl Floppy for MfmFloppy {
    fn index(&self) -> bool {
        self.pos < INDEX_LEN
    }

    fn index_count(&self) -> u32 {
        self.index_count
    }

    fn index_count_reset(&mut self) {
        self.index_count = 0;
    }

    fn rotate(&mut self, bytes: u64) {
        if !self.motor || self.disk.is_none() {
            return;
        }
        let total = self.pos as u64 + bytes;
        self.index_count = self
            .index_count
            .saturating_add((total / TRACK_BYTES as u64).min(u64::from(u32::MAX)) as u32);
        self.pos = (total % TRACK_BYTES as u64) as usize;
    }

    fn track0(&self) -> bool {
        self.cylinder == 0
    }

    fn write_protect(&self) -> bool {
        false
    }

    fn seek_pulse(&mut self, inward: bool) {
        self.flush();
        if self.motor && self.steps {
            self.cylinder = if inward {
                (self.cylinder + 1).min(MAX_CYLINDER)
            } else {
                self.cylinder.saturating_sub(1)
            };
        }
        if self.disk.is_some() {
            self.disk_change = false;
        }
    }

    fn read(&mut self) -> u16 {
        if !self.motor {
            return 0;
        }
        self.update();
        let value =
            u16::from(self.track.raw[self.pos]) | if self.track.sync[self.pos] { 0x100 } else { 0 };
        self.pos += 1;
        if self.pos >= TRACK_BYTES {
            self.pos = 0;
            self.index_count += 1;
        }
        value
    }

    fn write(&mut self, byte: u16) {
        if !self.motor {
            return;
        }
        self.update();
        self.track.raw[self.pos] = byte as u8;
        self.track.sync[self.pos] = byte & 0x100 != 0;
        self.dirty = true;
        self.pos += 1;
        if self.pos >= TRACK_BYTES {
            self.pos = 0;
            self.index_count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wd1770::{CRC_AFTER_DAM, CRC_AFTER_IDAM, crc_byte};

    fn disk() -> d81::D81 {
        let mut d = d81::D81::parse(&vec![0u8; 819_200]).unwrap();
        for t in 1..=80u8 {
            for s in 0..40u8 {
                let fill = t.wrapping_mul(7).wrapping_add(s);
                d.write_sector(t, s, &[fill; 256]).unwrap();
            }
        }
        d
    }

    fn spinning() -> MfmFloppy {
        let mut f = MfmFloppy::default();
        f.attach(Image::D81(disk()));
        f.set_motor(true);
        f
    }

    /// Reads bytes until the three-sync + `mark` pattern passes.
    fn find_mark(f: &mut MfmFloppy, mark: u8) {
        let mut run = 0;
        for _ in 0..TRACK_BYTES * 2 {
            let w = f.read();
            if w == 0x1A1 {
                run += 1;
            } else if run >= 3 && w == u16::from(mark) {
                return;
            } else {
                run = 0;
            }
        }
        panic!("mark {mark:02X} not found");
    }

    fn the_first_id_field_is_cylinder_head_sector_1_with_a_good_crc() {
        let mut f = spinning();
        f.set_head(1); // CIA Port A bit 0 = 0: the image's first half
        find_mark(&mut f, 0xFE);
        let id: Vec<u16> = (0..6).map(|_| f.read()).collect();
        assert_eq!(&id[..4], &[0, 0, 1, 2], "C H R N");
        let mut crc = CRC_AFTER_IDAM;
        for w in &id {
            crc = crc_byte(crc, *w as u8);
        }
        assert_eq!(crc, 0);
    }

    fn a_data_field_carries_the_512_bytes_of_two_dos_sectors() {
        let mut f = spinning();
        f.set_head(1);
        find_mark(&mut f, 0xFB);
        let data: Vec<u8> = (0..512).map(|_| f.read() as u8).collect();
        // Cylinder 0, first half, sector R=1: DOS track 1 sectors 0 and 1.
        assert!(data[..256].iter().all(|&b| b == 7));
        assert!(data[256..].iter().all(|&b| b == 8));
    }

    fn the_other_head_serves_the_second_half_of_the_cylinder() {
        let mut f = spinning();
        f.set_head(0);
        find_mark(&mut f, 0xFB);
        let data: Vec<u8> = (0..512).map(|_| f.read() as u8).collect();
        // Linear sector 20 -> DOS track 1 sector 20.
        assert!(data[..256].iter().all(|&b| b == 7 + 20));
    }
    /// Merged (every check kept): `the_first_id_field_is_cylinder_head_sector_1_with_a_good_crc`, `a_data_field_carries_the_512_bytes_of_two_dos_sectors`, `the_other_head_serves_the_second_half_of_the_cylinder`.
    #[test]
    fn id_and_data_fields() {
        the_first_id_field_is_cylinder_head_sector_1_with_a_good_crc();
        a_data_field_carries_the_512_bytes_of_two_dos_sectors();
        the_other_head_serves_the_second_half_of_the_cylinder();
    }

    #[test]
    fn writing_a_data_field_and_leaving_the_track_stores_it_in_the_image() {
        let mut f = spinning();
        f.set_head(1);
        find_mark(&mut f, 0xFB);
        let start = f.pos;
        let payload: Vec<u8> = (0..512).map(|i| (i % 253) as u8).collect();
        let mut crc = CRC_AFTER_DAM;
        for &b in &payload {
            f.write(u16::from(b));
            crc = crc_byte(crc, b);
        }
        f.write(u16::from((crc >> 8) as u8));
        f.write(u16::from(crc as u8));
        assert!(f.pos > start);
        f.seek_pulse(true); // leaves the track: the write is flushed
        let Some(Image::D81(disk)) = &f.disk else {
            panic!("no disk");
        };
        assert_eq!(disk.read_sector(1, 0).unwrap(), &payload[..256]);
        assert_eq!(disk.read_sector(1, 1).unwrap(), &payload[256..]);
        assert!(f.modified());
    }

    fn the_disk_change_line_clears_on_the_first_step_and_returns_on_eject() {
        let mut f = MfmFloppy::default();
        assert!(f.disk_change());
        f.attach(Image::D81(disk()));
        f.set_motor(true);
        assert!(f.disk_change());
        f.seek_pulse(true);
        assert!(!f.disk_change());
        f.detach();
        assert!(f.disk_change());
    }

    fn a_stopped_motor_reads_nothing_and_does_not_turn() {
        let mut f = MfmFloppy::default();
        f.attach(Image::D81(disk()));
        f.rotate(100);
        assert_eq!(f.pos, 0);
        assert_eq!(f.read(), 0);
    }
    /// Merged (every check kept): `the_disk_change_line_clears_on_the_first_step_and_returns_on_eject`, `a_stopped_motor_reads_nothing_and_does_not_turn`.
    #[test]
    fn disk_change_and_motor() {
        the_disk_change_line_clears_on_the_first_step_and_returns_on_eject();
        a_stopped_motor_reads_nothing_and_does_not_turn();
    }
}

#[cfg(test)]
mod controller_tests {
    use super::*;
    use wd1770::Wd1770;

    fn controller() -> Wd1770<MfmFloppy> {
        let mut disk = d81::D81::parse(&vec![0u8; 819_200]).unwrap();
        for t in 1..=80u8 {
            for s in 0..40u8 {
                disk.write_sector(t, s, &[t.wrapping_mul(7).wrapping_add(s); 256])
                    .unwrap();
            }
        }
        let mut wd = Wd1770::new(MfmFloppy::default(), 2, false);
        wd.floppy.attach(Image::D81(disk));
        wd.floppy.set_motor(true);
        wd.floppy.set_head(1);
        wd
    }

    /// Ticks until BUSY drops (or `limit` cycles pass), collecting every byte
    /// the CPU would have taken from the data register on DRQ.
    fn run(wd: &mut Wd1770<MfmFloppy>, limit: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        for _ in 0..limit {
            wd.tick(2);
            if wd.drq() {
                bytes.push(wd.read(3));
            }
            if wd.peek(0) & 1 == 0 && wd.intrq() {
                break;
            }
        }
        bytes
    }

    fn restore_finds_track_zero_and_the_status_reports_it() {
        let mut wd = controller();
        wd.floppy.seek_pulse(true);
        wd.floppy.seek_pulse(true);
        wd.write(0, 0x08); // restore, head loaded
        run(&mut wd, 3_000_000);
        assert_eq!(wd.peek(1), 0, "track register");
        assert_eq!(wd.floppy.cylinder(), 0);
        assert_ne!(wd.peek(0) & 0x04, 0, "TR00 in the status");
    }

    fn read_address_returns_the_next_id_field() {
        let mut wd = controller();
        wd.write(0, 0xC8);
        let id = run(&mut wd, 3_000_000);
        assert_eq!(id.len(), 6, "{id:?}");
        assert_eq!(&id[..4], &[0, 0, 1, 2], "C H R N");
        assert_eq!(wd.peek(0) & 0x18, 0, "no RNF, no CRC error");
    }

    fn read_sector_streams_512_bytes() {
        let mut wd = controller();
        wd.write(1, 0); // track register
        wd.write(2, 3); // sector 3 -> DOS sectors 4 and 5 on cylinder 0
        wd.write(0, 0x88);
        let data = run(&mut wd, 3_000_000);
        assert_eq!(data.len(), 512);
        assert!(data[..256].iter().all(|&b| b == 7 + 4));
        assert!(data[256..].iter().all(|&b| b == 7 + 5));
        assert_eq!(wd.peek(0) & 0x1C, 0, "status clean: {:02x}", wd.peek(0));
    }

    fn a_missing_sector_gives_record_not_found() {
        let mut wd = controller();
        wd.write(2, 99);
        wd.write(0, 0x88);
        run(&mut wd, 30_000_000);
        assert_ne!(wd.peek(0) & 0x10, 0, "RNF");
    }
    /// Merged (every check kept): `read_address_returns_the_next_id_field`, `read_sector_streams_512_bytes`, `a_missing_sector_gives_record_not_found`.
    #[test]
    fn read_commands() {
        read_address_returns_the_next_id_field();
        read_sector_streams_512_bytes();
        a_missing_sector_gives_record_not_found();
    }

    fn seek_moves_the_head_and_verifies_the_track() {
        let mut wd = controller();
        wd.write(1, 0);
        wd.write(3, 5); // seek target
        wd.write(0, 0x1C); // seek with verify
        run(&mut wd, 30_000_000);
        assert_eq!(wd.floppy.cylinder(), 5);
        assert_eq!(wd.peek(1), 5);
        assert_eq!(wd.peek(0) & 0x18, 0);
    }
    /// Merged (every check kept): `restore_finds_track_zero_and_the_status_reports_it`, `seek_moves_the_head_and_verifies_the_track`.
    #[test]
    fn restore_and_seek() {
        restore_finds_track_zero_and_the_status_reports_it();
        seek_moves_the_head_and_verifies_the_track();
    }

    #[test]
    fn write_sector_stores_the_bytes_in_the_image() {
        let mut wd = controller();
        wd.write(1, 0);
        wd.write(2, 2);
        wd.write(0, 0xA8);
        let mut sent = 0usize;
        for _ in 0..3_000_000u32 {
            wd.tick(2);
            if wd.drq() && sent < 512 {
                wd.write(3, (sent % 251) as u8);
                sent += 1;
            }
            if wd.peek(0) & 1 == 0 && wd.intrq() {
                break;
            }
        }
        assert_eq!(sent, 512);
        wd.floppy.commit();
        assert!(wd.floppy.modified());
        let disk = wd.floppy.disk_bytes().unwrap();
        // Sector R=2 -> DOS sectors 2,3 of track 1.
        let at = (2 * 256) as usize;
        let expect: Vec<u8> = (0..512).map(|i| (i % 251) as u8).collect();
        assert_eq!(&disk[at..at + 512], &expect[..]);
    }
}
