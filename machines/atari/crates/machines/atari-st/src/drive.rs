//! The floppy drives on the WD1772 (`docs/hardware-facts.md`, "Floppy drives").
//!
//! - [H] *Internals* p.60, PSG port A: bit 0 side select, bit 1 drive 0 select, bit 2 drive 1 select; [H?] the
//!   selects are active low (the `$07` TOS writes deselects both, [O]) and bit 0 clear chooses side 1.
//! - [O] one revolution is [`REVOLUTION_CLOCKS`] CPU clocks (300 rpm), counted from the motor start; the index pulse is
//!   the first [`INDEX_CLOCKS`] of it, and only a disk turning in a drive makes one.
//! - [O] a drive without a disk reads write-protected (status `$E4` in Hatari), one with a disk does not (`$24`,
//!   `$A4`).
//! - Writing: a byte the controller writes goes into the track under the head (the bytes the drive keeps for the
//!   current cylinder and side); when the head leaves the track, the disk is ejected or the controller is idle, the
//!   track is decoded back into sectors (`st_floppy::decode`) and the image takes them. The disk counts as modified
//!   from the first byte written until it is marked saved. A write-protected disk (the sensor, set by the user)
//!   takes nothing; the controller sees the write-protect line and stops the command itself.
//! - [H?] the motor line reaches both drives, so every drive with a disk turns.

use serde::{Deserialize, Serialize};
use st_floppy::{Image, TRACK_BYTES};
use wd1770::Floppy;

/// [O] how long the index sensor sees the hole, in CPU clocks: Hatari 2.6.1 (probe P17) holds the index bit for 29 666 clocks.
pub const INDEX_CLOCKS: u64 = 29_666;
/// [O] one revolution in CPU clocks: 300 rpm at the PAL ST's 8 021 247 Hz, as Hatari 2.6.1 turns the disk (probe P17: 30 850
/// loops of 52 clocks); the angle counts from the motor start, as Hatari's does. The data bytes pass every 256 clocks
/// (`BYTE_CLOCKS`), the last part-byte of the revolution being a gap.
pub const REVOLUTION_CLOCKS: u64 = 1_604_249;
/// [O] where the disk is when its index timing starts again, a command written with the motor off or the drive selected,
/// in CPU clocks into the index hole (Hatari 2.6.1 logs "init index" at both). Hatari puts it anywhere in the hole from run to
/// run (P48 over 30 runs: the hole still passing for 24 to 555 loops of 52 clocks after a motor start, a different place each
/// run), and with it every probe's start against the scan lines. Fitted over 24 000 to 29 000 (where P16's transfer start lies
/// within Hatari's 30 runs) in steps of 32, then 4: from 24 032 to 24 044 P16, P17 and P48 are within Hatari's runs and P29 has
/// the fewest numbers outside them (1 of 1409; 2 to 15 elsewhere, by where its counter's line updates fall against its records);
/// P17's Read Address count and index widths move a loop with where the hole falls in a byte. 2 111 before 2026-11-30, when the
/// index started again only at a motor start; 26 592 in between.
pub const INDEX_RESTART_ANGLE: u64 = 24_036;
/// [O] the spin-up ends at the sixth index pulse after the motor start, which comes this many clocks before six whole
/// revolutions (the hole is under the head at the start): fitted on P49's restore.
pub const SPIN_UP_SHORTFALL: u64 = 2_490;
/// CPU clocks a data byte takes under the head (250 kbit/s at the controller's 8 MHz).
pub const BYTE_CLOCKS: u64 = 256;
/// [H?] how long the write-protect sensor stays blocked while a disk goes in or out, in byte times (0.5 s). TOS
/// notices a disk change by this transition.
pub const MEDIA_CHANGE_BYTES: u64 = 15_625;
/// [H?] the last cylinder the head can reach.
const MAX_CYLINDER: u8 = 85;

