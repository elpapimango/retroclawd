//! The machine's configuration and its validation (facts M1-M6).

use sha1::{Digest, Sha1};

pub use agnus::Region;

/// The Kickstart images the adapter accepts (SHA-1, version label).
pub const KICKSTARTS: [(&str, &str); 5] = [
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
    (
        "e21545723fe8374e91342617604f1b3d703094f1",
        "Kickstart 3.1 (40.68, A1200)",
    ),
    (
        "3525be8887f79b5929e017b42380a79edfee542d",
        "Kickstart 3.1 (40.60, CD32)",
    ),
];

/// The CD32's second ROM, at `$E00000` (SHA-1, version label).
pub const EXTENDED_ROMS: [(&str, &str); 1] = [(
    "5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f",
    "CD32 extended ROM (40.60)",
)];

/// How closely the machine keeps time (fact Z1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Execution {
    /// Every device at its own rate (the default).
    #[default]
    Accurate,
    /// A blit is busy for one colour clock and a disk transfer completes where it starts; the picture, the audio and the processor are as in
    /// `Accurate`. A program that times itself against the blitter or the disk rate may differ.
    Fast,
}

/// The machine the configuration describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Model {
    /// OCS chip set, 68000 (bus-cycle exact core).
    #[default]
    A500,
    /// ECS chip set (8372A Agnus, 8373 Denise), 68000: the A500 Plus (facts V11, V12).
    A500Plus,
    /// AGA chip set, 68EC020 (24-bit address bus), Gayle.
    A1200,
    /// The CD32: the A1200's chips with Akiko, a CD drive and the extended ROM instead of Gayle, the clock and the floppy (facts AK).
    Cd32,
}

impl Model {
    /// The AGA chip set with the 68EC020: the A1200 and the CD32.
    #[must_use]
    pub fn is_aga(self) -> bool {
        matches!(self, Model::A1200 | Model::Cd32)
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub kickstart: Vec<u8>,
    pub chip_kib: u32,
    pub slow_kib: u32,
    pub fast_kib: u32,
    pub region: Region,
    pub model: Model,
    /// The clock's start time, Unix seconds (default 2000-01-01 00:00:00 UTC, so a run is reproducible).
    pub rtc_time: i64,
    pub execution: Execution,
    /// The CD32's extended ROM; empty on the other models.
    pub extended_rom: Vec<u8>,
    /// The CD drive reads at double speed whatever it is asked (fact AK7).
    pub cd_double: bool,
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
            model: Model::A500,
            rtc_time: crate::rtc::DEFAULT_TIME,
            execution: Execution::Accurate,
            extended_rom: Vec::new(),
            cd_double: false,
        }
    }

    /// An A500 Plus: the ECS chip set and 1 MiB of chip RAM, no slow RAM, 1 MiB fast (fact V12; the machine's own boards).
    #[must_use]
    pub fn a500_plus(kickstart: Vec<u8>) -> Self {
        Self {
            chip_kib: 1024,
            slow_kib: 0,
            model: Model::A500Plus,
            ..Self::a500(kickstart)
        }
    }

    /// An A1200 as the owner's defaults: 2 MiB chip, no slow RAM, 2 MiB fast (spec section 3).
    #[must_use]
    pub fn a1200(kickstart: Vec<u8>) -> Self {
        Self {
            chip_kib: 2048,
            slow_kib: 0,
            fast_kib: 2048,
            model: Model::A1200,
            ..Self::a500(kickstart)
        }
    }

    /// A CD32 as it was sold: 2 MiB chip RAM and nothing else.
    #[must_use]
    pub fn cd32(kickstart: Vec<u8>, extended_rom: Vec<u8>) -> Self {
        Self {
            fast_kib: 0,
            model: Model::Cd32,
            extended_rom,
            ..Self::a1200(kickstart)
        }
    }

    /// The SHA-1 of the Kickstart image in lower-case hex.
    #[must_use]
    pub fn kickstart_sha1(&self) -> String {
        Self::hex_sha1(&self.kickstart)
    }

    fn hex_sha1(bytes: &[u8]) -> String {
        Sha1::digest(bytes)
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
        let (chip_ok, chip_note) = match self.model {
            Model::A500 => (
                self.chip_kib == 512,
                "only 512 is supported on the OCS chip set",
            ),
            Model::A500Plus => (
                matches!(self.chip_kib, 512 | 1024),
                "512 or 1024 on the ECS chip set",
            ),
            Model::A1200 => (
                matches!(self.chip_kib, 512 | 1024 | 2048),
                "512, 1024 or 2048 on the AGA chip set",
            ),
            Model::Cd32 => (self.chip_kib == 2048, "the CD32 has 2048"),
        };
        if !chip_ok {
            return Err(format!(
                "chip_kib {}: {chip_note} (facts M1)",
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
        let cd32 = self.model == Model::Cd32;
        if cd32 != !self.extended_rom.is_empty() || cd32 && self.extended_rom.len() != 524_288 {
            return Err(format!(
                "extended ROM image of {} bytes: the CD32 needs one of 524288, the other models none",
                self.extended_rom.len()
            ));
        }
        let ext = Self::hex_sha1(&self.extended_rom);
        if check_hash && cd32 && !EXTENDED_ROMS.iter().any(|(h, _)| *h == ext) {
            return Err(format!(
                "unknown CD32 extended ROM image (SHA-1 {ext}); see docs/firmware.md for the accepted one"
            ));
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
