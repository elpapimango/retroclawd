//! Commodore Amiga 500 (OCS): the machine crate.
#![forbid(unsafe_code)]

pub mod adf;
pub mod autoconfig;
pub mod blitter;
pub mod bus;
pub mod config;
pub mod custom;
pub mod diskdma;
pub mod drive;
pub mod input;
pub mod keyboard;
pub mod keycodes;
pub mod machine;
pub mod mixer;
pub mod regnames;
pub mod rtc;

pub use bus::Bus;
pub use config::{Config, Model, Region};
pub use input::JoyBits;
pub use machine::Amiga;
