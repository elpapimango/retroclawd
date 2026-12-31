use std::sync::mpsc::Sender;

use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;

use super::audio::AudioControlRes;
use super::audio_core::AudioControl;
pub(crate) use super::autorun::AutoRunState;
use super::debug_overlay::DebugSnapshotRes;
use super::hotkeys::{Action, HotkeyState, Hotkeys, Trigger};
use super::keys::{KeyRouter, LogicalKeys};
use super::overlay_state::OverlayStateRes;
use super::pads::{PadAxes, PadAxis, PadButton, PadRouter, PadSlots, PadState};
use super::shader;
use super::toast::ToastRes;
use super::video::{self, ShaderSettingsRes};
use crate::emu_thread::{EmuCommand, MouseEvent};

/// Channel the emu thread reads queued key events from -- see
/// `emu_thread::tick`'s doc comment. `keyboard_input` below is the only
/// system that sends into it.
#[derive(Resource)]
pub(crate) struct InputTxRes(pub(crate) Sender<(String, bool)>);

/// Types the `--run` sequence (`autorun::AutoRunState::step`).
pub(crate) fn auto_run_startup_sequence(
    time: Res<Time>,
    snapshot: Option<Res<DebugSnapshotRes>>,
    input_tx: Res<InputTxRes>,
    router: Res<KeyRouter>,
    auto_run: Option<ResMut<AutoRunState>>,
) {
    let Some(mut auto_run) = auto_run else {
        return;
    };
    auto_run.step(
        time.delta(),
        snapshot.as_ref().map(|s| &s.0),
        &input_tx.0,
        &router,
    );
}

/// Channel the emu thread reads host actions from (reset, pause, screenshot,
/// quick save/load, fast-forward) -- see `emu_thread::EmuCommand`.
/// `hotkey_input` below is the only system that sends into it.
#[derive(Resource)]
pub(crate) struct CommandTxRes(pub(crate) Sender<EmuCommand>);

