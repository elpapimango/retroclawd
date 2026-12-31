//! The winit + wgpu front end: the same player as the Bevy one, without Bevy. It owns the window, the picture (`gfx`), the sound
//! (`sound`) and the gamepads (`pads`), turns the window's events into `host::input` types and runs the shared key, hotkey and
//! pad routing (`gui::keys`, `gui::hotkeys`, `gui::pads`) once a frame, exactly as the Bevy systems do.
//!
//! The debug overlay (`--show-overlay`, the `overlay` and `version` hotkeys) is drawn as a bitmap-font sprite, and `--run` types
//! its start-up keys (`gui::autorun`).

mod gfx;
mod mouse;
mod pads;
mod sound;
mod text;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use glam::{UVec2, Vec2};
use host::input::{ButtonInput, KeyCode, MouseButton};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, PhysicalKey};
use winit::window::{CustomCursor, Fullscreen, Window, WindowId};

use super::audio_core::AudioControl;
use super::autorun::AutoRunState;
use super::hotkeys::{Action, HotkeyState, Hotkeys, PadTriggers, Trigger};
use super::keys::{KeyRouter, LogicalKeys};
use super::overlay_state::{self, OverlayStateRes};
use super::pads::{PadRouter, PadSlots};
use super::paste::{self, PasteState};
use super::present::{Mode, PresentChoice};
use super::prompt::PromptRes;
use super::toast::ToastRes;
use super::{AutoRunProfile, OverlayPanels, bezel, layout, shader};
use crate::AppSettings;
use crate::adapter_bridge::HostedMachine;
use crate::dialogs::FileDialogs;
use crate::emu_thread::{self, EmuCommand, FrameBuffer, MouseEvent};
use gfx::{Gfx, Rect};

