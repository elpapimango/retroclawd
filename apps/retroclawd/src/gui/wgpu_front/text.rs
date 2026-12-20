//! Text as an RGBA picture, drawn with an 8x8 bitmap font: the player's messages ("Paused", "Volume 70%"), the
//! recording mark and the debug overlay. No font files, no text layout.

use font8x8::legacy::{BASIC_LEGACY, LATIN_LEGACY};

/// A rendered line: size and RGBA bytes (straight alpha, sRGB).
pub(crate) struct Line {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// The glyph rows of `c` (bit 0 is the left pixel); `?` for what the font lacks.
fn glyph(c: char) -> [u8; 8] {
    match c as u32 {
        n @ 0x20..=0x7E => BASIC_LEGACY[n as usize],
        n @ 0xA0..=0xFF => LATIN_LEGACY[(n - 0xA0) as usize],
        _ => BASIC_LEGACY[b'?' as usize],
    }
}

/// `text` (lines split at `\n`) in `foreground` over `background` (both RGBA), every font pixel `scale` pixels square, with
/// `pad_x` and `pad_y` pixels of background around it.
pub(crate) fn render(
    text: &str,
    scale: u32,
    pad_x: u32,
    pad_y: u32,
    foreground: [u8; 4],
    background: [u8; 4],
) -> Line {
    let scale = scale.max(1);
    let lines: Vec<Vec<char>> = text.split('\n').map(|l| l.chars().collect()).collect();
    let columns = lines.iter().map(Vec::len).max().unwrap_or(0) as u32;
    let count = lines.len() as u32;
    let width = columns * 8 * scale + 2 * pad_x;
    // one pixel row of leading between lines
    let height = count * 8 * scale + (count - 1) * scale + 2 * pad_y;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        rgba.extend_from_slice(&background);
    }
    for (line, chars) in lines.iter().enumerate() {
        let top = pad_y + line as u32 * 9 * scale;
        for (index, c) in chars.iter().enumerate() {
            let rows = glyph(*c);
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..8u32 {
                    if bits >> col & 1 == 0 {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let x = pad_x + (index as u32 * 8 + col) * scale + dx;
                            let y = top + row as u32 * scale + dy;
                            let at = ((y * width + x) * 4) as usize;
                            rgba[at..at + 4].copy_from_slice(&foreground);
                        }
                    }
                }
            }
        }
    }
    Line {
        width,
        height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_eight_pixels_a_character_and_padded() {
        let line = render("Hi", 2, 10, 5, [255; 4], [0, 0, 0, 160]);
        assert_eq!((line.width, line.height), (2 * 16 + 20, 16 + 10));
        assert_eq!(line.rgba.len(), (line.width * line.height * 4) as usize);
        // the corner is background, and some pixel inside is text
        assert_eq!(&line.rgba[..4], &[0, 0, 0, 160]);
        assert!(line.rgba.chunks(4).any(|p| p == [255; 4]));
    }

    #[test]
    fn lines_stack_with_a_row_of_leading() {
        let line = render("ab\nc", 1, 0, 0, [255; 4], [0, 0, 0, 0]);
        assert_eq!((line.width, line.height), (16, 17));
    }

    #[test]
    fn what_the_font_lacks_is_a_question_mark() {
        assert_eq!(glyph('\u{4e2d}'), glyph('?'));
        assert_eq!(glyph('é'), LATIN_LEGACY[(0xE9 - 0xA0) as usize]);
    }
}
