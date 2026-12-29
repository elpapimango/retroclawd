//! Capcom's CPS-A and CPS-B video chips, as the CPS1 and CPS2 boards both have them: the registers, video RAM, the
//! palette and the three scrolling tile layers (facts C10-C18 in `machines/arcade/docs/hardware-facts.md`). How the
//! layers and sprites are put together is each board's own.
#![forbid(unsafe_code)]

mod chips;
mod layers;
mod sprites;

pub use chips::{Chips, cps_a};
pub use layers::{
    BLANK, CLEAR, COLOUR, GROUP, Gfx, Layer, Painter, Place, TRANSPARENT, TileLayers,
};
pub use sprites::{Look, NO_SPRITE, SpriteBuffer};

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 224;
/// The raster position of the picture's top left pixel (C2).
pub const LEFT: usize = 64;
pub const TOP: usize = 16;
/// The colour behind everything (C17).
pub const BACKGROUND: u16 = 0xBFF;

/// A finished frame of `0x00RRGGBB` pixels as width, height and RGB bytes; `vertical` for a monitor on its side.
pub fn rgb(frame: &[u32], vertical: bool) -> (u32, u32, Vec<u8>) {
    let mut bytes = Vec::with_capacity(frame.len() / 4);
    if !vertical {
        pack(frame, &mut bytes);
        return (WIDTH as u32, HEIGHT as u32, bytes.into_flattened());
    }
    // a quarter turn to the left: the right edge of the raster is the top of the picture; a few lines of it at a time, as
    // a column of the raster is spread over the whole frame
    let mut turned = [0; TURNED * HEIGHT];
    for right in (0..WIDTH).step_by(TURNED).rev() {
        for (y, line) in frame.as_chunks::<WIDTH>().0.iter().enumerate() {
            let columns: &[u32; TURNED] = line[right..].first_chunk().expect("a whole strip");
            for (n, &pixel) in columns.iter().rev().enumerate() {
                turned[n * HEIGHT + y] = pixel;
            }
        }
        pack(&turned, &mut bytes);
    }
    (HEIGHT as u32, WIDTH as u32, bytes.into_flattened())
}

/// Lines of a turned picture made at a time.
const TURNED: usize = 8;
const _: () = assert!(WIDTH.is_multiple_of(TURNED) && HEIGHT.is_multiple_of(4));

/// Adds the red, green and blue bytes of `0x00RRGGBB` pixels, a multiple of 4 of them: four pixels are three words.
fn pack(pixels: &[u32], bytes: &mut Vec<[u8; 12]>) {
    bytes.extend(pixels.as_chunks::<4>().0.iter().map(|&[a, b, c, d]| {
        let words = [a << 8 | b >> 16, b << 16 | c >> 8, c << 24 | d];
        let [x, y, z] = words.map(u32::to_be_bytes);
        [
            x[0], x[1], x[2], x[3], y[0], y[1], y[2], y[3], z[0], z[1], z[2], z[3],
        ]
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_its_pixels_bytes_and_a_vertical_one_is_turned_left() {
        let frame: Vec<u32> = (0..WIDTH * HEIGHT)
            .map(|n| (n as u32).wrapping_mul(0x9E37_79B9) >> 8)
            .collect();
        let bytes = |x: usize, y: usize| frame[y * WIDTH + x].to_be_bytes()[1..].to_vec();
        let (width, height, flat) = rgb(&frame, false);
        assert_eq!((width, height), (WIDTH as u32, HEIGHT as u32));
        let (turned_width, turned_height, turned) = rgb(&frame, true);
        assert_eq!((turned_width, turned_height), (HEIGHT as u32, WIDTH as u32));
        assert_eq!(
            (flat.len(), turned.len()),
            (frame.len() * 3, frame.len() * 3)
        );
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                assert_eq!(flat[(y * WIDTH + x) * 3..][..3], bytes(x, y));
                let at = (WIDTH - 1 - x) * HEIGHT + y;
                assert_eq!(turned[at * 3..][..3], bytes(x, y));
            }
        }
    }
}
