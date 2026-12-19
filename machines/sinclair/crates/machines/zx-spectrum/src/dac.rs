//! Byte-wide DAC peripherals: the Covox and the SpecDrum.
//!
//! Both are an 8-bit latch feeding a digital-to-analogue converter, written with `OUT`. Facts (rows D1-D4 in
//! `machines/sinclair/docs/ay-stereo.md`): the ports come from the ZX Spectrum Next's port table
//! (`ZXSpectrumNextTests/ports.txt`, "These i/o ports originate in various spectrum peripherals"), a secondary source `[H]`:
//! the SpecDrum is port `0xDF`, the Covox of the Pentagon and ATM is port `0xFB`, both mono. Nothing was read
//! about how many address lines each board decodes; the whole low byte is compared here `[?]`.

/// Which peripheral is fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DacKind {
    /// Port `0xFB`.
    Covox,
    /// Port `0xDF`.
    SpecDrum,
}

impl DacKind {
    /// The low byte of the port the latch answers on.
    pub fn port(self) -> u8 {
        match self {
            DacKind::Covox => 0xFB,
            DacKind::SpecDrum => 0xDF,
        }
    }
}

/// The level the latch holds before the program writes it: the middle of the range, so a machine with the
/// peripheral fitted is as quiet as one without (a decision: the real latch's power-on value is not documented).
const SILENCE: u8 = 0x80;
/// Full scale of the DAC in the mix, as the AY's weight is 0.5 (a decision, like the AY's).
const WEIGHT: f32 = 0.5;

pub struct Dac {
    kind: DacKind,
    level: u8,
}

impl Dac {
    pub fn new(kind: DacKind) -> Self {
        Self {
            kind,
            level: SILENCE,
        }
    }

    /// An `OUT` to `port`: the latch takes the byte when the low byte is the board's port.
    pub fn write(&mut self, port: u16, value: u8) {
        if port & 0x00FF == u16::from(self.kind.port()) {
            self.level = value;
        }
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn set_level(&mut self, level: u8) {
        self.level = level;
    }

    /// The converter's output for the mix, `-WEIGHT..=WEIGHT`, zero at the middle of the range.
    pub fn output(&self) -> f32 {
        (f32::from(self.level) - 128.0) / 128.0 * WEIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_dac_is_silent() {
        assert_eq!(Dac::new(DacKind::Covox).output(), 0.0);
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
        assert_eq!(d.output(), -WEIGHT);
        d.set_level(0xFF);
        assert!((d.output() - WEIGHT * 127.0 / 128.0).abs() < 1e-6);
    }
}
