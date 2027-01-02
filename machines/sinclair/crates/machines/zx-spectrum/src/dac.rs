//! Byte-wide DAC peripherals: the Covox boards, the SpecDrum and the Soundrive.
//!
//! Both are an 8-bit latch feeding a digital-to-analogue converter, written with `OUT`. Facts (rows D1-D4 in
//! `machines/sinclair/docs/ay-stereo.md`): the ports come from the ZX Spectrum Next's port table
//! (`ZXSpectrumNextTests/ports.txt`, "These i/o ports originate in various spectrum peripherals"), a secondary source `[H]`:
//! its table has every board below. Nothing was read about how many address lines each board decodes; the whole low byte is compared here `[?]`.

/// Which board is fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DacKind {
    /// Port `0xFB`, both ears (Pentagon, ATM).
    Covox,
    /// Port `0xDF`, both ears.
    SpecDrum,
    /// Port `0xB3`, both ears (General Sound's).
    GsCovox,
    /// Port `0x3F` left, `0x5F` right.
    ProfiCovox,
    /// Port `0x0F` left, `0x4F` right.
    StereoCovox,
    /// Ports `0x1F` and `0x0F` left, `0x4F` and `0x5F` right.
    Soundrive1,
    /// Ports `0xF1` and `0xF3` left, `0xF9` and `0xFB` right.
    Soundrive2,
}

impl DacKind {
    /// The low bytes of the ports of channels A and B (left), C and D (right). A mono board drives A and D.
    fn ports(self) -> [Option<u8>; 4] {
        match self {
            DacKind::Covox => [Some(0xFB), None, None, Some(0xFB)],
            DacKind::SpecDrum => [Some(0xDF), None, None, Some(0xDF)],
            DacKind::GsCovox => [None, Some(0xB3), Some(0xB3), None],
            DacKind::ProfiCovox => [Some(0x3F), None, None, Some(0x5F)],
            DacKind::StereoCovox => [None, Some(0x0F), Some(0x4F), None],
            DacKind::Soundrive1 => [Some(0x1F), Some(0x0F), Some(0x4F), Some(0x5F)],
            DacKind::Soundrive2 => [Some(0xF1), Some(0xF3), Some(0xF9), Some(0xFB)],
        }
    }
}

/// The level the latches hold before the program writes them: the middle of the range, so a machine with the
/// peripheral fitted is as quiet as one without (a decision: the real latch's power-on value is not documented).
const SILENCE: u8 = 0x80;
/// Full scale of an ear in the mix, as the AY's weight is 0.5 (a decision, like the AY's).
const WEIGHT: f32 = 0.5;

pub struct Dac {
    kind: DacKind,
    levels: [u8; 4],
}

impl Dac {
    pub fn new(kind: DacKind) -> Self {
        Self {
            kind,
            levels: [SILENCE; 4],
        }
    }

    /// An `OUT` to `port`: the latches at its low byte take the byte.
    pub fn write(&mut self, port: u16, value: u8) {
        for (at, level) in self.kind.ports().into_iter().zip(&mut self.levels) {
            if at == Some(port as u8) {
                *level = value;
            }
        }
    }

    /// Whether one of the board's latches is at `port`.
    #[cfg(feature = "debug")]
    pub(crate) fn answers(&self, port: u16) -> bool {
        self.kind.ports().contains(&Some(port as u8))
    }

    /// What a state from before the stereo boards holds: the one level.
    pub fn level(&self) -> u8 {
        self.levels[0]
    }

    pub fn set_level(&mut self, level: u8) {
        self.levels = [level; 4];
    }

    pub fn levels(&self) -> [u8; 4] {
        self.levels
    }

    pub fn set_levels(&mut self, levels: [u8; 4]) {
        self.levels = levels;
    }

    /// Left and right.
    pub fn output(&self) -> (f32, f32) {
        let boards = self.kind.ports();
        let ear = |channels: [usize; 2]| {
            let fitted = channels.iter().filter(|&&c| boards[c].is_some());
            let sum: f32 = fitted
                .clone()
                .map(|&c| (f32::from(self.levels[c]) - 128.0) / 128.0)
                .sum();
            sum * WEIGHT / fitted.count().max(1) as f32
        };
        (ear([0, 1]), ear([2, 3]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_dac_is_silent() {
        assert_eq!(Dac::new(DacKind::Covox).output(), (0.0, 0.0));
    }

    #[test]
    fn the_covox_latches_a_write_to_fb_and_ignores_df() {
        let mut d = Dac::new(DacKind::Covox);
        d.write(0x00DF, 0xFF);
        assert_eq!(d.level(), 0x80);
        d.write(0x00FB, 0xFF);
        assert_eq!(d.level(), 0xFF);
    }

    #[test]
    fn the_specdrum_latches_a_write_to_df_and_ignores_fb() {
        let mut d = Dac::new(DacKind::SpecDrum);
        d.write(0x00FB, 0x10);
        assert_eq!(d.level(), 0x80);
        d.write(0x12DF, 0x10); // the high byte is not decoded
        assert_eq!(d.level(), 0x10);
    }

    #[test]
    fn output_spans_the_weight_around_zero() {
        let mut d = Dac::new(DacKind::Covox);
        d.set_level(0);
        assert_eq!(d.output(), (-WEIGHT, -WEIGHT));
        d.set_level(0xFF);
        assert!((d.output().0 - WEIGHT * 127.0 / 128.0).abs() < 1e-6);
    }

    #[test]
    fn a_stereo_board_keeps_its_ears_apart() {
        let mut d = Dac::new(DacKind::Soundrive1);
        d.write(0x001F, 0xFF);
        d.write(0x000F, 0xFF);
        d.write(0x004F, 0x00);
        let (left, right) = d.output();
        assert!(left > 0.49 && (right + 0.25).abs() < 1e-6);
        d.write(0x005F, 0x00);
        assert_eq!(d.output().1, -WEIGHT);
    }
}
