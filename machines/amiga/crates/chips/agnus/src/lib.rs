//! Amiga Agnus: beam counter, DMA enable register, copper, bitplane DMA (blitter follows).
//!
//! Facts B1-B8 and the DMACON rows in `machines/amiga/docs/hardware-facts.md`.
#![forbid(unsafe_code)]

pub mod beam;
pub mod dmacon;

pub use beam::{Beam, BeamEvent, Region};
pub use dmacon::Dmacon;