/// One drive: a head, a spindle and maybe a disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StDrive {
    image: Option<Image>,
    cylinder: u8,
    /// The disk's angle under the head within the revolution, in CPU clocks since the index hole's start.
    angle: u64,
    /// Clocks past the last whole byte the controller turned the disk by (for `index`; not part of a state).
    #[serde(skip)]
    phase: u64,
    index_count: u32,
    /// The track under the head, synthesized from the image (cylinder, side, bytes).
    track: Option<(u8, u8, Vec<u16>)>,
    /// The write-protect tab, set by the user.
    write_protected: bool,
    /// The track under the head holds bytes the controller wrote that the image has not taken yet.
    track_dirty: bool,
    /// The image holds sectors the controller wrote since it was inserted or last marked saved.
    modified: bool,
    /// Byte times the write-protect sensor stays blocked by a disk going in or out.
    swap_hold: u64,
}

impl StDrive {
    /// The index timing starts again: `INDEX_RESTART_ANGLE` into the hole at this moment (`phase` past the last byte time).
    fn restart_index(&mut self, phase: u64) {
        self.restart_index_at(phase, INDEX_RESTART_ANGLE);
    }

    fn restart_index_at(&mut self, phase: u64, start: u64) {
        self.angle = (start + REVOLUTION_CLOCKS - phase % REVOLUTION_CLOCKS) % REVOLUTION_CLOCKS;
        self.phase = 0;
    }

    /// The byte under the head: the angle in whole byte times (the revolution's last part-byte reads the last byte).
    fn pos(&self) -> usize {
        ((self.angle / BYTE_CLOCKS) as usize).min(TRACK_BYTES - 1)
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, image: Image) {
        self.commit_track();
        self.image = Some(image);
        self.track = None;
        self.track_dirty = false;
        self.modified = false;
    }

    pub fn eject(&mut self) -> Option<Image> {
        self.commit_track();
        self.track = None;
        self.modified = false;
        self.image.take()
    }

    /// Sets the write-protect tab.
    pub fn set_write_protected(&mut self, on: bool) {
        self.write_protected = on;
    }

    /// Whether the controller has written to the disk since it was inserted or last marked saved.
    pub fn is_modified(&self) -> bool {
        self.modified || self.track_dirty
    }

    /// The image has been saved: it is no longer modified.
    pub fn mark_saved(&mut self) {
        self.commit_track();
        self.modified = false;
    }

    /// Decodes the written track back into the image's sectors. A track that does not decode (the controller wrote
    /// garbage, or a half-formatted track) changes nothing and is dropped, so the next read sees the image's own.
    pub fn commit_track(&mut self) {
        if !std::mem::take(&mut self.track_dirty) {
            return;
        }
        let Some((cyl, side, bytes)) = self.track.take() else {
            return;
        };
        let Some(image) = self.image.as_mut() else {
            return;
        };
        if let Ok(n) = image.apply_track(cyl, side, &bytes) {
            self.modified |= n > 0;
            self.track = Some((cyl, side, bytes));
        }
    }

    /// Whether there is a written track waiting to be taken into the image.
    pub fn has_pending_track(&self) -> bool {
        self.track_dirty
    }

    pub fn image(&self) -> Option<&Image> {
        self.image.as_ref()
    }

    pub fn has_disk(&self) -> bool {
        self.image.is_some()
    }

    pub fn cylinder(&self) -> u8 {
        self.cylinder
    }

    fn track_bytes(&mut self, side: u8) -> &[u16] {
        let cyl = self.cylinder;
        let stale = !matches!(&self.track, Some((c, s, _)) if *c == cyl && *s == side);
        if stale {
            self.commit_track();
            let bytes = match &self.image {
                Some(img) => img.track(cyl, side),
                None => vec![0; TRACK_BYTES],
            };
            self.track = Some((cyl, side, bytes));
        }
        &self.track.as_ref().expect("just made").2
    }

    fn read_side(&mut self, side: u8) -> u16 {
        if self.image.is_none() {
            return 0;
        }
        let pos = self.pos();
        let byte = self.track_bytes(side)[pos];
        self.rotate(1);
        byte
    }
}

impl Floppy for StDrive {
    fn index(&self) -> bool {
        self.image.is_some() && (self.angle + self.phase) % REVOLUTION_CLOCKS < INDEX_CLOCKS
    }

