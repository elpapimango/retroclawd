//! Commodore Amiga 500 (OCS): the machine crate.
#![forbid(unsafe_code)]

pub mod adf;
pub mod autoconfig;
pub mod blitter;
pub mod bus;
pub mod cd32;
#[cfg(feature = "debug")]
pub use bus::LAYERS;
pub use bus::LOG_CHIPS;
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
pub mod state;

pub use akiko::{Disc, NVRAM_SIZE};
pub use bus::Bus;
pub use config::{Config, Execution, Model, Region};
pub use input::JoyBits;
pub use machine::Amiga;