/// Opens the window and runs the machine until the window closes. Same arguments as the Bevy front end's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_gui(
    machine: HostedMachine,
    machine_id: &str,
    overlay_panels: Option<OverlayPanels>,
    start_fullscreen: bool,
    no_vsync: bool,
    max_fps: Option<u32>,
    run_ahead_frames: u32,
    auto_run_profile: Option<AutoRunProfile>,
    debugger_list: Vec<crate::debuggers::LaunchSelection>,
    app_settings: AppSettings,
) {
    let (width, height, _) = machine
        .render_frame()
        .expect("caller must check render_frame().is_some() before calling run_gui");
    let pixel_aspect = machine::Machine::pixel_aspect(&machine);
    let bezel = match bezel::load(&app_settings.bezel) {
        Ok(bezel) => bezel,
        Err(e) => {
            eprintln!("{e}");
            None
        }
    };
    tracing::info!(
        "run_gui (wgpu): {width}x{height} @ {}Hz, clock_hz={}",
        machine.frame_hz(),
        machine.clock_hz()
    );

    let debugger_enabled = !debugger_list.is_empty();
    #[cfg(feature = "debug")]
    let debugger_adapter_launches = debugger_list;
    #[cfg(not(feature = "debug"))]
    let _ = debugger_list;

    let mut overlay = OverlayStateRes::new(overlay_panels, Arc::new(AtomicBool::new(false)));
    overlay.version_text = crate::version::overlay_text(
        machine_id,
        crate::adapter_bridge::startup_report().ok().as_ref(),
    );

    // The emu thread stops when `handle` drops, which is after the window loop below returns.
    let handle = emu_thread::spawn(
        machine,
        machine_id,
        run_ahead_frames,
        debugger_enabled,
        overlay.data_wanted_flag(),
        app_settings.media.clone(),
    );
    crate::inputs::set_toast_target(handle.messages.clone());
    let (prompt_tx, prompt_rx) = std::sync::mpsc::channel();
    let file_dialogs = FileDialogs::new(
        app_settings.dialogs.clone(),
        handle.command_tx.clone(),
        handle.messages.clone(),
        prompt_tx,
    );

    // Declared after `handle`, so it drops (and stops taking debugger commands) before the emu thread goes away.
    #[cfg(feature = "debug")]
    let _debugger_adapter_handles = if debugger_adapter_launches.is_empty() {
        Vec::new()
    } else {
        match crate::debuggers::start_debuggers(
            crate::debuggers::LaunchOptions {
                selections: debugger_adapter_launches,
            },
            handle
                .debugger_commands
                .clone()
                .expect("debugger_commands set when debuggers are enabled"),
            handle
                .debugger_state
                .clone()
                .expect("debugger_state set when debuggers are enabled"),
            machine_id.to_string(),
        ) {
            Ok(adapters) => {
                for adapter in &adapters {
                    tracing::info!(
                        target: "retroclawd.debugger",
                        "debugger started: selector={}",
                        adapter.selector
                    );
                    if let Some(url) = &adapter.web_url {
                        tracing::info!(target: "retroclawd.debugger", "debugger UI: {url}");
                    }
                    if let Some(addr) = &adapter.dezog_addr {
                        tracing::info!(target: "retroclawd.debugger", "debugger TCP: {addr}");
                    }
                }
                adapters
            }
            Err(e) => {
                eprintln!("failed to start debugger: {e}");
                panic!("a debugger was requested but could not be started");
            }
        }
    };

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            eprintln!("cannot open the window system: {e}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut player = Player {
        window: None,
        gfx: None,
        sound: None,
        pads: None,
        base: (width, height, pixel_aspect),
        bezel,
        start_fullscreen,
        no_vsync,
        present: app_settings.present_mode,
        min_interval: max_fps.map(|fps| Duration::from_secs_f64(1.0 / f64::from(fps.max(1)))),
        max_fps,
        dirty: true,
        last_redraw: Instant::now(),
        auto_run: auto_run_profile
            .map(|p| AutoRunState::new(p).with_file(app_settings.auto_run_file.as_deref())),
        overlay,
        debug_snapshot: handle.debug_snapshot.clone(),
        #[cfg(feature = "debug")]
        debugger_quit: handle.debugger_quit.clone(),
        overlay_frames: 0,
        overlay_time: Duration::ZERO,
        overlay_since: Duration::ZERO,
        overlay_was_visible: false,
        overlay_last: None,
        stats: std::env::var_os("RETROCLAWD_FPS").map(|_| (Instant::now(), 0, 0)),
        last_frame: Instant::now(),
        frame_buffer: handle.frame_buffer.clone(),
        recording: handle.recording.clone(),
        input_tx: handle.input_tx.clone(),
        command_tx: handle.command_tx.clone(),
        mouse_tx: handle.mouse_tx.clone(),
        audio_queue: handle.audio_queue.clone(),
        audio_format: handle.audio_format,
        underrun_count: handle.underrun_count.clone(),
        requested_count: handle.requested_count.clone(),
        audio: Arc::new(AudioControl::default()),
        hotkeys: app_settings.hotkeys.clone(),
        hotkey_state: HotkeyState::default(),
        pad_triggers: PadTriggers::default(),
        router: KeyRouter::new(app_settings.key_bindings.clone())
            .with_layout(app_settings.layout, app_settings.symbols.clone()),
        logical: LogicalKeys::default(),
        keyboard: ButtonInput::default(),
        paste: PasteState::new(app_settings.paste_case, app_settings.paste_delay_ms),
        pad_router: PadRouter::new(app_settings.pad_bindings.clone()),
        pad_slots: PadSlots::default(),
        announced_pads: Vec::new(),
        dialogs: file_dialogs,
        prompt: PromptRes::new(prompt_rx),
        toast: ToastRes::new(handle.messages.clone()),
        mouse_motion: (0.0, 0.0),
        mouse_capture: app_settings.mouse_capture,
        captured: false,
        blank_cursor: None,
        mouse_wheel: 0,
        mouse_buttons: ButtonInput::default(),
        preset: Some(app_settings.preset),
        shader_name: app_settings.shader_name,
        shader_intensity: app_settings.shader_intensity,
        scanline_intensity: app_settings.scanline_intensity,
        window_size: app_settings.window_size,
        failed: None,
    };
    if let Err(e) = event_loop.run_app(&mut player) {
        eprintln!("window loop: {e}");
    }
    if let Some(e) = player.failed.take() {
        eprintln!("{e}");
    }
    // `handle` drops here: stops the emu thread and joins it.
}