    fn index_count(&self) -> u32 {
        self.index_count
    }

    fn index_count_reset(&mut self) {
        self.index_count = 0;
    }

    fn rotate(&mut self, bytes: u64) {
        if self.image.is_none() {
            return;
        }
        let total = self.angle + bytes * BYTE_CLOCKS;
        self.index_count = self
            .index_count
            .saturating_add((total / REVOLUTION_CLOCKS) as u32);
        self.angle = total % REVOLUTION_CLOCKS;
        self.phase = 0;
    }

    fn track0(&self) -> bool {
        self.cylinder == 0
    }

    fn write_protect(&self) -> bool {
        self.image.is_none() || self.swap_hold > 0 || self.write_protected
    }

    fn seek_pulse(&mut self, inward: bool) {
        self.cylinder = if inward {
            (self.cylinder + 1).min(MAX_CYLINDER)
        } else {
            self.cylinder.saturating_sub(1)
        };
    }

    fn read(&mut self) -> u16 {
        self.read_side(0)
    }

    fn write(&mut self, byte: u16) {
        self.write_side(0, byte);
    }
}

impl StDrive {
    /// The controller writes `byte` (bit 8 = sync mark) under the head on `side`; the disk turns by one byte.
    fn write_side(&mut self, side: u8, byte: u16) {
        if self.image.is_some() && !self.write_protected {
            let pos = self.pos();
            self.track_bytes(side);
            if let Some((_, _, t)) = self.track.as_mut()
                && let Some(slot) = t.get_mut(pos)
            {
                *slot = byte;
                self.track_dirty = true;
            }
        }
        self.rotate(1);
    }
}

/// Both drive connectors as the controller sees them: the selected drive and side from PSG port A.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Drives {
    drives: [StDrive; 2],
    /// Drives fitted (1 or 2).
    fitted: u8,
    selected: Option<usize>,
    /// The drive whose index pulses the controller has been counting since it last restarted the count (the drive that was
    /// selected then): the motor-off countdown follows it, whichever drive is selected later. [O] Hatari 2.6.1 stops the
    /// motor after commands on a drive with a disk but never after commands on an empty drive (EmuTOS leaves one selected).
    #[serde(default)]
    counting: Option<usize>,
    side: u8,
    /// Byte times since power-on (the controller's clock as the drives see it).
    elapsed: u64,
}

impl Drives {
    pub fn new(fitted: u8) -> Self {
        Self {
            drives: [StDrive::new(), StDrive::new()],
            fitted: fitted.clamp(1, 2),
            selected: None,
            counting: None,
            side: 0,
            elapsed: 0,
        }
    }

    pub fn fitted(&self) -> u8 {
        self.fitted
    }

    pub fn drive_mut(&mut self, n: usize) -> &mut StDrive {
        &mut self.drives[n & 1]
    }

    pub fn drive(&self, n: usize) -> &StDrive {
        &self.drives[n & 1]
    }

    pub fn insert(&mut self, n: usize, image: Image) -> Result<(), String> {
        if n >= self.fitted as usize {
            return Err(format!(
                "this ST has {} floppy drive{}: no drive {}",
                self.fitted,
                if self.fitted == 1 { "" } else { "s" },
                if n == 0 { "A" } else { "B" }
            ));
        }
        self.drives[n].insert(image);
        self.hold_sensor(n);
        Ok(())
    }

    /// Takes the disk out of drive `n`.
    pub fn eject(&mut self, n: usize) -> Option<Image> {
        let image = self.drives[n & 1].eject();
        if image.is_some() {
            self.hold_sensor(n & 1);
        }
        image
    }

    /// A disk going in or out while the machine runs blocks the write-protect sensor; at power-on it is simply there.
    fn hold_sensor(&mut self, n: usize) {
        if self.elapsed > 0 {
            self.drives[n].swap_hold = MEDIA_CHANGE_BYTES;
        }
    }

