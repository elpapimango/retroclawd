//! Gamepads through gilrs, turned into the same `PadState`/`PadAxes` the pad routing (`gui::pads`) works on.

use gilrs::{Axis, Button, GamepadId, Gilrs};

use super::super::pads::{PadAxes, PadAxis, PadButton, PadState};

/// The pads that are plugged in.
pub(crate) struct Pads {
    gilrs: Gilrs,
}

/// One pad, as the routing sees it.
pub(crate) struct PadSnapshot {
    /// A number that stays with the pad while it is plugged in.
    pub(crate) id: u64,
    /// The name a profile gives its USB ids, else the system's.
    pub(crate) name: String,
    pub(crate) state: PadState,
    pub(crate) axes: PadAxes,
}

impl Pads {
    pub(crate) fn new() -> Result<Pads, String> {
        Gilrs::new()
            .map(|gilrs| Pads { gilrs })
            .map_err(|e| e.to_string())
    }

    /// Takes in the events since the last call and describes every connected pad.
    pub(crate) fn poll(&mut self, deadzone: f32) -> Vec<PadSnapshot> {
        while self.gilrs.next_event().is_some() {}
        self.gilrs
            .gamepads()
            .filter(|(_, pad)| pad.is_connected())
            .map(|(id, pad)| {
                let mut state = PadState::default();
                for (button, source) in [
                    (PadButton::Up, Button::DPadUp),
                    (PadButton::Down, Button::DPadDown),
                    (PadButton::Left, Button::DPadLeft),
                    (PadButton::Right, Button::DPadRight),
                    (PadButton::South, Button::South),
                    (PadButton::East, Button::East),
                    (PadButton::West, Button::West),
                    (PadButton::North, Button::North),
                    (PadButton::L1, Button::LeftTrigger),
                    (PadButton::R1, Button::RightTrigger),
                    (PadButton::L2, Button::LeftTrigger2),
                    (PadButton::R2, Button::RightTrigger2),
                    (PadButton::Select, Button::Select),
                    (PadButton::Start, Button::Start),
                    (PadButton::L3, Button::LeftThumb),
                    (PadButton::R3, Button::RightThumb),
                ] {
                    state.set(button, pad.is_pressed(source));
                }
                let value = |axis| pad.value(axis);
                state.set_stick(value(Axis::LeftStickX), value(Axis::LeftStickY), deadzone);
                let mut axes = PadAxes::default();
                // the pad's own Y is up-positive; `PadAxes` is in screen directions
                axes.set(PadAxis::LeftX, value(Axis::LeftStickX));
                axes.set(PadAxis::LeftY, -value(Axis::LeftStickY));
                axes.set(PadAxis::RightX, value(Axis::RightStickX));
                axes.set(PadAxis::RightY, -value(Axis::RightStickY));
                for (axis, button) in [
                    (PadAxis::LeftTrigger, Button::LeftTrigger2),
                    (PadAxis::RightTrigger, Button::RightTrigger2),
                ] {
                    axes.set(
                        axis,
                        pad.button_data(button)
                            .map_or(if pad.is_pressed(button) { 1.0 } else { 0.0 }, |d| {
                                d.value()
                            }),
                    );
                }
                let known = pad
                    .vendor_id()
                    .zip(pad.product_id())
                    .and_then(|(vid, pid)| super::super::controllers::device_name(vid, pid));
                PadSnapshot {
                    id: pad_id(id),
                    name: known.unwrap_or_else(|| pad.name()).to_string(),
                    state,
                    axes,
                }
            })
            .collect()
    }
}

fn pad_id(id: GamepadId) -> u64 {
    usize::from(id) as u64
}