struct Player {
    window: Option<Arc<Window>>,
    /// Set when a debugger asks to end the program.
    #[cfg(feature = "debug")]
    debugger_quit: Option<Arc<std::sync::atomic::AtomicBool>>,
    gfx: Option<Gfx>,
    sound: Option<sound::Sound>,
    pads: Option<pads::Pads>,
    /// The picture's size and pixel shape.
    base: (u32, u32, (u16, u16)),
    bezel: Option<bezel::LoadedBezel>,
    start_fullscreen: bool,
    no_vsync: bool,
    present: PresentChoice,
    /// The shortest time between two pictures (`--max-fps`); only the modes that do not wait for the display use it.
    min_interval: Option<Duration>,
    max_fps: Option<u32>,
    /// The window needs drawing for a reason other than a new frame (resized, focus).
    dirty: bool,
    last_redraw: Instant,
    /// `--run`: the keys typed at start-up.
    auto_run: Option<AutoRunState>,
    overlay: OverlayStateRes,
    debug_snapshot: crate::emu_thread::DebugSnapshotHandle,
    /// Pictures drawn and time spent since the overlay's text was last made (its FPS line), and the time since then.
    overlay_frames: u32,
    overlay_time: Duration,
    overlay_since: Duration,
    overlay_was_visible: bool,
    overlay_last: Option<String>,
    /// `RETROCLAWD_FPS=1`: pictures drawn and new machine frames seen, printed every 5 s.
    stats: Option<(Instant, u32, u32)>,
    last_frame: Instant,
    frame_buffer: FrameBuffer,
    recording: Arc<AtomicBool>,
    input_tx: Sender<(String, bool)>,
    command_tx: Sender<EmuCommand>,
    mouse_tx: Sender<MouseEvent>,
    audio_queue: emu_thread::AudioQueue,
    audio_format: machine::AudioFormat,
    underrun_count: emu_thread::UnderrunCount,
    requested_count: emu_thread::RequestedCount,
    audio: Arc<AudioControl>,
    hotkeys: Hotkeys,
    hotkey_state: HotkeyState,
    pad_triggers: PadTriggers,
    router: KeyRouter,
    logical: LogicalKeys,
    keyboard: ButtonInput<KeyCode>,
    paste: PasteState,
    pad_router: PadRouter,
    pad_slots: PadSlots,
    announced_pads: Vec<u64>,
    dialogs: FileDialogs,
    prompt: PromptRes,
    toast: ToastRes,
    /// Host travel not sent yet, in the machine's mouse counts.
    mouse_motion: (f64, f64),
    /// The machine has a mouse: its motion and buttons come only from a captured pointer.
    mouse_capture: bool,
    captured: bool,
    /// The pointer image while captured.
    blank_cursor: Option<CustomCursor>,
    mouse_wheel: i32,
    mouse_buttons: ButtonInput<MouseButton>,
    /// The preset to build the chain from at the next frame.
    preset: Option<shader::ResolvedPreset>,
    shader_name: Option<String>,
    shader_intensity: f32,
    scanline_intensity: f32,
    window_size: Option<(u32, u32)>,
    /// What went wrong when the window could not be set up.
    failed: Option<String>,
}

impl Player {
    fn aspect(&self) -> f32 {
        layout::display_aspect(self.base.0, self.base.1, self.base.2)
    }

