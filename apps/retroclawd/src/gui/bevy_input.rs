//! The seam between Bevy's input and the host crate's: the key-routing code works on `host::input` types, and this
//! module fills them from what Bevy reports. A different front end writes its own version of this file (see
//! `crates/host`).

use std::ops::{Deref, DerefMut};

use bevy::input::ButtonInput as BevyButtons;
use bevy::input::keyboard::KeyCode as BevyKey;
use bevy::input::mouse::MouseButton as BevyMouse;
use bevy::prelude::{Res, ResMut, Resource};
use host::input::{ButtonInput, KeyCode as HostKey, MouseButton as HostMouse};

/// The keyboard as the host crate sees it: updated from Bevy's every frame by [`sync_keyboard`].
#[derive(Resource, Default)]
pub(crate) struct HostKeyboard(pub(crate) ButtonInput<HostKey>);

impl Deref for HostKeyboard {
    type Target = ButtonInput<HostKey>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for HostKeyboard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Copies this frame's key transitions from Bevy into the host keyboard. Runs after Bevy has read the window's events.
pub(crate) fn sync_keyboard(bevy: Res<BevyButtons<BevyKey>>, mut keyboard: ResMut<HostKeyboard>) {
    keyboard.clear();
    for key in bevy.get_just_pressed().filter_map(|k| key(*k)) {
        keyboard.press(key);
    }
    for key in bevy.get_just_released().filter_map(|k| key(*k)) {
        keyboard.release(key);
    }
}

/// Bevy's key as the host's (`None` for a key Bevy cannot name).
pub(crate) fn key(key: BevyKey) -> Option<HostKey> {
    Some(match key {
        BevyKey::Backquote => HostKey::Backquote,
        BevyKey::Backslash => HostKey::Backslash,
        BevyKey::BracketLeft => HostKey::BracketLeft,
        BevyKey::BracketRight => HostKey::BracketRight,
        BevyKey::Comma => HostKey::Comma,
        BevyKey::Digit0 => HostKey::Digit0,
        BevyKey::Digit1 => HostKey::Digit1,
        BevyKey::Digit2 => HostKey::Digit2,
        BevyKey::Digit3 => HostKey::Digit3,
        BevyKey::Digit4 => HostKey::Digit4,
        BevyKey::Digit5 => HostKey::Digit5,
        BevyKey::Digit6 => HostKey::Digit6,
        BevyKey::Digit7 => HostKey::Digit7,
        BevyKey::Digit8 => HostKey::Digit8,
        BevyKey::Digit9 => HostKey::Digit9,
        BevyKey::Equal => HostKey::Equal,
        BevyKey::IntlBackslash => HostKey::IntlBackslash,
        BevyKey::IntlRo => HostKey::IntlRo,
        BevyKey::IntlYen => HostKey::IntlYen,
        BevyKey::KeyA => HostKey::KeyA,
        BevyKey::KeyB => HostKey::KeyB,
        BevyKey::KeyC => HostKey::KeyC,
        BevyKey::KeyD => HostKey::KeyD,
        BevyKey::KeyE => HostKey::KeyE,
        BevyKey::KeyF => HostKey::KeyF,
        BevyKey::KeyG => HostKey::KeyG,
        BevyKey::KeyH => HostKey::KeyH,
        BevyKey::KeyI => HostKey::KeyI,
        BevyKey::KeyJ => HostKey::KeyJ,
        BevyKey::KeyK => HostKey::KeyK,
        BevyKey::KeyL => HostKey::KeyL,
        BevyKey::KeyM => HostKey::KeyM,
        BevyKey::KeyN => HostKey::KeyN,
        BevyKey::KeyO => HostKey::KeyO,
        BevyKey::KeyP => HostKey::KeyP,
        BevyKey::KeyQ => HostKey::KeyQ,
        BevyKey::KeyR => HostKey::KeyR,
        BevyKey::KeyS => HostKey::KeyS,
        BevyKey::KeyT => HostKey::KeyT,
        BevyKey::KeyU => HostKey::KeyU,
        BevyKey::KeyV => HostKey::KeyV,
        BevyKey::KeyW => HostKey::KeyW,
        BevyKey::KeyX => HostKey::KeyX,
        BevyKey::KeyY => HostKey::KeyY,
        BevyKey::KeyZ => HostKey::KeyZ,
        BevyKey::Minus => HostKey::Minus,
        BevyKey::Period => HostKey::Period,
        BevyKey::Quote => HostKey::Quote,
        BevyKey::Semicolon => HostKey::Semicolon,
        BevyKey::Slash => HostKey::Slash,
        BevyKey::AltLeft => HostKey::AltLeft,
        BevyKey::AltRight => HostKey::AltRight,
        BevyKey::Backspace => HostKey::Backspace,
        BevyKey::CapsLock => HostKey::CapsLock,
        BevyKey::ContextMenu => HostKey::ContextMenu,
        BevyKey::ControlLeft => HostKey::ControlLeft,
        BevyKey::ControlRight => HostKey::ControlRight,
        BevyKey::Enter => HostKey::Enter,
        BevyKey::SuperLeft => HostKey::SuperLeft,
        BevyKey::SuperRight => HostKey::SuperRight,
        BevyKey::ShiftLeft => HostKey::ShiftLeft,
        BevyKey::ShiftRight => HostKey::ShiftRight,
        BevyKey::Space => HostKey::Space,
        BevyKey::Tab => HostKey::Tab,
        BevyKey::Convert => HostKey::Convert,
        BevyKey::KanaMode => HostKey::KanaMode,
        BevyKey::Lang1 => HostKey::Lang1,
        BevyKey::Lang2 => HostKey::Lang2,
        BevyKey::Lang3 => HostKey::Lang3,
        BevyKey::Lang4 => HostKey::Lang4,
        BevyKey::Lang5 => HostKey::Lang5,
        BevyKey::NonConvert => HostKey::NonConvert,
        BevyKey::Delete => HostKey::Delete,
        BevyKey::End => HostKey::End,
        BevyKey::Help => HostKey::Help,
        BevyKey::Home => HostKey::Home,
        BevyKey::Insert => HostKey::Insert,
        BevyKey::PageDown => HostKey::PageDown,
        BevyKey::PageUp => HostKey::PageUp,
        BevyKey::ArrowDown => HostKey::ArrowDown,
        BevyKey::ArrowLeft => HostKey::ArrowLeft,
        BevyKey::ArrowRight => HostKey::ArrowRight,
        BevyKey::ArrowUp => HostKey::ArrowUp,
        BevyKey::NumLock => HostKey::NumLock,
        BevyKey::Numpad0 => HostKey::Numpad0,
        BevyKey::Numpad1 => HostKey::Numpad1,
        BevyKey::Numpad2 => HostKey::Numpad2,
        BevyKey::Numpad3 => HostKey::Numpad3,
        BevyKey::Numpad4 => HostKey::Numpad4,
        BevyKey::Numpad5 => HostKey::Numpad5,
        BevyKey::Numpad6 => HostKey::Numpad6,
        BevyKey::Numpad7 => HostKey::Numpad7,
        BevyKey::Numpad8 => HostKey::Numpad8,
        BevyKey::Numpad9 => HostKey::Numpad9,
        BevyKey::NumpadAdd => HostKey::NumpadAdd,
        BevyKey::NumpadBackspace => HostKey::NumpadBackspace,
        BevyKey::NumpadClear => HostKey::NumpadClear,
        BevyKey::NumpadClearEntry => HostKey::NumpadClearEntry,
        BevyKey::NumpadComma => HostKey::NumpadComma,
        BevyKey::NumpadDecimal => HostKey::NumpadDecimal,
        BevyKey::NumpadDivide => HostKey::NumpadDivide,
        BevyKey::NumpadEnter => HostKey::NumpadEnter,
        BevyKey::NumpadEqual => HostKey::NumpadEqual,
        BevyKey::NumpadHash => HostKey::NumpadHash,
        BevyKey::NumpadMemoryAdd => HostKey::NumpadMemoryAdd,
        BevyKey::NumpadMemoryClear => HostKey::NumpadMemoryClear,
        BevyKey::NumpadMemoryRecall => HostKey::NumpadMemoryRecall,
        BevyKey::NumpadMemoryStore => HostKey::NumpadMemoryStore,
        BevyKey::NumpadMemorySubtract => HostKey::NumpadMemorySubtract,
        BevyKey::NumpadMultiply => HostKey::NumpadMultiply,
        BevyKey::NumpadParenLeft => HostKey::NumpadParenLeft,
        BevyKey::NumpadParenRight => HostKey::NumpadParenRight,
        BevyKey::NumpadStar => HostKey::NumpadStar,
        BevyKey::NumpadSubtract => HostKey::NumpadSubtract,
        BevyKey::Escape => HostKey::Escape,
        BevyKey::Fn => HostKey::Fn,
        BevyKey::FnLock => HostKey::FnLock,
        BevyKey::PrintScreen => HostKey::PrintScreen,
        BevyKey::ScrollLock => HostKey::ScrollLock,
        BevyKey::Pause => HostKey::Pause,
        BevyKey::BrowserBack => HostKey::BrowserBack,
        BevyKey::BrowserFavorites => HostKey::BrowserFavorites,
        BevyKey::BrowserForward => HostKey::BrowserForward,
        BevyKey::BrowserHome => HostKey::BrowserHome,
        BevyKey::BrowserRefresh => HostKey::BrowserRefresh,
        BevyKey::BrowserSearch => HostKey::BrowserSearch,
        BevyKey::BrowserStop => HostKey::BrowserStop,
        BevyKey::Eject => HostKey::Eject,
        BevyKey::LaunchApp1 => HostKey::LaunchApp1,
        BevyKey::LaunchApp2 => HostKey::LaunchApp2,
        BevyKey::LaunchMail => HostKey::LaunchMail,
        BevyKey::MediaPlayPause => HostKey::MediaPlayPause,
        BevyKey::MediaSelect => HostKey::MediaSelect,
        BevyKey::MediaStop => HostKey::MediaStop,
        BevyKey::MediaTrackNext => HostKey::MediaTrackNext,
        BevyKey::MediaTrackPrevious => HostKey::MediaTrackPrevious,
        BevyKey::Power => HostKey::Power,
        BevyKey::Sleep => HostKey::Sleep,
        BevyKey::AudioVolumeDown => HostKey::AudioVolumeDown,
        BevyKey::AudioVolumeMute => HostKey::AudioVolumeMute,
        BevyKey::AudioVolumeUp => HostKey::AudioVolumeUp,
        BevyKey::WakeUp => HostKey::WakeUp,
        BevyKey::Meta => HostKey::Meta,
        BevyKey::Hyper => HostKey::Hyper,
        BevyKey::Turbo => HostKey::Turbo,
        BevyKey::Abort => HostKey::Abort,
        BevyKey::Resume => HostKey::Resume,
        BevyKey::Suspend => HostKey::Suspend,
        BevyKey::Again => HostKey::Again,
        BevyKey::Copy => HostKey::Copy,
        BevyKey::Cut => HostKey::Cut,
        BevyKey::Find => HostKey::Find,
        BevyKey::Open => HostKey::Open,
        BevyKey::Paste => HostKey::Paste,
        BevyKey::Props => HostKey::Props,
        BevyKey::Select => HostKey::Select,
        BevyKey::Undo => HostKey::Undo,
        BevyKey::Hiragana => HostKey::Hiragana,
        BevyKey::Katakana => HostKey::Katakana,
        BevyKey::F1 => HostKey::F1,
        BevyKey::F2 => HostKey::F2,
        BevyKey::F3 => HostKey::F3,
        BevyKey::F4 => HostKey::F4,
        BevyKey::F5 => HostKey::F5,
        BevyKey::F6 => HostKey::F6,
        BevyKey::F7 => HostKey::F7,
        BevyKey::F8 => HostKey::F8,
        BevyKey::F9 => HostKey::F9,
        BevyKey::F10 => HostKey::F10,
        BevyKey::F11 => HostKey::F11,
        BevyKey::F12 => HostKey::F12,
        BevyKey::F13 => HostKey::F13,
        BevyKey::F14 => HostKey::F14,
        BevyKey::F15 => HostKey::F15,
        BevyKey::F16 => HostKey::F16,
        BevyKey::F17 => HostKey::F17,
        BevyKey::F18 => HostKey::F18,
        BevyKey::F19 => HostKey::F19,
        BevyKey::F20 => HostKey::F20,
        BevyKey::F21 => HostKey::F21,
        BevyKey::F22 => HostKey::F22,
        BevyKey::F23 => HostKey::F23,
        BevyKey::F24 => HostKey::F24,
        BevyKey::F25 => HostKey::F25,
        BevyKey::F26 => HostKey::F26,
        BevyKey::F27 => HostKey::F27,
        BevyKey::F28 => HostKey::F28,
        BevyKey::F29 => HostKey::F29,
        BevyKey::F30 => HostKey::F30,
        BevyKey::F31 => HostKey::F31,
        BevyKey::F32 => HostKey::F32,
        BevyKey::F33 => HostKey::F33,
        BevyKey::F34 => HostKey::F34,
        BevyKey::F35 => HostKey::F35,
        _ => return None,
    })
}

/// Bevy's mouse button as the host's.
pub(crate) fn mouse(button: BevyMouse) -> HostMouse {
    match button {
        BevyMouse::Left => HostMouse::Left,
        BevyMouse::Right => HostMouse::Right,
        BevyMouse::Middle => HostMouse::Middle,
        BevyMouse::Back => HostMouse::Back,
        BevyMouse::Forward => HostMouse::Forward,
        BevyMouse::Other(n) => HostMouse::Other(n),
    }
}

/// The file dialogs, as a Bevy resource.
#[derive(Resource)]
pub(crate) struct FileDialogsRes(pub(crate) crate::dialogs::FileDialogs);

impl Deref for FileDialogsRes {
    type Target = crate::dialogs::FileDialogs;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
