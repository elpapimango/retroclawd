//! The machine's configuration and its validation (facts M1-M6).

use sha1::{Digest, Sha1};

pub use agnus::Region;

/// The Kickstart images the family accepts (SHA-1, version label).
pub const KICKSTARTS: [(&str, &str); 3] = [
    (
        "891e9a547772fe0c6c19b610baf8bc4ea7fcb785",
        "Kickstart 1.3 (34.5)",
    ),
    (
        "c5839f5cb98a7a8947065c3ed2f14f5f42e334a1",
        "Kickstart 2.04 (37.175)",
    ),
    (
        "11f9e62cf299f72184835b7b2a70a16333fc0d88",
        "Kickstart 1.2 (33.180)",
    ),
];

#[derive(Clone, Debug)]
pub struct Config {
    pub kickstart: Vec<u8>,
    pub chip_kib: u32,
    pub slow_kib: u32,
    pub fast_kib: u32,
    pub region: Region,
}

impl Config {
    /// An A500 as the owner's defaults: 512 KiB chip, 1 MiB slow, 1 MiB fast (spec, decisions of 2026-12-03).
    #[must_use]
    pub fn a500(kickstart: Vec<u8>) -> Self {
        Self {
            kickstart,
            chip_kib: 512,
            slow_kib: 1024,
            fast_kib: 1024,
            region: Region::Pal,
        }
    }

    /// The SHA-1 of the Kickstart image in lower-case hex.
    #[must_use]
    pub fn kickstart_sha1(&self) -> String {
        Sha1::digest(&self.kickstart)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Refuses a configuration the machine cannot represent, with a message that names the option.
    ///
    /// # Errors
    /// A message naming the offending option and the limit.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_with(true)
    }

    /// `validate`, with the firmware hash check optional (a test ROM is made up).
    ///
    /// # Errors
    /// A message naming the offending option and the limit.
    pub fn validate_with(&self, check_hash: bool) -> Result<(), String> {
        // M1: the original chip set decodes 512 KiB of chip RAM; the ECS Agnus 1 MiB (slice 8), the AGA machines 2 MiB.
        if self.chip_kib != 512 {
            return Err(format!(
                "chip_kib {}: only 512 is supported on the OCS chip set (facts M1)",
                self.chip_kib
            ));
        }
        // M2: the slow window $C00000-$D7FFFF is 1536 KiB (HRM appendix D); cards come in 256 KiB steps here.
        if self.slow_kib > 1536 || !self.slow_kib.is_multiple_of(256) {
            return Err(format!(
                "slow_kib {}: at most 1536, in steps of 256 (facts M2)",
                self.slow_kib
            ));
        }
        // M3: Zorro II memory space is $200000-$9FFFFF, 8 MiB; each board is a power of two from 64 KiB (the autoconfig size code).
        if self.fast_kib > 8192
            || (self.fast_kib != 0 && !(self.fast_kib.is_power_of_two() && self.fast_kib >= 64))
        {
            return Err(format!(
                "fast_kib {}: 0, or a power of two from 64 up to 8192 (one autoconfig board; facts M3)",
                self.fast_kib
            ));
        }
        match self.kickstart.len() {
            262_144 => {}
            524_288 => {}
            n => {
                return Err(format!(
                    "kickstart image of {n} bytes: expected 262144 or 524288"
                ));
            }
        }
        let sha = self.kickstart_sha1();
        if check_hash && !KICKSTARTS.iter().any(|(h, _)| *h == sha) {
            return Err(format!(
                "unknown Kickstart image (SHA-1 {sha}); see docs/firmware.md for the accepted ones"
            ));
        }
        Ok(())
    }
}