    fn create_window(&self, event_loop: &ActiveEventLoop) -> Result<Window, String> {
        let monitor = event_loop.primary_monitor();
        let monitor_logical = monitor.as_ref().map_or(Vec2::new(4096.0, 4096.0), |m| {
            let size = m.size();
            let scale = m.scale_factor() as f32;
            Vec2::new(size.width as f32 / scale, size.height as f32 / scale)
        });
        let size = layout::startup_window(
            monitor_logical,
            self.aspect(),
            self.bezel.is_some(),
            self.window_size,
        );
        let mut attributes = Window::default_attributes()
            .with_title("retroclawd")
            .with_inner_size(LogicalSize::new(size.x, size.y))
            .with_window_icon(window_icon(include_bytes!(
                "../../../../../assets/icon-64.png"
            )));
        if self.start_fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if let Some(monitor) = &monitor {
            // centred on the primary monitor
            let scale = monitor.scale_factor();
            let (w, h) = (f64::from(size.x) * scale, f64::from(size.y) * scale);
            let at = monitor.position();
            let m = monitor.size();
            attributes = attributes.with_position(PhysicalPosition::new(
                at.x + ((f64::from(m.width) - w) / 2.0).max(0.0) as i32,
                at.y + ((f64::from(m.height) - h) / 2.0).max(0.0) as i32,
            ));
        }
        attributes = style(attributes);
        event_loop
            .create_window(attributes)
            .map_err(|e| format!("cannot open the window: {e}"))
    }

    fn scale_factor(&self) -> f32 {
        self.window
            .as_ref()
            .map_or(1.0, |w| w.scale_factor() as f32)
    }

    /// The window's size in logical pixels.
    fn window_logical(&self) -> Vec2 {
        let size = self.gfx.as_ref().map_or(UVec2::ONE, Gfx::surface_size);
        Vec2::new(size.x as f32, size.y as f32) / self.scale_factor()
    }

    fn picture_rects(&self) -> (Rect, Option<Rect>) {
        gfx::rects(
            self.window_logical(),
            self.aspect(),
            self.bezel.as_ref().map(|b| b.geometry),
            self.scale_factor(),
        )
    }

    fn viewport(&self) -> UVec2 {
        let (picture, _) = self.picture_rects();
        UVec2::new(
            picture.w.round().max(1.0) as u32,
            picture.h.round().max(1.0) as u32,
        )
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let window = Arc::new(self.create_window(event_loop)?);
        let gfx = Gfx::new(
            window.clone(),
            self.no_vsync,
            self.present,
            self.base.0,
            self.base.1,
            self.shader_intensity,
            self.scanline_intensity,
        )?;
        eprintln!("graphics: {}", gfx.adapter_description);
        self.window = Some(window);
        self.gfx = Some(gfx);
        if let (Some(gfx), Some(bezel)) = (self.gfx.as_mut(), &self.bezel) {
            gfx.set_bezel(bezel.width, bezel.height, &bezel.rgba);
        }
        match pads::Pads::new() {
            Ok(pads) => self.pads = Some(pads),
            Err(e) => eprintln!("gamepads: {e}"),
        }
        match sound::Sound::start(
            self.audio_queue.clone(),
            self.underrun_count.clone(),
            self.requested_count.clone(),
            self.audio.clone(),
            self.audio_format,
        ) {
            Ok(sound) => self.sound = Some(sound),
            Err(e) => eprintln!("no sound: {e}"),
        }
        self.apply_preset();
        if self.mouse_capture {
            self.blank_cursor = mouse::blank_cursor(event_loop);
            self.toast.push("Click to capture the mouse");
        }
        Ok(())
    }

    /// Builds the chain of the waiting preset; a preset that does not compile leaves the chain on hand (or passthrough).
    fn apply_preset(&mut self) {
        let Some(preset) = self.preset.take() else {
            return;
        };
        let viewport = self.viewport();
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        if let Err(e) = gfx.set_preset(&preset, viewport) {
            eprintln!("shader: {e}");
            self.toast.push("Shader failed to build");
            if let Ok(plain) = shader::resolve(None) {
                let _ = gfx.set_preset(&plain, viewport);
            }
        }
    }

    /// One frame of the player: what the Bevy front end does in its systems, in the same order.
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now - self.last_frame;
        self.last_frame = now;

