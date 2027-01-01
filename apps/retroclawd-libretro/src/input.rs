//! Pads, mouse and keyboard, from the frontend's polling and key events to the machine's key names.

use std::ffi::{CString, c_uint};
use std::ptr;

use adapter_api::MachineProfile;
use app_config::AppConfig;
use host::controls::hotkeys::{HotkeyState, Hotkeys};
use host::controls::keys::{KeyBindings, KeyNames, KeyRouter, LogicalKeys};
use host::controls::pad_layouts;
use host::controls::pads::{
    MAX_PADS, PadAxes, PadAxis, PadBindings, PadButton, PadRouter, PadState,
};
use host::emu_thread::MouseEvent;
use host::input::{ButtonInput, KeyCode, MouseButton};

use crate::ffi::{self, env};
use crate::frontend;

/// A RetroPad button's id and the button in the same place on rcd's pads. The RetroPad is a Super Nintendo pad: its B is
/// the lower button, its Y the left one.
const BUTTONS: [(c_uint, PadButton); 16] = [
    (0, PadButton::South),
    (1, PadButton::West),
    (2, PadButton::Select),
    (3, PadButton::Start),
    (4, PadButton::Up),
    (5, PadButton::Down),
    (6, PadButton::Left),
    (7, PadButton::Right),
    (8, PadButton::East),
    (9, PadButton::North),
    (10, PadButton::L1),
    (11, PadButton::R1),
    (12, PadButton::L2),
    (13, PadButton::R2),
    (14, PadButton::L3),
    (15, PadButton::R3),
];

/// The host key of a libretro key code (`RETROK_*`): the key at that place of a US keyboard.
pub fn key_code(code: c_uint) -> Option<KeyCode> {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    const KEYPAD: [KeyCode; 17] = [
        Numpad0,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad4,
        Numpad5,
        Numpad6,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadDecimal,
        NumpadDivide,
        NumpadMultiply,
        NumpadSubtract,
        NumpadAdd,
        NumpadEnter,
        NumpadEqual,
    ];
    const FUNCTION: [KeyCode; 15] = [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15,
    ];
    let of = |table: &[KeyCode], first: c_uint| table.get((code - first) as usize).copied();
    match code {
        97..=122 => of(&LETTERS, 97),
        48..=57 => of(&DIGITS, 48),
        256..=272 => of(&KEYPAD, 256),
        282..=296 => of(&FUNCTION, 282),
        8 => Some(Backspace),
        9 => Some(Tab),
        13 => Some(Enter),
        19 | 318 => Some(Pause),
        27 => Some(Escape),
        32 => Some(Space),
        39 | 34 => Some(Quote),
        44 | 60 => Some(Comma),
        45 | 95 => Some(Minus),
        46 | 62 => Some(Period),
        47 | 63 => Some(Slash),
        58 | 59 => Some(Semicolon),
        61 | 43 => Some(Equal),
        91 | 123 => Some(BracketLeft),
        92 | 124 => Some(Backslash),
        93 | 125 => Some(BracketRight),
        96 | 126 => Some(Backquote),
        127 => Some(Delete),
        273 => Some(ArrowUp),
        274 => Some(ArrowDown),
        275 => Some(ArrowRight),
        276 => Some(ArrowLeft),
        277 => Some(Insert),
        278 => Some(Home),
        279 => Some(End),
        280 => Some(PageUp),
        281 => Some(PageDown),
        300 => Some(NumLock),
        301 => Some(CapsLock),
        302 => Some(ScrollLock),
        303 => Some(ShiftRight),
        304 => Some(ShiftLeft),
        305 => Some(ControlRight),
        306 => Some(ControlLeft),
        307 | 313 => Some(AltRight),
        308 => Some(AltLeft),
        309 | 312 => Some(SuperRight),
        310 | 311 => Some(SuperLeft),
        315 => Some(Help),
        316 | 317 => Some(PrintScreen),
        319 | 314 => Some(ContextMenu),
        323 => Some(IntlBackslash),
        _ => None,
    }
}

/// What a frame's input comes to.
#[derive(Default)]
pub struct Events {
    pub keys: Vec<(String, bool)>,
    /// Mouse motion and buttons, and the analogue axes of pads.
    pub others: Vec<MouseEvent>,
}

