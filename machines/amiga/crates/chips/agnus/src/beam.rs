//! The beam counter: vertical and horizontal position in colour clocks, the long/short frame flag and the chip identification bits.

use serde::{Deserialize, Serialize};

/// The video standard. PAL: 227 colour clocks to the line and 313 lines to a long frame (fact B1, observed); NTSC: 227.5 clocks (lines of 227 and
/// 228 alternate) and 263 lines to a long frame (fact B2, [H]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Region {
    #[default]
    Pal,
    Ntsc,
}

/// What happened while the beam advanced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BeamEvent {
    /// A new line began (the horizontal sync: CIA-B's TOD input).
    pub new_line: u32,
    /// Vertical blank began: line 0 started (the vertical sync: CIA-A's TOD input, the VERTB request) (fact B6).
    pub frame_start: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Beam {
    region: Region,
    /// Colour clocks into the current line.
    hpos: u16,
    vpos: u16,
    lof: bool,
    /// The line and frame lengths BEAMCON0's PAL bit chose, when an ECS or AGA chip wrote it (fact V20). Not saved: the machine restores it
    /// from the register.
    #[serde(skip)]
    timing: Option<Region>,
}

impl Beam {
    #[must_use]
    pub fn new(region: Region) -> Self {
        // The long frame flag stays set while nothing interlaces (fact B3, observed on a PAL A500).
        Self {
            region,
            hpos: 0,
            vpos: 0,
            lof: true,
            timing: None,
        }
    }

    /// BEAMCON0 bit 5: PAL (313 lines of 227 clocks) or NTSC timing, whatever the chip's own standard.
    pub fn set_pal_timing(&mut self, pal: bool) {
        self.timing = Some(if pal { Region::Pal } else { Region::Ntsc });
    }

    /// The standard the line and frame lengths follow.
    #[must_use]
    pub fn timing(&self) -> Region {
        self.timing.unwrap_or(self.region)
    }

    #[must_use]
    pub fn region(&self) -> Region {
        self.region
    }

    #[must_use]
    pub fn vpos(&self) -> u16 {
        self.vpos
    }

    #[must_use]
    pub fn hpos(&self) -> u16 {
        self.hpos
    }

    #[must_use]
    pub fn lof(&self) -> bool {
        self.lof
    }

    /// The number of colour clocks of the line the beam is on.
    #[must_use]
    pub fn line_length(&self) -> u16 {
        match self.timing() {
            Region::Pal => 227,
            // 227.5 on average: the odd lines are the long ones (fact B2, [H?]).
            Region::Ntsc => 227 + (self.vpos & 1),
        }
    }

    /// The number of lines in the current frame.
    #[must_use]
    pub fn frame_lines(&self) -> u16 {
        let long = match self.timing() {
            Region::Pal => 313,
            Region::Ntsc => 263,
        };
        if self.lof { long } else { long - 1 }
    }

    /// `VPOSR`: LOF in bit 15, the chip identification in bits 14-8 (V8 in bit 0 shares the low bit): 0 for the OCS PAL Agnus, $10 for the OCS NTSC one.
    #[must_use]
    pub fn vposr(&self) -> u16 {
        let id: u16 = match self.region {
            Region::Pal => 0x00,
            Region::Ntsc => 0x10,
        };
        u16::from(self.lof) << 15 | id << 8 | (self.vpos >> 8) & 1
    }

    /// `VHPOSR`: V7-V0 in the high byte, the horizontal count (colour clocks) in the low byte (fact B4).
    #[must_use]
    pub fn vhposr(&self) -> u16 {
        (self.vpos & 0xFF) << 8 | self.hpos & 0xFF
    }

    /// Sets the long-frame flag (the hardware flips it each frame while interlaced).
    pub fn set_lof(&mut self, lof: bool) {
        self.lof = lof;
    }

    /// A write to `VPOSW`: LOF and V8.
    pub fn write_vposw(&mut self, v: u16) {
        self.lof = v & 0x8000 != 0;
        self.vpos = self.vpos & 0xFF | (v & 1) << 8;
    }

    /// A write to `VHPOSW`: V7-V0 and the horizontal count.
    pub fn write_vhposw(&mut self, v: u16) {
        self.vpos = self.vpos & 0x100 | v >> 8;
        self.hpos = v & 0xFF;
    }

    /// Advances the beam by whole colour clocks.
    pub fn advance(&mut self, colour_clocks: u32) -> BeamEvent {
        let mut ev = BeamEvent::default();
        let mut left = colour_clocks;
        while left > 0 {
            let room = u32::from(self.line_length() - self.hpos);
            if left < room {
                self.hpos += left as u16;
                break;
            }
            left -= room;
            self.hpos = 0;
            self.vpos += 1;
            ev.new_line += 1;
            if self.vpos >= self.frame_lines() {
                self.vpos = 0;
                ev.frame_start += 1;
            }
        }
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_clocks(region: Region) -> u32 {
        let mut b = Beam::new(region);
        let mut n = 0;
        loop {
            n += 1;
            if b.advance(1).frame_start > 0 {
                return n;
            }
        }
    }

    #[test]
    fn beamcon0s_pal_bit_chooses_the_frame_whatever_the_chip() {
        let mut b = Beam::new(Region::Pal);
        b.set_pal_timing(false);
        assert_eq!((b.frame_lines(), b.timing()), (263, Region::Ntsc));
        assert_eq!(b.region(), Region::Pal, "the chip stays what it is");
        b.set_pal_timing(true);
        assert_eq!(b.frame_lines(), 313);
    }

    #[test]
    fn a_pal_frame_is_313_lines_of_227_clocks() {
        assert_eq!(frame_clocks(Region::Pal), 313 * 227);
    }

    #[test]
    fn an_ntsc_long_frame_is_263_lines_of_227_and_228_clocks_alternating() {
        // 262 lines of two lengths in pairs (227 + 228) and the 263rd of 227
        assert_eq!(frame_clocks(Region::Ntsc), 132 * 227 + 131 * 228);
    }
}