/// Polls the configured hotkeys (`gui::hotkeys`) once per frame and carries
/// out the actions that live on the GUI side (fullscreen, quit) or forwards
/// the rest to the emu thread as `EmuCommand`s. Runs before
/// `keyboard_input`, which skips every key this system has swallowed, so a
/// key bound to a hotkey (F12 reset by default) never also reaches the
/// emulated machine -- neither its press nor its release.
// Bevy hands a system everything it touches as one parameter each; grouping
// them into a `SystemParam` struct would only move the same list one level down.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hotkey_input(
    keyboard: Res<super::bevy_input::HostKeyboard>,
    hotkeys: Res<Hotkeys>,
    mut state: ResMut<HotkeyState>,
    command_tx: Res<CommandTxRes>,
    mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
    audio: Res<AudioControlRes>,
    mut overlay: ResMut<OverlayStateRes>,
    mut toast: ResMut<ToastRes>,
    mut pipeline_request: ResMut<video::PipelineRequest>,
    mut shader_settings: ResMut<ShaderSettingsRes>,
    dialogs: Res<crate::gui::bevy_input::FileDialogsRes>,
    router: Res<KeyRouter>,
    input_tx: Res<InputTxRes>,
    mut paste: ResMut<super::paste::PasteState>,
    mut pad_triggers: ResMut<super::hotkeys::PadTriggers>,
) {
    // A file dialog (or its question) is open: nothing typed meanwhile may
    // trigger a hotkey or reach the machine.
    if dialogs.is_busy() {
        state.swallow_all(&keyboard);
        pad_triggers.triggers.clear();
        return;
    }
    let mut triggers = hotkeys.poll(&keyboard, &mut state);
    triggers.append(&mut pad_triggers.triggers);
    for trigger in triggers {
        let send = |command: EmuCommand| {
            let _ = command_tx.0.send(command);
        };
        if let Trigger::Pressed(action) = trigger
            && let Some(file_action) = action.file_action()
        {
            dialogs.start(file_action);
            continue;
        }
        match trigger {
            Trigger::Pressed(Action::Reset) => send(EmuCommand::Reset),
            Trigger::Pressed(Action::Freeze) => send(EmuCommand::Freeze),
            Trigger::Pressed(Action::Layers) => send(EmuCommand::Layers("next".to_string())),
            Trigger::Pressed(Action::Paste) => {
                toast.push(super::paste::toggle(
                    &mut paste,
                    &router,
                    &input_tx.0,
                    super::paste::clipboard_text,
                ));
            }
            Trigger::Pressed(Action::Pause) => send(EmuCommand::TogglePause),
            Trigger::Pressed(Action::Screenshot) => send(EmuCommand::Screenshot),
            Trigger::Pressed(Action::Record) => send(EmuCommand::ToggleRecording),
            Trigger::Pressed(Action::QuickSave) => send(EmuCommand::QuickSave),
            Trigger::Pressed(Action::QuickLoad) => send(EmuCommand::QuickLoad),
            Trigger::Pressed(Action::StateSlotNext) => send(EmuCommand::StateSlot(1)),
            Trigger::Pressed(Action::StateSlotPrev) => send(EmuCommand::StateSlot(-1)),
            Trigger::Pressed(Action::FastForward) => send(EmuCommand::FastForward(true)),
            Trigger::Released(Action::FastForward) => send(EmuCommand::FastForward(false)),
            Trigger::Pressed(Action::Rewind) => send(EmuCommand::Rewind(true)),
            Trigger::Released(Action::Rewind) => send(EmuCommand::Rewind(false)),
            Trigger::Pressed(Action::Fullscreen) => {
                if let Ok(mut window) = windows.single_mut() {
                    super::window::toggle_fullscreen(&mut window);
                }
            }
            Trigger::Pressed(Action::Quit) => {
                exit.write(AppExit::Success);
            }
            Trigger::Pressed(Action::Mute) => {
                toast.push(if audio.0.toggle_mute() {
                    "Sound muted".to_string()
                } else {
                    format!("Sound on ({}%)", audio.0.volume_percent())
                });
            }
            Trigger::Pressed(action @ (Action::VolumeUp | Action::VolumeDown)) => {
                let step = if action == Action::VolumeUp {
                    AudioControl::STEP
                } else {
                    -AudioControl::STEP
                };
                toast.push(format!("Volume {}%", audio.0.adjust_volume(step)));
            }
            Trigger::Pressed(Action::Overlay) => {
                overlay.toggle();
            }
            Trigger::Pressed(Action::Version) => {
                overlay.toggle_version();
            }
            Trigger::Pressed(action @ (Action::ShaderNext | Action::ShaderPrev)) => {
                let delta = if action == Action::ShaderNext { 1 } else { -1 };
                let name = shader::cycle(shader_settings.name.as_deref(), delta);
                match shader::resolve(Some(name)) {
                    Ok(preset) => {
                        pipeline_request.0 = Some(preset);
                        shader_settings.name = Some(name.to_string());
                        toast.push(format!("Shader: {name}"));
                    }
                    Err(e) => {
                        tracing::warn!("shader switch failed: {e}");
                        toast.push("Shader switch failed");
                    }
                }
            }
            // The file actions were handled above; hold actions other than
            // fast-forward do not exist.
            Trigger::Pressed(_) | Trigger::Released(_) => {}
        }
    }
}

/// Forwards the keyboard to the emulated machine through `KeyRouter` (see
/// `gui::keys`): bindings from `[keys]`, chords, the combined Shift, and
/// skipping every key `hotkey_input` swallowed this frame. Sends events over
/// `InputTxRes` rather than calling the machine directly -- the machine lives
/// on the emu thread.
pub(crate) fn keyboard_input(
    keyboard: Res<super::bevy_input::HostKeyboard>,
    input_tx: Res<InputTxRes>,
    hotkey_state: Res<HotkeyState>,
    logical: Res<LogicalKeys>,
    mut router: ResMut<KeyRouter>,
) {
    for event in router.route(&keyboard, &hotkey_state, &logical) {
        let _ = input_tx.0.send(event);
    }
}

