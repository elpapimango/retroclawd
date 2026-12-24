//! The floppy drives: select lines, motor, head, status pins on CIA-A port A, the rotating disk (facts D1-D6, F1-F13).
//!
//! DF0 is the internal drive and is always fitted; DF1-DF3 are fitted by [`Drives::fit`]. A disk turns while its drive's motor is on: one raw
//! MFM word passes under the head every [`WORD_CLOCKS`] colour clocks.

use crate::adf::{Adf, TRACK_WORDS, WriteReport};
use serde::{Deserialize, Serialize};

/// Colour clocks per raw MFM word: a revolution of 6334 words is 709 408 colour clocks, 200 ms (fact F2, observed 709 395 +- 20).
pub const WORD_CLOCKS: u32 = 112;
/// Colour clocks from motor on to /RDY (fact F8, observed 378.5 ms).
pub const SPINUP_CLOCKS: u32 = 1_342_740;
/// Colour clocks from motor on to the first index pulse (fact F9: arbitrary in the reference, 45 ms there).
const FIRST_INDEX_CLOCKS: u32 = 159_610;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Disk {
    adf: Adf,
    protected: bool,
    /// The raw words of the track under the head, `raw_at` = (cylinder, side) they belong to.
    raw: Vec<u16>,
    raw_at: Option<(u8, u8)>,
    raw_dirty: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Unit {
    present: bool,
    motor: bool,
    cyl: u8,
    disk: Option<Disk>,
    /// The disk change flip-flop: set when the disk is taken out or put in, cleared by a step with a disk in (fact F11).
    change: bool,
    spin: u32,
    phase: u32,
    pos: u16,
}

impl Unit {
    fn spinning(&self) -> bool {
        self.motor && self.disk.is_some()
    }
}

/// What passed under the selected drive's head in this colour clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// The index pulse (the track position wrapped to 0).
    pub index: bool,
    /// A raw word has just passed: its position in the track and its value.
    pub word: Option<(u16, u16)>,
    /// A byte of the disk stream is ready (the high byte at the word's start, the low byte half a word later).
    pub byte: Option<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drives {
    units: [Unit; 4],
    prb: u8,
    any_spinning: bool,
}

impl Default for Drives {
    fn default() -> Self {
        Self::new()
    }
}

impl Drives {
    #[must_use]
    pub fn none() -> Self {
        let mut d = Self::new();
        d.units[0].present = false;
        d
    }

    #[must_use]
    pub fn new() -> Self {
        let unit = |present| Unit {
            present,
            motor: false,
            cyl: 0,
            disk: None,
            change: true,
            spin: 0,
            phase: 0,
            pos: 0,
        };
        Self {
            units: [unit(true), unit(false), unit(false), unit(false)],
            prb: 0xFF,
            any_spinning: false,
        }
    }

    /// A reset: the motors stop and the heads go back, the disks stay.
    pub fn power_cycle(&mut self) {
        for u in &mut self.units {
            u.motor = false;
            u.cyl = 0;
            u.spin = 0;
            u.phase = 0;
            u.pos = 0;
            if let Some(d) = u.disk.as_mut() {
                d.raw_at = None;
            }
        }
        self.prb = 0xFF;
        self.any_spinning = false;
    }

    /// Checks a state read from outside: every index and length the drives use is in range.
    ///
    /// # Errors
    /// A message naming the first thing out of range.
    pub fn validate(&self) -> Result<(), String> {
        for (n, u) in self.units.iter().enumerate() {
            if usize::from(u.pos) >= TRACK_WORDS || u.cyl > 79 {
                return Err(format!("drive DF{n}: head or track position out of range"));
            }
            if let Some(d) = &u.disk {
                if d.adf.bytes().len() != crate::adf::ADF_SIZE {
                    return Err(format!(
                        "drive DF{n}: the disk image is {} bytes",
                        d.adf.bytes().len()
                    ));
                }
                if d.raw.len() != TRACK_WORDS && !d.raw.is_empty() {
                    return Err(format!(
                        "drive DF{n}: the track buffer is {} words",
                        d.raw.len()
                    ));
                }
                if d.raw_at
                    .is_some_and(|(c, s)| c > 79 || s > 1 || d.raw.len() != TRACK_WORDS)
                {
                    return Err(format!(
                        "drive DF{n}: the track buffer's place is out of range"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Fits an external drive (DF1-DF3).
    pub fn fit(&mut self, unit: usize) {
        self.units[unit].present = true;
    }

    #[must_use]
    pub fn is_fitted(&self, unit: usize) -> bool {
        self.units[unit].present
    }

    /// Puts a disk in a drive, as a user does: the change line is asserted until the next step (fact F11).
    pub fn insert(&mut self, unit: usize, adf: Adf) {
        let u = &mut self.units[unit];
        u.disk = Some(Disk {
            adf,
            protected: false,
            raw: Vec::new(),
            raw_at: None,
            raw_dirty: false,
        });
        u.change = true;
        u.phase = 0;
        self.refresh();
    }

    /// Puts a disk in a drive as if it had been there at power-on: the change line is not asserted (fact F11, observed).
    pub fn insert_loaded(&mut self, unit: usize, adf: Adf) {
        self.insert(unit, adf);
        self.units[unit].change = false;
    }

    /// Takes the disk out: the change line is asserted (fact F11). Returns the image.
    pub fn eject(&mut self, unit: usize) -> Option<Adf> {
        let u = &mut self.units[unit];
        let d = u.disk.take();
        u.change = true;
        self.refresh();
        d.map(|d| d.adf)
    }

    pub fn set_protected(&mut self, unit: usize, protect: bool) {
        if let Some(d) = self.units[unit].disk.as_mut() {
            d.protected = protect;
        }
    }

    #[must_use]
    pub fn has_disk(&self, unit: usize) -> bool {
        self.units[unit].disk.is_some()
    }

    /// The image in a drive when it has been written since it was put in or last exported.
    #[must_use]
    pub fn dirty_image(&self, unit: usize) -> Option<&[u8]> {
        self.units[unit]
            .disk
            .as_ref()
            .filter(|d| d.adf.dirty)
            .map(|d| d.adf.bytes())
    }

    /// The image in a drive, written or not.
    #[must_use]
    pub fn image(&self, unit: usize) -> Option<&[u8]> {
        self.units[unit].disk.as_ref().map(|d| d.adf.bytes())
    }

    pub fn clear_dirty(&mut self, unit: usize) {
        if let Some(d) = self.units[unit].disk.as_mut() {
            d.adf.dirty = false;
        }
    }

    fn refresh(&mut self) {
        self.any_spinning = self.units.iter().any(Unit::spinning);
    }

    /// The first selected, fitted drive (the lowest unit when several are selected).
    fn selected(&self) -> Option<usize> {
        (0..4).find(|&n| self.prb & (1 << (3 + n)) == 0 && self.units[n].present)
    }

    fn side(&self) -> u8 {
        u8::from(self.prb & 4 == 0)
    }

    /// CIA-B port B changed (the pins as the drives see them). Bit 7 /MTR, 6-3 /SEL3../SEL0, 2 /SIDE, 1 DIR, 0 /STEP.
    pub fn write_prb(&mut self, v: u8) {
        let old = self.prb;
        self.prb = v;
        for (n, u) in self.units.iter_mut().enumerate() {
            let sel_bit = 1u8 << (3 + n);
            if v & sel_bit != 0 {
                continue;
            }
            // The motor flip-flop takes /MTR while the drive is selected (fact D2).
            let on = v & 0x80 == 0;
            if on && !u.motor {
                // the disk starts to turn: the first index pulse comes 45 ms later (fact F9)
                u.spin = 0;
                u.phase = 0;
                let lead = (FIRST_INDEX_CLOCKS / WORD_CLOCKS) as usize;
                u.pos = (TRACK_WORDS - lead) as u16;
            }
            u.motor = on;
            // A falling edge of /STEP on a selected drive moves the head one track; DIR high steps towards track 0 (fact D4).
            if old & 1 != 0 && v & 1 == 0 && u.present {
                if v & 2 != 0 {
                    u.cyl = u.cyl.saturating_sub(1);
                } else if u.cyl < 79 {
                    u.cyl += 1;
                }
                // A step with a disk in clears the change flip-flop (fact F11).
                if u.disk.is_some() {
                    u.change = false;
                }
            }
        }
        self.refresh();
    }

    /// The levels of the CIA-A port A pins 5-2 (/RDY, /TK0, /WPRO, /CHNG) in bits 5-2, the other bits 1: the wired-and of the selected drives.
    #[must_use]
    pub fn status_pins(&self) -> u8 {
        let mut pins = 0x3C;
        for n in 0..4 {
            let u = &self.units[n];
            if self.prb & (1 << (3 + n)) != 0 || !u.present {
                continue;
            }
            let mut p = 0x3C;
            // With the motor off the drive answers its identification bit on /RDY: 0 for the 3.5 inch drive (fact D3). With the motor on it is
            // ready when a disk has turned up to speed.
            if !u.motor || (u.disk.is_some() && u.spin >= SPINUP_CLOCKS) {
                p &= !0x20;
            }
            if u.disk.as_ref().is_some_and(|d| d.protected) {
                p &= !0x08;
            }
            // No disk in the drive: its change flip-flop is set and /CHNG is asserted (HRM appendix E, pin 11) (fact D5).
            if u.change || u.disk.is_none() {
                p &= !0x04;
            }
            if u.cyl == 0 {
                p &= !0x10;
            }
            pins &= p;
        }
        pins | 0xC3
    }

    #[must_use]
    pub fn track(&self, unit: usize) -> u8 {
        self.units[unit].cyl
    }

    /// The raw word at the head of the selected drive and its position, for tests and the debugger.
    #[must_use]
    pub fn head_position(&self, unit: usize) -> u16 {
        self.units[unit].pos
    }

    fn ensure_raw(&mut self, n: usize) {
        let side = self.side();
        let u = &mut self.units[n];
        let cyl = u.cyl;
        if let Some(d) = u.disk.as_mut()
            && d.raw_at != Some((cyl, side))
        {
            d.raw = d.adf.mfm_track(cyl, side);
            d.raw_at = Some((cyl, side));
            d.raw_dirty = false;
        }
    }

    /// One colour clock: the disks turn.
    pub fn tick(&mut self) -> Tick {
        if !self.any_spinning {
            return Tick::default();
        }
        let sel = self.selected();
        let mut out = Tick::default();
        for n in 0..4 {
            if !self.units[n].spinning() {
                continue;
            }
            let u = &mut self.units[n];
            if u.spin < SPINUP_CLOCKS {
                u.spin += 1;
            }
            u.phase += 1;
            let is_sel = sel == Some(n);
            if u.phase == WORD_CLOCKS / 2 && is_sel {
                self.ensure_raw(n);
                let u = &self.units[n];
                let prev = (u.pos as usize + TRACK_WORDS - 1) % TRACK_WORDS;
                let w = u.disk.as_ref().map_or(0, |d| d.raw[prev]);
                out.byte = Some(w as u8);
            }
            let u = &mut self.units[n];
            if u.phase == WORD_CLOCKS {
                u.phase = 0;
                let at = u.pos;
                u.pos = (u.pos + 1) % TRACK_WORDS as u16;
                let wrapped = u.pos == 0;
                if is_sel {
                    out.index |= wrapped;
                    self.ensure_raw(n);
                    let w = self.units[n]
                        .disk
                        .as_ref()
                        .map_or(0, |d| d.raw[at as usize]);
                    out.word = Some((at, w));
                    out.byte = Some((w >> 8) as u8);
                }
            }
        }
        out
    }

    /// Whether the selected drive has a disk turning and a disk that accepts writes.
    #[must_use]
    pub fn writable(&self) -> bool {
        self.selected().is_some_and(|n| {
            self.units[n].spinning() && self.units[n].disk.as_ref().is_some_and(|d| !d.protected)
        })
    }

    /// The raw word at `pos` of the selected drive's track (0 with no disk), for the fast disk transfer.
    pub fn track_word(&mut self, pos: u16) -> u16 {
        let Some(n) = self.selected() else { return 0 };
        self.ensure_raw(n);
        self.units[n]
            .disk
            .as_ref()
            .map_or(0, |d| d.raw[usize::from(pos) % TRACK_WORDS])
    }

    /// A word written by the disk DMA lands at `pos` of the selected drive's track.
    pub fn write_word(&mut self, pos: u16, w: u16) {
        let Some(n) = self.selected() else { return };
        self.ensure_raw(n);
        if let Some(d) = self.units[n].disk.as_mut().filter(|d| !d.protected) {
            d.raw[pos as usize] = w;
            d.raw_dirty = true;
        }
    }

    /// The write DMA ended: the sectors on the written track go into the image (fact F14).
    pub fn commit_write(&mut self) -> Option<WriteReport> {
        let n = self.selected()?;
        let (cyl, side) = (self.units[n].cyl, self.side());
        let d = self.units[n].disk.as_mut()?;
        if !d.raw_dirty {
            return None;
        }
        d.raw_dirty = false;
        d.adf.write_track(cyl, side, &d.raw).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Adf {
        Adf::from_bytes(vec![0; crate::adf::ADF_SIZE]).unwrap()
    }

    #[test]
    fn deselected_drives_read_all_ones() {
        let d = Drives::new();
        assert_eq!(d.status_pins() & 0x3C, 0x3C);
    }

    #[test]
    fn selected_df0_motor_off_answers_the_id_bit_and_track_zero() {
        let mut d = Drives::new();
        d.write_prb(0xF7);
        // with no disk /CHNG is asserted too
        assert_eq!(d.status_pins() & 0x3C, 0x08);
        d.insert_loaded(0, blank());
        // Probe p34 (PUAE, disk in DF0): $CC, that is /TK0 and /RDY low, /WPRO and /CHNG high.
        assert_eq!(d.status_pins() & 0x3C, 0x0C);
    }

    #[test]
    fn selected_df0_motor_on_without_disk_is_not_ready() {
        let mut d = Drives::new();
        d.write_prb(0x77);
        assert_eq!(d.status_pins() & 0x3C, 0x28);
    }

    #[test]
    fn absent_drive_reads_ones_even_when_selected() {
        let mut d = Drives::new();
        d.write_prb(0xEF); // DF1
        assert_eq!(d.status_pins() & 0x3C, 0x3C);
    }

    #[test]
    fn stepping_moves_the_head_and_tk0_follows() {
        let mut d = Drives::new();
        d.write_prb(0xF7 | 0x02); // DF0 selected, DIR high (outwards), step high
        d.write_prb(0xF7 & !1 & !2); // DIR low: inwards; /STEP falls
        assert_eq!(d.track(0), 1);
        assert_eq!(
            d.status_pins() & 0x10,
            0x10,
            "TK0 is inactive away from track 0"
        );
    }

    #[test]
    fn ready_comes_after_the_spin_up_time_and_not_before() {
        let mut d = Drives::new();
        d.insert_loaded(0, blank());
        d.write_prb(0x77);
        assert_eq!(d.status_pins() & 0x20, 0x20, "not ready at once");
        for _ in 0..SPINUP_CLOCKS - 1 {
            d.tick();
        }
        assert_eq!(d.status_pins() & 0x20, 0x20);
        d.tick();
        assert_eq!(d.status_pins() & 0x20, 0, "ready");
    }

    #[test]
    fn the_index_pulse_comes_once_a_revolution_of_709408_clocks() {
        let mut d = Drives::new();
        d.insert_loaded(0, blank());
        d.write_prb(0x77);
        let mut at = Vec::new();
        for c in 0..3_000_000u64 {
            if d.tick().index {
                at.push(c);
            }
        }
        assert!(at.len() >= 4, "{at:?}");
        for w in at.windows(2) {
            assert_eq!(w[1] - w[0], u64::from(WORD_CLOCKS) * TRACK_WORDS as u64);
        }
    }

    #[test]
    fn eject_sets_disk_change_and_a_step_clears_it_with_a_disk() {
        let mut d = Drives::new();
        d.insert_loaded(0, blank());
        d.write_prb(0xF7 | 0x02);
        assert_eq!(d.status_pins() & 0x04, 0x04, "no change at power-on");
        d.eject(0);
        assert_eq!(d.status_pins() & 0x04, 0, "asserted without a disk");
        d.insert(0, blank());
        assert_eq!(d.status_pins() & 0x04, 0, "asserted until a step");
        d.write_prb(0xF7 & !1);
        assert_eq!(d.status_pins() & 0x04, 0x04, "cleared by the step");
        // a step with no disk would not have cleared it
        d.eject(0);
        d.write_prb(0xF7 | 0x02);
        d.write_prb(0xF7 & !1);
        assert_eq!(d.status_pins() & 0x04, 0);
    }

    #[test]
    fn a_protected_disk_pulls_wpro_low() {
        let mut d = Drives::new();
        d.insert_loaded(0, blank());
        d.write_prb(0xF7);
        assert_eq!(d.status_pins() & 0x08, 0x08);
        d.set_protected(0, true);
        assert_eq!(d.status_pins() & 0x08, 0);
    }
}