        // the emu thread's newest picture
        let frame = self.frame_buffer.lock().unwrap().take();
        if let (Some(stats), true) = (self.stats.as_mut(), frame.is_some()) {
            stats.2 += 1;
        }
        if let (Some((width, height, rgb)), Some(gfx)) = (frame, self.gfx.as_mut()) {
            if (width, height) != (self.base.0, self.base.1) {
                self.base.0 = width;
                self.base.1 = height;
            }
            gfx.upload(width, height, &rgb);
        }

        self.prompt.update(&self.keyboard, &mut self.toast);

        // pads first: a pad chord is a hotkey too
        self.poll_pads();

        if self.dialogs.is_busy() {
            self.release_mouse();
            // a file dialog (or its question) is open: nothing typed meanwhile triggers a hotkey or reaches the machine
            self.hotkey_state.swallow_all(&self.keyboard);
            self.pad_triggers.triggers.clear();
        } else {
            let mut triggers = self.hotkeys.poll(&self.keyboard, &mut self.hotkey_state);
            triggers.append(&mut self.pad_triggers.triggers);
            for trigger in triggers {
                self.run_trigger(trigger, event_loop);
            }
        }

        for event in self
            .router
            .route(&self.keyboard, &self.hotkey_state, &self.logical)
        {
            let _ = self.input_tx.send(event);
        }
        if let Some(auto_run) = self.auto_run.as_mut() {
            auto_run.step(dt, Some(&self.debug_snapshot), &self.input_tx, &self.router);
        }
        self.send_mouse();
        paste::paste_typing_step(
            dt,
            &self.keyboard,
            &mut self.paste,
            &self.input_tx,
            &mut self.toast,
        );

        let overlay_text = self.overlay_text(dt);
        let shown = self.toast.update(dt);
        let scale = self.scale_factor();
        let recording = self.recording.load(Ordering::Relaxed);
        self.apply_preset();
        let viewport = self.viewport();
        let (picture, bezel_rect) = self.picture_rects();
        let presented = if let Some(gfx) = self.gfx.as_mut() {
            gfx.set_overlay(overlay_text.as_deref(), scale);
            gfx.set_toast(shown.as_deref(), scale);
            gfx.set_recording(recording, scale);
            gfx.sync(viewport);
            gfx.render(picture, bezel_rect, scale)
        } else {
            false
        };