/// Records which character each host key typed as it went down, for the
/// symbolic keyboard layout (`gui::keys::Layout`). Runs before
/// `keyboard_input`, in the same frame as the events that updated
/// `ButtonInput<KeyCode>`. Only keys that type a single plain character are
/// recorded: Shift, F-keys, arrows, Enter and dead keys fall through to the
/// physical key's own name.
pub(crate) fn record_logical_keys(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut logical: ResMut<LogicalKeys>,
) {
    use bevy::input::keyboard::Key;
    for event in events.read() {
        let Some(key_code) = super::bevy_input::key(event.key_code) else {
            continue;
        };
        if !event.state.is_pressed() {
            logical.released(key_code);
            continue;
        }
        if event.repeat {
            continue;
        }
        if matches!(event.logical_key, Key::Dead(_)) {
            tracing::debug!(
                target: "retroclawd::input",
                "key down: physical={:?} dead key",
                event.key_code
            );
            logical.pressed_dead(key_code);
            continue;
        }
        let typed = match &event.logical_key {
            Key::Character(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Some(c),
                    _ => None,
                }
            }
            _ => None,
        };
        tracing::debug!(
            target: "retroclawd::input",
            "key down: physical={:?} typed={:?}",
            event.key_code,
            typed
        );
        logical.pressed(key_code, typed);
    }
}

/// Says which pad took which slot, once for each pad that is plugged in: the name RetroArch's profiles give its USB id
/// (`gui::controllers`) or the name the system reports.
pub(crate) fn announce_pads(
    gamepads: Query<(Entity, &Gamepad, Option<&Name>)>,
    mut slots: ResMut<PadSlots>,
    mut announced: Local<std::collections::HashSet<u64>>,
) {
    let present: Vec<u64> = gamepads.iter().map(|(e, _, _)| e.to_bits()).collect();
    announced.retain(|id| present.contains(id));
    for (slot, id) in slots.assign(&present) {
        if !announced.insert(id) {
            continue;
        }
        let Some((_, gamepad, system_name)) = gamepads.iter().find(|(e, _, _)| e.to_bits() == id)
        else {
            continue;
        };
        let known = gamepad
            .vendor_id()
            .zip(gamepad.product_id())
            .and_then(|(vid, pid)| super::controllers::device_name(vid, pid));
        let name = known
            .or(system_name.map(Name::as_str))
            .unwrap_or("unnamed controller");
        eprintln!("pad {slot}: {name}");
    }
}

/// Reads every connected gamepad once per frame and sends the machine keys
/// its buttons are bound to (`gui::pads`). Pads are numbered by `PadSlots`: the
/// first pad plugged in is `[pads.1]`.
// A Bevy system: each parameter is one resource it reads or writes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pad_input(
    gamepads: Query<(Entity, &Gamepad)>,
    input_tx: Res<InputTxRes>,
    mut pads: ResMut<PadRouter>,
    mut slots: ResMut<PadSlots>,
    mut router: ResMut<KeyRouter>,
    hotkeys: Res<Hotkeys>,
    mut pad_triggers: ResMut<super::hotkeys::PadTriggers>,
    axis_tx: Res<MouseTxRes>,
) {
    let deadzone = pads.deadzone();
    let present: Vec<u64> = gamepads.iter().map(|(e, _)| e.to_bits()).collect();
    let assigned: Vec<(u8, &Gamepad)> = slots
        .assign(&present)
        .into_iter()
        .filter_map(|(slot, id)| {
            gamepads
                .iter()
                .find(|(entity, _)| entity.to_bits() == id)
                .map(|(_, gamepad)| (slot, gamepad))
        })
        .collect();
    let mut states: Vec<(u8, PadState)> = assigned
        .iter()
        .map(|(slot, gamepad)| (*slot, pad_state(gamepad, deadzone)))
        .collect();
    // Pad chords from `[hotkeys]` (`pad1:select+start`): their buttons are hidden from the machine, the triggers go to
    // `hotkey_input`.
    let triggers = hotkeys.poll_pads(&states, &mut pad_triggers.state);
    pad_triggers.state.mask(&mut states);
    pad_triggers.triggers.extend(triggers);
    let (releases, presses) = pads.route(&states);
    for event in router.apply(releases, presses) {
        let _ = input_tx.0.send(event);
    }

    let axes: Vec<(u8, PadAxes)> = assigned
        .iter()
        .map(|(slot, gamepad)| (*slot, pad_axes(gamepad)))
        .collect();
    for (axis, value) in pads.route_axes(&axes) {
        let _ = axis_tx.0.send(MouseEvent::Axis { axis, value });
    }
}

