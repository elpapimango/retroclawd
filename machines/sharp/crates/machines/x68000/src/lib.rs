//! The Sharp X68000 (68000 at 10 or 16.67 MHz) and X68030 (68EC030 at 25 MHz): memory map, interrupts, the scheduler and the
//! glue between the chips. Facts and their sources: `machines/sharp/docs/hardware-facts.md`.
#![forbid(unsafe_code)]

mod audio;
pub mod bus;
mod clock;
mod clock030;
pub mod config;
mod io;
pub mod keyboard;
pub mod machine;
pub mod state;

pub use config::{Config, Execution, Model};
pub use machine::X68000;
