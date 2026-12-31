//! Amiga Agnus: beam counter, DMA enable register, copper, bitplane DMA (blitter follows).
//!
//! Facts B1-B8 and the DMACON rows in `machines/amiga/docs/hardware-facts.md`.
#![forbid(unsafe_code)]

pub mod beam;
pub mod bitplane;
pub mod copper;
pub mod dmacon;
pub mod sprite;

pub use beam::{Beam, BeamEvent, Programmed, Region};
pub use bitplane::{Bitplane, Fetch};
pub use copper::{ChipBus, Copper, CopperAction};
pub use dmacon::Dmacon;
pub use sprite::{SpriteDma, SpriteWrite};