        self.keyboard.clear();
        self.mouse_buttons.clear();
        if !presented {
            // minimised or covered: do not spin
            std::thread::sleep(Duration::from_millis(10));
        }
        self.last_redraw = Instant::now();
        self.dirty = false;
        if let Some((since, drawn, seen)) = self.stats.as_mut() {
            *drawn += u32::from(presented);
            if since.elapsed() >= Duration::from_secs(5) {
                let secs = since.elapsed().as_secs_f64();
                eprintln!(
                    "drawn {:.2}/s, machine frames shown {:.2}/s",
                    f64::from(*drawn) / secs,
                    f64::from(*seen) / secs
                );
                *self.stats.as_mut().unwrap() = (Instant::now(), 0, 0);
            }
        }
        // Fifo waits for the display on its own; the cap only matters there when asked for with --max-fps
        if self.gfx.as_ref().is_some_and(|g| g.mode == Mode::Fifo)
            && let Some(fps) = self.max_fps
        {
            let target = Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
            let spent = self.last_frame.elapsed();
            if spent < target {
                std::thread::sleep(target - spent);
            }
        }
    }

    /// The overlay's text, made again every `overlay_state::INTERVAL` (at once when it has just been shown); `None` when hidden.
    fn overlay_text(&mut self, dt: Duration) -> Option<String> {
        if !self.overlay.visible {
            self.overlay_was_visible = false;
            return None;
        }
        let just_shown = !self.overlay_was_visible;
        self.overlay_was_visible = true;
        self.overlay_frames = self.overlay_frames.saturating_add(1);
        self.overlay_time += dt;
        self.overlay_since += dt;
        if !just_shown && self.overlay_since < overlay_state::INTERVAL {
            return self.overlay_last.clone();
        }
        let secs = self.overlay_time.as_secs_f64();
        let fps = if secs > 0.0 {
            f64::from(self.overlay_frames) / secs
        } else {
            0.0
        };
        self.overlay_frames = 0;
        self.overlay_time = Duration::ZERO;
        self.overlay_since = Duration::ZERO;
        let text =
            overlay_state::overlay_text(&self.overlay, &self.debug_snapshot.lock().unwrap(), fps);
        self.overlay_last = Some(text.clone());
        Some(text)
    }

    fn poll_pads(&mut self) {
        let Some(pads) = self.pads.as_mut() else {
            return;
        };
        let snapshots = pads.poll(self.pad_router.deadzone());
        let present: Vec<u64> = snapshots.iter().map(|p| p.id).collect();
        self.announced_pads.retain(|id| present.contains(id));
        let assigned = self.pad_slots.assign(&present);
        for (slot, id) in &assigned {
            if !self.announced_pads.contains(id) {
                self.announced_pads.push(*id);
                if let Some(pad) = snapshots.iter().find(|p| p.id == *id) {
                    eprintln!("pad {slot}: {}", pad.name);
                }
            }
        }
        let mut states: Vec<(u8, super::pads::PadState)> = assigned
            .iter()
            .filter_map(|(slot, id)| {
                snapshots
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| (*slot, p.state))
            })
            .collect();
        // pad chords from `[hotkeys]` (`pad1:select+start`): their buttons are hidden from the machine
        let triggers = self
            .hotkeys
            .poll_pads(&states, &mut self.pad_triggers.state);
        self.pad_triggers.state.mask(&mut states);
        self.pad_triggers.triggers.extend(triggers);
        let (releases, presses) = self.pad_router.route(&states);
        for event in self.router.apply(releases, presses) {
            let _ = self.input_tx.send(event);
        }
        let axes: Vec<(u8, super::pads::PadAxes)> = assigned
            .iter()
            .filter_map(|(slot, id)| {
                snapshots
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| (*slot, p.axes))
            })
            .collect();
        for (axis, value) in self.pad_router.route_axes(&axes) {
            let _ = self.mouse_tx.send(MouseEvent::Axis { axis, value });
        }
    }

    fn capture_mouse(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        if !mouse::capture(window, self.blank_cursor.as_ref()) {
            return;
        }
        self.captured = true;
        self.mouse_motion = (0.0, 0.0);
        let message = match self.hotkeys.chords_for(Action::ReleaseMouse).first() {
            Some(chord) => format!("Mouse captured: {} releases it", chord.to_text()),
            None => "Mouse captured".to_string(),
        };
        self.toast.push(message);
    }

    fn release_mouse(&mut self) {
        if !std::mem::take(&mut self.captured) {
            return;
        }
        if let Some(window) = &self.window {
            mouse::release(window);
        }
        // the machine sees the buttons come up
        self.mouse_buttons.release_all();
    }

    /// Adds host travel in physical pixels. A machine with a mouse gets it only while captured, scaled to the picture; the
    /// others (a paddle or a light gun behind the host's mouse) get it as it comes.
    fn travel(&mut self, dx: f64, dy: f64) {
        let (sx, sy) = if !self.mouse_capture {
            (1.0, 1.0)
        } else if self.captured {
            let (picture, _) = self.picture_rects();
            (
                mouse::counts_per_pixel(self.base.0, picture.w),
                mouse::counts_per_pixel(self.base.1, picture.h),
            )
        } else {
            return;
        };
        self.mouse_motion.0 += dx * sx;
        self.mouse_motion.1 += dy * sy;
    }

    fn send_mouse(&mut self) {
        let dx = mouse::take_counts(&mut self.mouse_motion.0);
        let dy = mouse::take_counts(&mut self.mouse_motion.1);
        if dx != 0 || dy != 0 {
            let _ = self.mouse_tx.send(MouseEvent::Motion { dx, dy });
        }
        let wheel = std::mem::take(&mut self.mouse_wheel);
        if wheel != 0 {
            let _ = self.mouse_tx.send(MouseEvent::Scroll {
                delta: wheel.signum() as i8,
            });
        }
        for button in self.mouse_buttons.get_just_pressed() {
            let _ = self.mouse_tx.send(MouseEvent::Button {
                button: *button,
                pressed: true,
            });
        }
        for button in self.mouse_buttons.get_just_released() {
            let _ = self.mouse_tx.send(MouseEvent::Button {
                button: *button,
                pressed: false,
            });
        }
    }

    fn run_trigger(&mut self, trigger: Trigger, event_loop: &ActiveEventLoop) {
        let send = |command: EmuCommand| {
            let _ = self.command_tx.send(command);
        };
        if let Trigger::Pressed(action) = trigger
            && let Some(file_action) = action.file_action()
        {
            self.dialogs.start(file_action);
            return;
        }
        match trigger {
            Trigger::Pressed(Action::Reset) => send(EmuCommand::Reset),
            Trigger::Pressed(Action::Freeze) => send(EmuCommand::Freeze),
            Trigger::Pressed(Action::Layers) => send(EmuCommand::Layers("next".to_string())),
            Trigger::Pressed(Action::Paste) => {
                let message = paste::toggle(
                    &mut self.paste,
                    &self.router,
                    &self.input_tx,
                    paste::clipboard_text,
                );
                self.toast.push(message);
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
                if let Some(window) = &self.window {
                    window.set_fullscreen(match window.fullscreen() {
                        None => Some(Fullscreen::Borderless(None)),
                        Some(_) => None,
                    });
                }
            }
            Trigger::Pressed(Action::Quit) => event_loop.exit(),
            Trigger::Pressed(Action::ReleaseMouse) => self.release_mouse(),
            Trigger::Pressed(Action::Mute) => {
                let message = if self.audio.toggle_mute() {
                    "Sound muted".to_string()
                } else {
                    format!("Sound on ({}%)", self.audio.volume_percent())
                };
                self.toast.push(message);
            }
            Trigger::Pressed(action @ (Action::VolumeUp | Action::VolumeDown)) => {
                let step = if action == Action::VolumeUp {
                    AudioControl::STEP
                } else {
                    -AudioControl::STEP
                };
                self.toast
                    .push(format!("Volume {}%", self.audio.adjust_volume(step)));
            }
            Trigger::Pressed(Action::Overlay) => {
                self.overlay.toggle();
            }
            Trigger::Pressed(Action::Version) => {
                self.overlay.toggle_version();
            }
            Trigger::Pressed(action @ (Action::ShaderNext | Action::ShaderPrev)) => {
                let delta = if action == Action::ShaderNext { 1 } else { -1 };
                let name = shader::cycle(self.shader_name.as_deref(), delta);
                match shader::resolve(Some(name)) {
                    Ok(preset) => {
                        self.preset = Some(preset);
                        self.shader_name = Some(name.to_string());
                        self.toast.push(format!("Shader: {name}"));
                    }
                    Err(e) => {
                        tracing::warn!("shader switch failed: {e}");
                        self.toast.push("Shader switch failed");
                    }
                }
            }
            Trigger::Pressed(_) | Trigger::Released(_) => {}
        }
    }

    fn key_event(&mut self, event: &winit::event::KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let Some(key) = KeyCode::from_name(&format!("{code:?}")) else {
            return;
        };
        match event.state {
            ElementState::Released => {
                self.logical.released(key);
                self.keyboard.release(key);
            }
            ElementState::Pressed => {
                if event.repeat {
                    return;
                }
                if matches!(event.logical_key, Key::Dead(_)) {
                    self.logical.pressed_dead(key);
                } else {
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
                    self.logical.pressed(key, typed);
                }
                self.keyboard.press(key);
            }
        }
    }
}