pub struct Input {
    keyboard: ButtonInput<KeyCode>,
    /// Key events since the last frame.
    queue: Vec<(KeyCode, bool)>,
    router: KeyRouter,
    hotkeys: HotkeyState,
    logical: LogicalKeys,
    pads: PadRouter,
    mouse: [bool; 3],
    bitmasks: bool,
}

impl Input {
    pub fn new(
        profile: &MachineProfile,
        names: &[adapter_api::MachineKeyInfo],
    ) -> Result<Self, String> {
        let config = AppConfig::default();
        let machine = profile.machine_id.as_str();
        let names = key_names(profile, names);
        let hotkeys = Hotkeys::resolve(&config, machine)?;
        let keys = KeyBindings::resolve(&config, machine, &names, &hotkeys, &[])?;
        let pads = PadBindings::resolve(&config, machine, &names)?;
        describe(machine, &names);
        Ok(Input {
            keyboard: ButtonInput::default(),
            queue: Vec::new(),
            router: KeyRouter::new(keys),
            hotkeys: HotkeyState::default(),
            logical: LogicalKeys::default(),
            pads: PadRouter::new(pads),
            mouse: [false; 3],
            bitmasks: frontend::environment(env::GET_INPUT_BITMASKS, &mut 0u8),
        })
    }

    pub fn router(&self) -> &KeyRouter {
        &self.router
    }

    pub fn key(&mut self, code: c_uint, down: bool) {
        if let Some(key) = key_code(code) {
            self.queue.push((key, down));
        }
    }

    /// Reads the devices of this frame. `ports` is what the player plugged into each port.
    pub fn frame(&mut self, ports: &[c_uint]) -> Events {
        // a key that went down and up between two frames stays down for one, or the machine would never see it
        let mut pressed = Vec::new();
        for (key, down) in std::mem::take(&mut self.queue) {
            if down {
                self.keyboard.press(key);
                pressed.push(key);
            } else if pressed.contains(&key) {
                self.queue.push((key, false));
            } else {
                self.keyboard.release(key);
            }
        }
        let mut keys = self
            .router
            .route(&self.keyboard, &self.hotkeys, &self.logical);
        self.keyboard.clear();

        let mut states = Vec::new();
        let mut axes = Vec::new();
        for (slot, port) in (1..=MAX_PADS).zip(0..) {
            if ports.get(port as usize) == Some(&ffi::DEVICE_NONE) {
                continue;
            }
            let (state, stick) = self.pad(port);
            states.push((slot, state));
            axes.push((slot, stick));
        }
        let (releases, presses) = self.pads.route(&states);
        keys.extend(self.router.apply(releases, presses));
        let mut others: Vec<MouseEvent> = self
            .pads
            .route_axes(&axes)
            .into_iter()
            .map(|(axis, value)| MouseEvent::Axis { axis, value })
            .collect();
        self.mouse(&mut others);
        Events { keys, others }
    }

    fn pad(&self, port: c_uint) -> (PadState, PadAxes) {
        let button = |id| frontend::input(port, ffi::DEVICE_JOYPAD, 0, id);
        let mask = if self.bitmasks {
            button(ffi::JOYPAD_MASK) as u16
        } else {
            BUTTONS
                .iter()
                .filter(|(id, _)| button(*id) != 0)
                .fold(0, |mask, (id, _)| mask | 1 << id)
        };
        let mut state = PadState::default();
        for (id, target) in BUTTONS {
            state.set(target, mask >> id & 1 != 0);
        }
        // left and right stick, each X then Y; down is positive, as on the screen
        let stick = |index, id| {
            f32::from(frontend::input(port, ffi::DEVICE_ANALOG, index, id)).max(-32767.0) / 32767.0
        };
        let mut axes = PadAxes::default();
        let (x, y) = (stick(0, 0), stick(0, 1));
        axes.set(PadAxis::LeftX, x);
        axes.set(PadAxis::LeftY, y);
        axes.set(PadAxis::RightX, stick(1, 0));
        axes.set(PadAxis::RightY, stick(1, 1));
        axes.set(
            PadAxis::LeftTrigger,
            f32::from(u8::from(mask >> 12 & 1 != 0)),
        );
        axes.set(
            PadAxis::RightTrigger,
            f32::from(u8::from(mask >> 13 & 1 != 0)),
        );
        state.set_stick(x, -y, self.pads.deadzone());
        (state, axes)
    }