    /// PSG port A's output: drive selects (active low) and side; `phase` is the clocks past the disk's last whole byte time.
    pub fn set_port_a(&mut self, value: u8, phase: u64) {
        let fitted = |n: usize| n < self.fitted as usize;
        let selected = match (value & 0x02 == 0, value & 0x04 == 0) {
            (true, _) => Some(0),
            (false, true) if fitted(1) => Some(1),
            _ => None,
        };
        // [O] Selecting a drive starts its index timing again (Hatari 2.6.1's fdc trace logs "init index" at every selection of
        // drive A: EmuTOS's media-change poll every 16 frames and its boot read). With it the boot's reads, and every probe's start,
        // fall where Hatari's do (P16's transfer, P23's boot time).
        if selected != self.selected
            && let Some(n) = selected
        {
            self.drives[n].restart_index(phase);
        }
        self.selected = selected;
        self.side = if value & 0x01 == 0 { 1 } else { 0 };
    }

    /// The drives as a save state holds them: a disk the guest has not written to stays the user's file, so its image
    /// (and the track cached from it) is left out; a modified disk keeps its content.
    pub(crate) fn stripped_for_state(&self) -> Drives {
        let mut s = self.clone();
        for d in &mut s.drives {
            if !d.is_modified() {
                d.image = None;
                d.track = None;
                d.track_dirty = false;
                d.modified = false;
            }
        }
        s
    }

    /// Whether every field of a drive state is one a drive can be in: it came from a file and indexes arrays.
    pub(crate) fn check_state(&self) -> Result<(), String> {
        if self.selected.is_some_and(|n| n >= self.fitted as usize)
            || self.counting.is_some_and(|n| n >= 2)
            || self.side > 1
        {
            return Err("the drive state selects a drive or a side that does not exist".into());
        }
        for d in &self.drives {
            if d.cylinder > MAX_CYLINDER || d.angle >= REVOLUTION_CLOCKS {
                return Err("the drive state puts the head outside the disk".into());
            }
            if let Some((_, side, bytes)) = &d.track
                && (*side > 1 || bytes.len() != TRACK_BYTES)
            {
                return Err("the drive state holds a track that is not one revolution long".into());
            }
            if d.track_dirty && d.track.is_none() {
                return Err("the drive state has a written track it does not hold".into());
            }
            if d.track_dirty && d.image.is_none() {
                return Err("the drive state has a written track but no disk".into());
            }
        }
        Ok(())
    }

    /// The state's drives merged onto the current ones: where the state holds no image, the disk in the drive now
    /// stays (the track cache is rebuilt from it); the write-protect tabs and the drive count are the machine's.
    pub(crate) fn merged_with_state(&mut self, mut state: Drives) -> Result<Drives, String> {
        state.check_state()?;
        if state.fitted != self.fitted {
            return Err(format!(
                "the state was made with {} floppy drive{}, this machine has {}",
                state.fitted,
                if state.fitted == 1 { "" } else { "s" },
                self.fitted
            ));
        }
        for (new, cur) in state.drives.iter_mut().zip(self.drives.iter_mut()) {
            if new.image.is_none() {
                // The disk now in the drive stays the user's, with whatever the guest has written to it since.
                cur.commit_track();
                new.image = cur.image.take();
                new.modified = cur.modified;
                new.track = None;
            }
            new.write_protected = cur.write_protected;
        }
        Ok(state)
    }

    /// Takes every written track into its image (see [`StDrive::commit_track`]).
    pub fn commit_pending(&mut self) {
        for d in &mut self.drives {
            d.commit_track();
        }
    }

    /// Whether any drive holds a written track not yet in its image.
    pub fn has_pending_track(&self) -> bool {
        self.drives.iter().any(StDrive::has_pending_track)
    }

    fn sel(&self) -> Option<&StDrive> {
        self.selected.map(|n| &self.drives[n])
    }
}

impl Floppy for Drives {
    fn revolution_clocks(&self) -> u64 {
        REVOLUTION_CLOCKS
    }

    /// The sixth index pulse after a motor start: the hole is under the head at the start (`INDEX_RESTART_ANGLE` into it),
    /// so the pulses that count begin at the next one (P49: Hatari's spin-up ends there, the data sheet's six index pulses).
    fn spin_up_clocks(&self) -> u64 {
        6 * REVOLUTION_CLOCKS - SPIN_UP_SHORTFALL
    }