impl ApplicationHandler for Player {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        if let Err(e) = self.start(event_loop) {
            self.failed = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gfx) = self.gfx.as_mut() {
                    gfx.resize(size.width, size.height);
                }
                self.dirty = true;
            }
            WindowEvent::KeyboardInput { event, .. } => self.key_event(&event),
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.release_mouse();
                    self.keyboard.release_all();
                    self.mouse_buttons.release_all();
                }
                self.dirty = true;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    winit::event::MouseButton::Back => MouseButton::Back,
                    winit::event::MouseButton::Forward => MouseButton::Forward,
                    winit::event::MouseButton::Other(n) => MouseButton::Other(n),
                };
                // on a machine with a mouse, the click that captures it and any click while free stay with the host
                if self.mouse_capture && !self.captured && state == ElementState::Pressed {
                    if button == MouseButton::Left && !self.dialogs.is_busy() {
                        self.capture_mouse();
                    }
                    return;
                }
                match state {
                    ElementState::Pressed => self.mouse_buttons.press(button),
                    ElementState::Released => self.mouse_buttons.release(button),
                }
            }
            WindowEvent::CursorMoved { position, .. } if mouse::FROM_POINTER && self.captured => {
                if let Some(window) = &self.window {
                    let (dx, dy) = mouse::pointer_travel(window, position);
                    self.travel(dx, dy);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                // one tick per wheel event, sign only (the same as the Bevy front end)
                self.mouse_wheel += y.signum() as i32 * i32::from(y != 0.0);
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && !(mouse::FROM_POINTER && self.mouse_capture)
        {
            self.travel(delta.0, delta.1);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        #[cfg(feature = "debug")]
        if self
            .debugger_quit
            .as_ref()
            .is_some_and(|q| q.load(std::sync::atomic::Ordering::SeqCst))
        {
            event_loop.exit();
            return;
        }
        let Some(window) = &self.window else {
            return;
        };
        if self.gfx.as_ref().is_none_or(|g| g.mode == Mode::Fifo) {
            // presenting waits for the display: draw once per refresh
            window.request_redraw();
            return;
        }
        // Presenting does not wait, so draw when the machine has a new picture (a variable-refresh screen then shows each
        // emulated frame the moment it is ready), when something else changed, and at least every 50 ms for the messages.
        let since = self.last_redraw.elapsed();
        let new_frame = self.frame_buffer.lock().unwrap().is_some();
        let due = self.min_interval.is_none_or(|i| since >= i.mul_f32(0.9));
        if (new_frame && due) || self.dirty || since >= Duration::from_millis(50) {
            window.request_redraw();
        }
        // Not `ControlFlow::WaitUntil`: winit waits in whole timer ticks (about 15.6 ms on Windows), which beats against a 16.7 ms
        // frame and drew every second picture (30/s). A short sleep of the thread is accurate.
        std::thread::sleep(Duration::from_micros(500));
    }
}

/// An icon from one of the bundled PNG pictures.
fn window_icon(bytes: &[u8]) -> Option<winit::window::Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    winit::window::Icon::from_rgba(buf[..info.buffer_size()].to_vec(), info.width, info.height).ok()
}

/// The window's look: on Windows 11 a dark title bar and frame in the picture's own black, round corners. Other systems keep
/// what they draw.
#[cfg(windows)]
fn style(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::windows::{Color, CornerPreference, WindowAttributesExtWindows};
    attributes
        .with_theme(Some(winit::window::Theme::Dark))
        .with_title_background_color(Some(Color::from_rgb(16, 16, 16)))
        .with_title_text_color(Color::from_rgb(200, 200, 200))
        .with_border_color(Some(Color::from_rgb(16, 16, 16)))
        .with_corner_preference(CornerPreference::Round)
        // winit's window icon is only the small one in the title bar: the taskbar and Alt-Tab take this one
        .with_taskbar_icon(window_icon(include_bytes!(
            "../../../../../assets/icon-256.png"
        )))
}

#[cfg(not(windows))]
fn style(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    attributes.with_theme(Some(winit::window::Theme::Dark))
}