    fn mouse(&mut self, events: &mut Vec<MouseEvent>) {
        let read = |id| frontend::input(0, ffi::DEVICE_MOUSE, 0, id);
        let limit = |v: i16| v.clamp(-128, 127) as i8;
        let (dx, dy) = (limit(read(0)), limit(read(1)));
        if dx != 0 || dy != 0 {
            events.push(MouseEvent::Motion { dx, dy });
        }
        let buttons = [
            (2, MouseButton::Left),
            (3, MouseButton::Right),
            (6, MouseButton::Middle),
        ];
        for (held, (id, button)) in self.mouse.iter_mut().zip(buttons) {
            let down = read(id) != 0;
            if down != *held {
                *held = down;
                events.push(MouseEvent::Button {
                    button,
                    pressed: down,
                });
            }
        }
        for (id, delta) in [(4, 1), (5, -1)] {
            if read(id) != 0 {
                events.push(MouseEvent::Scroll { delta });
            }
        }
    }
}

fn key_names(profile: &MachineProfile, names: &[adapter_api::MachineKeyInfo]) -> KeyNames {
    KeyNames {
        axes: profile.axis_names.clone(),
        all_axes: profile.axis_names.clone(),
        ..KeyNames::only(names)
    }
}

/// Names the machine's keys on the pad buttons, for the frontend's remapping menu.
fn describe(machine: &str, names: &KeyNames) {
    let map = pad_layouts::bindings(machine, names);
    let mut texts: Vec<(c_uint, c_uint, CString)> = Vec::new();
    for (slot, port) in (1..=MAX_PADS).zip(0..) {
        for (id, button) in BUTTONS {
            if let Some(keys) = map.get(&(slot, button)) {
                texts.push((port, id, frontend::cstring(&keys.join(" + "))));
            }
        }
    }
    let mut list: Vec<ffi::InputDescriptor> = texts
        .iter()
        .map(|(port, id, text)| ffi::InputDescriptor {
            port: *port,
            device: ffi::DEVICE_JOYPAD,
            index: 0,
            id: *id,
            description: text.as_ptr(),
        })
        .collect();
    list.push(ffi::InputDescriptor {
        port: 0,
        device: 0,
        index: 0,
        id: 0,
        description: ptr::null(),
    });
    // the frontend keeps the pointers: the texts live as long as the core
    std::mem::forget(texts);
    frontend::environment_list(env::SET_INPUT_DESCRIPTORS, &mut list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libretro_codes_give_the_us_key_at_that_place() {
        assert_eq!(key_code('a' as u32), Some(KeyCode::KeyA));
        assert_eq!(key_code('z' as u32), Some(KeyCode::KeyZ));
        assert_eq!(key_code('0' as u32), Some(KeyCode::Digit0));
        assert_eq!(key_code(271), Some(KeyCode::NumpadEnter));
        assert_eq!(key_code(293), Some(KeyCode::F12));
        assert_eq!(key_code(0), None);
        assert_eq!(key_code(9999), None);
    }

    /// Every machine's shipped keys and pads resolve (a mistake here would refuse every game of the machine).
    #[test]
    fn every_machine_has_working_controls() {
        for profile in crate::options::profiles() {
            Input::new(profile, &profile.key_names)
                .unwrap_or_else(|e| panic!("{}: {e}", profile.machine_id));
        }
    }

    #[test]
    fn a_key_tapped_between_two_frames_is_held_for_one() {
        let profile = crate::options::profile("commodore-c64").unwrap();
        let mut input = Input::new(profile, &profile.key_names).unwrap();
        input.key('a' as u32, true);
        input.key('a' as u32, false);
        assert_eq!(input.frame(&[]).keys, [("KeyA".to_string(), true)]);
        assert_eq!(input.frame(&[]).keys, [("KeyA".to_string(), false)]);
    }
}
