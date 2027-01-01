//! The part of a retroclawd player that does not depend on how the window is drawn.
//!
//! A front end (the Bevy one in `apps/retroclawd`, or any other) owns the window, the picture, the sound device and the
//! raw input events; it turns those into the types of this crate and asks it what the machine should do. Here live the
//! emulation thread and its commands, the adapter bridge, firmware and RomM handling, file dialogs, scripted runs, video
//! recording and (with the `debug` feature) the debuggers.

pub mod adapter_bridge;
pub mod adapters;
pub mod arcade_games;
pub mod builtin_keymaps;
pub mod controls;
#[cfg(feature = "debug-pipe")]
pub mod debug_session;
#[cfg(feature = "debug")]
pub mod debug_source;
#[cfg(feature = "debug")]
pub mod debug_symbols;
#[cfg(feature = "debug")]
pub mod debug_timeline;
#[cfg_attr(not(feature = "debug-ui"), allow(dead_code))]
#[cfg(feature = "debug")]
pub mod debugger;
#[cfg(feature = "debug")]
pub mod debuggers;
#[cfg(not(feature = "debug"))]
#[path = "debuggers_stub.rs"]
pub mod debuggers;
pub mod dialogs;
#[cfg(feature = "debug")]
pub mod dump;
pub mod emu_thread;
pub mod firmware;
pub mod firmware_list;
pub mod host_files;
pub mod input;
pub mod inputs;
pub mod launch;
pub mod listing;
pub mod media_set;
pub mod playlist;
pub mod priority;
pub mod program;
pub mod romm;
pub mod scripted;
pub mod speed;
pub mod util;
pub mod version;
pub mod video_out;
#[cfg(feature = "debug")]
pub mod write_log;