/// One pad's analogue inputs in `gui::pads`' screen directions (the pad's
/// own Y is up-positive).
fn pad_axes(gamepad: &Gamepad) -> PadAxes {
    let mut axes = PadAxes::default();
    let left = gamepad.left_stick();
    let right = gamepad.right_stick();
    axes.set(PadAxis::LeftX, left.x);
    axes.set(PadAxis::LeftY, -left.y);
    axes.set(PadAxis::RightX, right.x);
    axes.set(PadAxis::RightY, -right.y);
    for (axis, button) in [
        (PadAxis::LeftTrigger, GamepadButton::LeftTrigger2),
        (PadAxis::RightTrigger, GamepadButton::RightTrigger2),
    ] {
        axes.set(axis, gamepad.get(button).unwrap_or(0.0));
    }
    axes
}

/// One pad's buttons as the digital `PadButton` set.
fn pad_state(gamepad: &Gamepad, deadzone: f32) -> PadState {
    let mut state = PadState::default();
    for (button, source) in [
        (PadButton::Up, GamepadButton::DPadUp),
        (PadButton::Down, GamepadButton::DPadDown),
        (PadButton::Left, GamepadButton::DPadLeft),
        (PadButton::Right, GamepadButton::DPadRight),
        (PadButton::South, GamepadButton::South),
        (PadButton::East, GamepadButton::East),
        (PadButton::West, GamepadButton::West),
        (PadButton::North, GamepadButton::North),
        (PadButton::L1, GamepadButton::LeftTrigger),
        (PadButton::R1, GamepadButton::RightTrigger),
        (PadButton::L2, GamepadButton::LeftTrigger2),
        (PadButton::R2, GamepadButton::RightTrigger2),
        (PadButton::Select, GamepadButton::Select),
        (PadButton::Start, GamepadButton::Start),
        (PadButton::L3, GamepadButton::LeftThumb),
        (PadButton::R3, GamepadButton::RightThumb),
    ] {
        state.set(button, gamepad.pressed(source));
    }
    let stick = gamepad.left_stick();
    state.set_stick(stick.x, stick.y, deadzone);
    state
}

/// Channel the emu thread reads queued Kempston-mouse-shaped events from --
/// see `emu_thread::MouseEvent`'s own doc comment. `mouse_input` below is
/// the only system that sends into it.
#[derive(Resource)]
pub(crate) struct MouseTxRes(pub(crate) Sender<MouseEvent>);