    fn motor_started(&mut self, phase: u64) {
        if let Some(n) = self.selected {
            self.drives[n].restart_index(phase);
        }
    }

    fn set_phase(&mut self, phase: u64) {
        for d in &mut self.drives {
            d.phase = phase;
        }
    }

    fn index(&self) -> bool {
        self.sel().is_some_and(Floppy::index)
    }

    fn index_count(&self) -> u32 {
        self.counting
            .map_or(0, |n| Floppy::index_count(&self.drives[n]))
    }

    fn index_count_reset(&mut self) {
        for d in &mut self.drives {
            d.index_count_reset();
        }
        self.counting = self.selected;
    }

    fn rotate(&mut self, bytes: u64) {
        self.elapsed += bytes;
        for d in &mut self.drives {
            d.swap_hold = d.swap_hold.saturating_sub(bytes);
            d.rotate(bytes);
        }
    }

    fn track0(&self) -> bool {
        self.sel().is_some_and(Floppy::track0)
    }

    fn write_protect(&self) -> bool {
        self.sel().is_none_or(Floppy::write_protect)
    }

    fn seek_pulse(&mut self, inward: bool) {
        if let Some(n) = self.selected {
            self.drives[n].seek_pulse(inward);
        }
    }

    fn read(&mut self) -> u16 {
        let side = self.side;
        let byte = match self.selected {
            Some(n) => self.drives[n].read_side(side),
            None => 0,
        };
        // The other drive's spindle turns with the shared motor line.
        for (i, d) in self.drives.iter_mut().enumerate() {
            if Some(i) != self.selected {
                d.rotate(1);
            }
        }
        if self.selected.is_some_and(|n| !self.drives[n].has_disk()) {
            return 0;
        }
        byte
    }

    fn write(&mut self, byte: u16) {
        let side = self.side;
        if let Some(n) = self.selected {
            self.drives[n].write_side(side, byte);
        }
        // The other drives' spindles turn with the shared motor line.
        for (i, d) in self.drives.iter_mut().enumerate() {
            if Some(i) != self.selected {
                d.rotate(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        Image::parse(&vec![0x11; 737_280]).unwrap()
    }

    fn drives() -> Drives {
        let mut d = Drives::new(2);
        d.insert(0, image()).unwrap();
        d
    }

    #[test]
    fn a_drive_state_with_a_head_outside_the_disk_is_refused() {
        let mut cur = drives();
        let mut s = drives().stripped_for_state();
        s.drives[0].cylinder = 200;
        assert!(cur.merged_with_state(s).is_err());
        let mut s = drives().stripped_for_state();
        s.drives[1].angle = REVOLUTION_CLOCKS;
        assert!(cur.merged_with_state(s).is_err());
    }

    #[test]
    fn a_drive_state_selecting_a_drive_that_does_not_exist_is_refused() {
        let mut cur = drives();
        let mut s = drives().stripped_for_state();
        s.selected = Some(5);
        assert!(cur.merged_with_state(s).is_err());
        let mut s = drives().stripped_for_state();
        s.side = 9;
        assert!(cur.merged_with_state(s).is_err());
    }

    #[test]
    fn a_cached_track_of_the_wrong_length_is_refused() {
        let mut cur = drives();
        let mut s = drives();
        s.drives[0].track = Some((0, 0, vec![0; 10]));
        s.drives[0].track_dirty = true;
        assert!(cur.merged_with_state(s).is_err());
        let mut s = drives();
        s.drives[0].track = None;
        s.drives[0].track_dirty = true;
        assert!(
            cur.merged_with_state(s).is_err(),
            "a written track it does not hold"
        );
    }

    #[test]
    fn a_good_drive_state_merges_and_keeps_the_disk_in_the_drive() {
        let mut cur = drives();
        let s = drives().stripped_for_state();
        let merged = cur.merged_with_state(s).unwrap();
        assert!(merged.drive(0).has_disk(), "the user's disk stays");
    }
}
