//! Pieces shared by the harness binary and by anything that replays the same input script against our own emulator.

pub mod core;

use sha2::{Digest, Sha256};

/// RetroPad button ids (libretro.h `RETRO_DEVICE_ID_JOYPAD_*`).
pub const BUTTONS: [&str; 16] = [
    "b", "y", "select", "start", "up", "down", "left", "right", "a", "x", "l", "r", "l2", "r2",
    "l3", "r3",
];

/// One line per change: `FRAME BUTTON[,BUTTON...]` (`-` for none). The buttons stay held until the next line. Port 1 only.
/// Frames are 1-based: the change applies to the input polled while running frame FRAME.
#[derive(Debug, Default, Clone)]
pub struct InputScript {
    steps: Vec<(u64, u16)>,
}

impl InputScript {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut steps = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut it = line.split_whitespace();
            let frame: u64 = it
                .next()
                .and_then(|f| f.parse().ok())
                .ok_or_else(|| format!("line {}: expected a frame number", n + 1))?;
            let mut mask = 0u16;
            for name in it.next().unwrap_or("-").split(',') {
                let name = name.trim().to_ascii_lowercase();
                if name == "-" || name.is_empty() {
                    continue;
                }
                let id = BUTTONS
                    .iter()
                    .position(|b| *b == name)
                    .ok_or_else(|| format!("line {}: unknown button {name:?}", n + 1))?;
                mask |= 1 << id;
            }
            if steps.last().is_some_and(|(f, _)| *f > frame) {
                return Err(format!("line {}: frames must not go backwards", n + 1));
            }
            steps.push((frame, mask));
        }
        Ok(Self { steps })
    }

    /// The held-button mask (bit = RetroPad id) while frame `frame` (1-based) runs.
    pub fn mask_at(&self, frame: u64) -> u16 {
        self.steps
            .iter()
            .rev()
            .find(|(f, _)| *f <= frame)
            .map_or(0, |(_, m)| *m)
    }
}

/// Pixel formats a libretro core may set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Xrgb1555,
    Xrgb8888,
    Rgb565,
}

/// The picture as packed RGB888 (3 bytes a pixel, rows without padding), whatever the core's format and pitch.
pub fn to_rgb888(
    data: &[u8],
    width: usize,
    height: usize,
    pitch: usize,
    fmt: PixelFormat,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        let row = &data[y * pitch..];
        for x in 0..width {
            let (r, g, b) = match fmt {
                PixelFormat::Xrgb8888 => {
                    let p = u32::from_le_bytes([
                        row[x * 4],
                        row[x * 4 + 1],
                        row[x * 4 + 2],
                        row[x * 4 + 3],
                    ]);
                    ((p >> 16) as u8, (p >> 8) as u8, p as u8)
                }
                PixelFormat::Rgb565 => {
                    let p = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]);
                    let (r, g, b) = ((p >> 11) as u8 & 31, (p >> 5) as u8 & 63, p as u8 & 31);
                    (
                        (r << 3) | (r >> 2),
                        (g << 2) | (g >> 4),
                        (b << 3) | (b >> 2),
                    )
                }
                PixelFormat::Xrgb1555 => {
                    let p = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]);
                    let (r, g, b) = ((p >> 10) as u8 & 31, (p >> 5) as u8 & 31, p as u8 & 31);
                    (
                        (r << 3) | (r >> 2),
                        (g << 3) | (g >> 2),
                        (b << 3) | (b >> 2),
                    )
                }
            };
            out.extend_from_slice(&[r, g, b]);
        }
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of the picture: width and height (u32 LE each) then the RGB888 bytes.
pub fn video_hash(rgb: &[u8], width: usize, height: usize) -> String {
    let mut h = Sha256::new();
    h.update((width as u32).to_le_bytes());
    h.update((height as u32).to_le_bytes());
    h.update(rgb);
    hex(&h.finalize())
}

/// SHA-256 of one frame's interleaved stereo samples as little-endian i16.
pub fn audio_hash(samples: &[i16]) -> String {
    let mut h = Sha256::new();
    for s in samples {
        h.update(s.to_le_bytes());
    }
    hex(&h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_holds_until_next_line() {
        let s = InputScript::parse("10 start\n20 -\n30 a,up # comment\n").unwrap();
        assert_eq!(s.mask_at(9), 0);
        assert_eq!(s.mask_at(10), 1 << 3);
        assert_eq!(s.mask_at(19), 1 << 3);
        assert_eq!(s.mask_at(20), 0);
        assert_eq!(s.mask_at(99), (1 << 8) | (1 << 4));
    }

    #[test]
    fn script_rejects_bad_input() {
        assert!(InputScript::parse("x start").is_err());
        assert!(InputScript::parse("1 turbo").is_err());
        assert!(InputScript::parse("5 a\n3 b").is_err());
    }

    #[test]
    fn rgb565_expands_to_full_range() {
        let px = 0xFFFFu16.to_le_bytes();
        assert_eq!(
            to_rgb888(&px, 1, 1, 2, PixelFormat::Rgb565),
            [255, 255, 255]
        );
        let px = 0xF800u16.to_le_bytes();
        assert_eq!(to_rgb888(&px, 1, 1, 2, PixelFormat::Rgb565), [255, 0, 0]);
    }
}