/// Reads real host mouse motion/buttons/wheel and forwards them as
/// `MouseEvent`s -- a no-op on every machine but `ZxSpectrum` (see
/// `HostedMachine::mouse_event`), same "send regardless, let the receiving
/// side decide relevance" shape `keyboard_input` already uses (harmless on
/// machines with no Kempston mouse modeled).
///
/// Motion is summed across every `MouseMotion` event this frame and sent
/// as one relative delta (real Kempston hardware reports relative motion,
/// not an absolute screen position -- see `zx_spectrum::bus::
/// ZxSpectrumBus::move_mouse`'s own doc comment), clamped to `i8` range
/// per send so a single very-fast mouse swipe can't overflow the real
/// port's 8-bit-per-event granularity; Y is passed through unmodified
/// (not inverted) -- an unverified engineering choice, not a confirmed
/// real Kempston-mouse-driver convention, same epistemic tier as
/// `zx_spectrum::SpeakerType`'s filter cutoffs.
pub(crate) fn mouse_input(
    mut motion_events: MessageReader<MouseMotion>,
    mut wheel_events: MessageReader<MouseWheel>,
    buttons: Res<ButtonInput<bevy::input::mouse::MouseButton>>,
    mouse_tx: Res<MouseTxRes>,
) {
    let mut dx = 0.0f32;
    let mut dy = 0.0f32;
    for ev in motion_events.read() {
        dx += ev.delta.x;
        dy += ev.delta.y;
    }
    if dx != 0.0 || dy != 0.0 {
        let _ = mouse_tx.0.send(MouseEvent::Motion {
            dx: dx.clamp(i8::MIN as f32, i8::MAX as f32) as i8,
            dy: dy.clamp(i8::MIN as f32, i8::MAX as f32) as i8,
        });
    }

    // One tick per wheel event, sign only -- real hardware's own port
    // accumulates a 4-bit delta *count* since the last CPU read, not a
    // pixel/line magnitude, so summing raw `ev.y` values here (which can
    // be fractional "pixel" units depending on `MouseScrollUnit`) would
    // misrepresent what the real port actually counts.
    for ev in wheel_events.read() {
        let delta = ev.y.signum() as i8;
        if delta != 0 {
            let _ = mouse_tx.0.send(MouseEvent::Scroll { delta });
        }
    }

    for button in buttons.get_just_pressed() {
        let _ = mouse_tx.0.send(MouseEvent::Button {
            button: super::bevy_input::mouse(*button),
            pressed: true,
        });
    }
    for button in buttons.get_just_released() {
        let _ = mouse_tx.0.send(MouseEvent::Button {
            button: super::bevy_input::mouse(*button),
            pressed: false,
        });
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_pad_hotkey_chord_triggers_its_action_and_hides_its_buttons_from_the_machine() {
        use super::super::hotkeys::{Action, Hotkeys, PadTriggers, Trigger};
        use super::super::keys::{KeyBindings, KeyNames, KeyRouter};
        use super::super::pads::{PadBindings, PadRouter};
        use super::{InputTxRes, pad_input};
        use bevy::prelude::*;

        let config = app_config::parse(
            "[hotkeys]
reset = \"pad:select+start\"
[pads.1]
select = \"Joy1Fire2\"
south = \"Joy1Fire1\"",
        )
        .unwrap();
        let names = KeyNames::only(&adapter_api::key_infos(["Joy1Fire1", "Joy1Fire2"]));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::new();
        app.insert_resource(InputTxRes(tx))
            .insert_resource(super::MouseTxRes(std::sync::mpsc::channel().0))
            .insert_resource(KeyRouter::new(KeyBindings::default()))
            .insert_resource(PadRouter::new(
                PadBindings::resolve(&config, "m", &names).unwrap(),
            ))
            .insert_resource(super::super::pads::PadSlots::default())
            .insert_resource(Hotkeys::resolve(&config, "m").unwrap())
            .insert_resource(PadTriggers::default())
            .add_systems(Update, pad_input);
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        let press = |app: &mut App, buttons: &[GamepadButton], down: bool| {
            let mut e = app.world_mut().entity_mut(pad);
            let mut gamepad = e.get_mut::<Gamepad>().unwrap();
            for button in buttons {
                if down {
                    gamepad.digital_mut().press(*button);
                } else {
                    gamepad.digital_mut().release(*button);
                }
            }
        };
        let drain = |rx: &std::sync::mpsc::Receiver<(String, bool)>| -> Vec<(String, bool)> {
            rx.try_iter().collect()
        };
        let reset = Action::from_name("reset").unwrap();

        // Select alone is a bound machine key and reaches the machine.
        press(&mut app, &[GamepadButton::Select], true);
        app.update();
        assert_eq!(drain(&rx), [("Joy1Fire2".to_string(), true)]);
        assert!(app.world().resource::<PadTriggers>().triggers.is_empty());

        // Start completes the chord: the action fires, and Select is taken back from the machine (released).
        press(&mut app, &[GamepadButton::Start], true);
        app.update();
        assert_eq!(drain(&rx), [("Joy1Fire2".to_string(), false)]);
        assert_eq!(
            app.world().resource::<PadTriggers>().triggers,
            [Trigger::Pressed(reset)]
        );

        // South is not part of it and still plays; holding the chord does not fire again.
        app.world_mut()
            .resource_mut::<PadTriggers>()
            .triggers
            .clear();
        press(&mut app, &[GamepadButton::South], true);
        app.update();
        assert_eq!(drain(&rx), [("Joy1Fire1".to_string(), true)]);
        assert!(app.world().resource::<PadTriggers>().triggers.is_empty());
    }

    #[test]
    fn pad_input_sends_the_bound_machine_keys_for_each_connected_pad() {
        use super::super::keys::{KeyBindings, KeyNames, KeyRouter};
        use super::super::pads::{PadBindings, PadRouter};
        use super::{InputTxRes, pad_input};
        use bevy::prelude::*;

        let mut names = KeyNames::only(&adapter_api::key_infos([
            "Joy1Up",
            "Joy1Left",
            "Joy1Fire1",
            "Joy2Fire1",
        ]));
        names.axes = vec!["Joy1X".to_string()];
        let bindings =
            PadBindings::resolve(&app_config::AppConfig::default(), "m", &names).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (axis_tx, axis_rx) = std::sync::mpsc::channel();
        let axes = |rx: &std::sync::mpsc::Receiver<super::MouseEvent>| -> Vec<(String, i16)> {
            rx.try_iter()
                .filter_map(|event| match event {
                    super::MouseEvent::Axis { axis, value } => Some((axis, value)),
                    _ => None,
                })
                .collect()
        };
        let mut app = App::new();
        app.insert_resource(InputTxRes(tx))
            .insert_resource(super::MouseTxRes(axis_tx))
            .insert_resource(KeyRouter::new(KeyBindings::default()))
            .insert_resource(PadRouter::new(bindings))
            .insert_resource(super::super::pads::PadSlots::default())
            .insert_resource(super::super::hotkeys::Hotkeys::default())
            .insert_resource(super::super::hotkeys::PadTriggers::default())
            .add_systems(Update, pad_input);

        let first = app.world_mut().spawn(Gamepad::default()).id();
        let drain = |rx: &std::sync::mpsc::Receiver<(String, bool)>| {
            let mut got: Vec<_> = rx.try_iter().collect();
            got.sort();
            got
        };
        let ev = |name: &str, down: bool| (name.to_string(), down);

        // D-pad up + South on the first pad.
        {
            let mut e = app.world_mut().entity_mut(first);
            let mut pad = e.get_mut::<Gamepad>().unwrap();
            pad.digital_mut().press(GamepadButton::DPadUp);
            pad.digital_mut().press(GamepadButton::South);
        }
        app.update();
        assert_eq!(drain(&rx), [ev("Joy1Fire1", true), ev("Joy1Up", true)]);

        // The left stick past the deadzone is a direction too.
        {
            let mut e = app.world_mut().entity_mut(first);
            let mut pad = e.get_mut::<Gamepad>().unwrap();
            pad.analog_mut().set(GamepadAxis::LeftStickX, -0.9);
        }
        app.update();
        assert_eq!(drain(&rx), [ev("Joy1Left", true)]);
        // ... and the machine's Joy1X axis follows it.
        assert_eq!(axes(&axis_rx), [("Joy1X".to_string(), -29490)]);

        // A second pad is slot 2.
        let second = app.world_mut().spawn(Gamepad::default()).id();
        app.world_mut()
            .entity_mut(second)
            .get_mut::<Gamepad>()
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        app.update();
        assert_eq!(drain(&rx), [ev("Joy2Fire1", true)]);

        // Unplugging the first releases what it held; the second stays down.
        app.world_mut().despawn(first);
        app.update();
        assert_eq!(
            drain(&rx),
            [
                ev("Joy1Fire1", false),
                ev("Joy1Left", false),
                ev("Joy1Up", false),
            ]
        );
        assert_eq!(axes(&axis_rx), [("Joy1X".to_string(), 0)], "centred");
    }
}
