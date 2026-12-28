//! The player's window layer. The parts every front end shares (shader presets, bezels, window layout, key and pad routing,
//! hotkeys, the toast queue) are always built; a front end is chosen by cargo feature: `frontend-bevy` (`bevy_front`, the Bevy
//! systems) or `frontend-wgpu` (`wgpu_front`, winit + wgpu).

mod audio_core;
pub(crate) mod autorun;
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
mod fold;
pub(crate) mod hotkeys;
mod key_names;
pub(crate) mod keys;
pub(crate) mod layout;
mod overlay_panels;
mod overlay_state;
mod pad_layouts;
pub(crate) mod pads;
pub(crate) mod paste;
pub(crate) mod present;
mod prompt;
pub(crate) mod shader;
mod toast;

#[cfg(feature = "frontend-bevy")]
mod audio;
#[cfg(feature = "frontend-bevy")]
mod bevy_front;
#[cfg(feature = "frontend-bevy")]
mod bevy_input;
#[cfg(feature = "frontend-bevy")]
mod debug_overlay;
#[cfg(feature = "frontend-bevy")]
mod input;
#[cfg(feature = "frontend-bevy")]
mod rec_mark;
#[cfg(feature = "frontend-bevy")]
mod video;
#[cfg(feature = "frontend-bevy")]
mod window;

pub(crate) use autorun::AutoRunProfile;
#[cfg(feature = "frontend-bevy")]
pub(crate) use bevy_front::run_gui;
pub(crate) use overlay_panels::OverlayPanels;

#[cfg(all(feature = "frontend-wgpu", not(feature = "frontend-bevy")))]
mod wgpu_front;
#[cfg(all(feature = "frontend-wgpu", not(feature = "frontend-bevy")))]
pub(crate) use wgpu_front::run_gui;
