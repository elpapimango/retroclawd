//! Input types every front end converts its own events into: physical keys, mouse buttons and a pressed/just-pressed
//! state container.

mod button_input;
mod keycode;
mod mouse;

pub use button_input::ButtonInput;
pub use keycode::KeyCode;
pub use mouse::MouseButton;
