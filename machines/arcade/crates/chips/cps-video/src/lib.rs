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
    let bytes = |pixel: &u32| {
        let [_, r, g, b] = pixel.to_be_bytes();
        [r, g, b]
    };
    if !vertical {
        let picture = frame.iter().flat_map(bytes).collect();
        return (WIDTH as u32, HEIGHT as u32, picture);
    }
    // a quarter turn to the left: the right edge of the raster is the top of the picture
    // built in the order of the turned picture, a column of the raster at a time
    let mut turned = Vec::with_capacity(frame.len() * 3);
    for x in (0..WIDTH).rev() {
        turned.extend(frame[x..].iter().step_by(WIDTH).flat_map(bytes));
    }
    (HEIGHT as u32, WIDTH as u32, turned)
}
