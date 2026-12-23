//! How a Game Gear shows a Master System picture on its own screen (fact G1, SMS Power's "GGLCD" page). The source is 256
//! pixels wide; 8 columns go from each side and every 3 of the rest become 2, each output pixel taking whole colour
//! channels from single source pixels. A 192-line picture gets 13 lines of border above and below, a 224-line one loses 3
//! at each end, and those 218 lines become 146 by taking two of every three. No reference emulator does this.

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;
/// Lines before shrinking.
const LINES: usize = 218;

/// Shrinks a 256-wide RGB picture of `height` lines; `border` fills the lines the picture does not reach.
pub fn shrink(height: usize, rgb: &[u8], border: [u8; 3]) -> Vec<u8> {
    let above = (LINES as isize - height as isize) / 2;
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 3);
    // the screen is documented as 146 lines and shows 144 here: one goes at each end
    for y in 1..=HEIGHT {
        let line = (y * 3 / 2) as isize - above;
        let row = (0..height as isize)
            .contains(&line)
            .then(|| &rgb[line as usize * 256 * 3..][..256 * 3]);
        let pixel = |x: usize| -> [u8; 3] {
            row.map_or(border, |r| [r[x * 3], r[x * 3 + 1], r[x * 3 + 2]])
        };
        for x in (8..248).step_by(3) {
            let (a, b, c) = (pixel(x), pixel(x + 1), pixel(x + 2));
            out.extend_from_slice(&[a[0], a[1], b[2], b[0], c[1], c[2]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_pixels_become_two_by_channel_and_the_border_pads_a_short_picture() {
        let mut rgb = vec![0u8; 256 * 192 * 3];
        for line in rgb.chunks_mut(256 * 3) {
            line[8 * 3..11 * 3].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        }
        let out = shrink(192, &rgb, [50, 60, 70]);
        assert_eq!(out.len(), WIDTH * HEIGHT * 3);
        assert_eq!(&out[..6], [50, 60, 70, 50, 60, 70], "above the picture");
        assert_eq!(&out[72 * WIDTH * 3..][..6], [1, 2, 6, 4, 8, 9]);
    }
}
