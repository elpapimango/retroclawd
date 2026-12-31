//! Sega Mega Drive / Genesis. Design: `docs/superpowers/specs/2026-10-24-sega-genesis-design.md` in the
//! retroclawd repository; every hardware fact used is listed in `docs/hardware-facts.md`.
#![forbid(unsafe_code)]

mod bus;
mod cart;
mod cheat_cart;
mod cheats;
mod config;
mod eeprom;
mod expansion;
mod io;
mod machine;
mod sound;
#[cfg(feature = "debug")]
pub use sound::LAYERS;
pub use sound::LOG_CHIPS;
mod state;
mod tmss;
mod z80bus;
mod z80sys;

pub use bus::{Bus, Stop};
pub use cart::Cart;
pub use cheat_cart::CheatCart;
pub use cheats::{Cheat, parse as parse_cheats};
pub use config::{Config, LINE_CLOCKS, M68K_DIVIDER, Region, Tmss, Z80_DIVIDER, frame_clocks};
pub use expansion::Expansion;
pub use io::{BUTTONS, Io, PadKind};
pub use m68k;
pub use machine::Genesis;
pub use sound::{SAMPLE_MASTER_CLOCKS, Sound};
pub use state::{MAX_STATE_BYTES, StateError};
pub use ym2612::Chip as FmChip;
pub use z80;
pub use z80sys::Z80Sys;
