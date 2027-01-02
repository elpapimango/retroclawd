//! The player's window layer: shader presets, bezels, window layout, the toast queue and `wgpu_front` (winit + wgpu), which
//! owns the window, the picture and the sound. Key and pad routing and hotkeys come from `host::controls`.

pub(crate) use host::controls::{autorun, fold, hotkeys, keys, pads};

mod audio_core;
pub(crate) mod bezel;
mod controllers;
#[cfg(all(
    test,
    feature = "all-machines",
    not(feature = "debug"),
    not(any(
        feature = "variant-arcade",
        feature = "variant-console",
        feature = "variant-home"
    ))
))]
mod example_config;
pub(crate) mod layout;
mod overlay_panels;
mod overlay_state;
pub(crate) mod paste;
pub(crate) mod present;
mod prompt;
pub(crate) mod shader;
mod toast;

pub(crate) use autorun::AutoRunProfile;
pub(crate) use overlay_panels::OverlayPanels;

mod wgpu_front;
pub(crate) use wgpu_front::run_gui;
