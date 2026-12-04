//! The floppy drives as the CIAs see them: select lines, motor, the status pins on CIA-A port A (facts D1-D6).
//!
//! DF0 is the internal drive and is always fitted; DF1-DF3 are absent in the stock machine. No disk is inserted yet (disk slice 4).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drives {
    present: [bool; 4],
    motor: [bool; 4],
    track: [u8; 4],
    prb: u8,
}

impl Default for Drives {
    fn default() -> Self {
        Self::new()
    }
}

impl Drives {
    #[must_use]
    pub fn new() -> Self {
        Self {
            present: [true, false, false, false],
            motor: [false; 4],
            track: [0; 4],
            prb: 0xFF,
        }
    }

    /// CIA-B port B changed (the pins as the drives see them). Bit 7 /MTR, 6-3 /SEL3../SEL0, 2 /SIDE, 1 DIR, 0 /STEP.
    pub fn write_prb(&mut self, v: u8) {
        let old = self.prb;
        self.prb = v;
        for n in 0..4 {
            let sel_bit = 1u8 << (3 + n);
            if v & sel_bit != 0 {
                continue;
            }
            // The motor flip-flop takes /MTR while the drive is selected (fact D2).
            self.motor[n] = v & 0x80 == 0;
            // A falling edge of /STEP on a selected drive moves the head one track; DIR high steps towards track 0 (fact D4).
            if old & 1 != 0 && v & 1 == 0 && self.present[n] {
                let t = &mut self.track[n];
                if v & 2 != 0 {
                    *t = t.saturating_sub(1);
                } else if *t < 79 {
                    *t += 1;
                }
            }
        }
    }

    /// The levels of the CIA-A port A pins 5-2 (/RDY, /TK0, /WPRO, /CHNG) in bits 5-2, the other bits 1: the wired-and of the selected drives.
    #[must_use]
    pub fn status_pins(&self) -> u8 {
        let mut pins = 0x3C;
        for n in 0..4 {
            if self.prb & (1 << (3 + n)) != 0 || !self.present[n] {
                continue;
            }
            let mut p = 0x3C;
            // With the motor off the drive answers its identification bit on /RDY: 0 for the 3.5 inch drive (fact D3). With the motor on and no disk
            // it is not ready.
            if !self.motor[n] {
                p &= !0x20;
            }
            // No disk in the drive: its change flip-flop is set and /CHNG is asserted (HRM appendix E, external disk interface, pin 11) (fact D5).
            p &= !0x04;
            if self.track[n] == 0 {
                p &= !0x10;
            }
            pins &= p;
        }
        pins | 0xC3
    }

    #[must_use]
    pub fn track(&self, unit: usize) -> u8 {
        self.track[unit]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deselected_drives_read_all_ones() {
        let d = Drives::new();
        assert_eq!(d.status_pins() & 0x3C, 0x3C);
    }

    #[test]
    fn selected_df0_motor_off_answers_the_id_bit_and_track_zero() {
        let mut d = Drives::new();
        d.write_prb(0xF7);
        // Probe p14 (PUAE, with a disk in DF0) read $CC; with no disk /CHNG is asserted too.
        assert_eq!(d.status_pins() & 0x3C, 0x08);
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
}
