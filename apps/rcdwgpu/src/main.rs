//! rcdwgpu: a proof of concept that runs a retroclawd machine with winit (window, keyboard), wgpu on Direct3D 12 only
//! (picture), cpal (sound) and gilrs (gamepads) instead of Bevy: the same pieces Bevy is made of, without Bevy.
//! The machine side is identical to rcdsdl's.
//!
//! ```text
//! rcdwgpu game.md           a file (a .zip is unpacked; `archive.zip#entry` picks an entry)
//! rcdwgpu romm:1234         a game of the RomM server (same settings and cache as rcd)
//! ```

mod audio;
mod gfx;
mod machine;
mod romm;
mod util;

use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use machine::Machine;

#[derive(Parser)]
#[command(
    version,
    about = "Run a Sega Mega Drive / Genesis game with winit + wgpu (Direct3D 12) (proof of concept)"
)]
struct Args {
    /// The game: a file, `archive.zip#entry`, an http(s) URL or `romm:<id>`.
    rom: String,
    /// Window size as a multiple of the 320x224 picture.
    #[arg(long, default_value_t = 3)]
    scale: u32,
    /// Smooth (linear) scaling instead of sharp pixels.
    #[arg(long)]
    smooth: bool,
    /// Start in full screen.
    #[arg(long)]
    fullscreen: bool,
    /// Run without limiting the speed to the machine's frame rate.
    #[arg(long)]
    unlimited: bool,
    /// Quit after this many frames (for testing).
    #[arg(long)]
    frames: Option<u64>,
    /// With --frames: write the last picture to this PNG file before quitting.
    #[arg(long, requires = "frames")]
    dump_frame: Option<std::path::PathBuf>,
    /// A key press to send during the run, `FRAME:KEY[:FRAMES]` (e.g. `120:Start:5`); can be repeated.
    #[arg(long = "press", value_name = "FRAME:KEY[:FRAMES]")]
    press: Vec<String>,
}

fn keyboard_pad(key: KeyCode) -> Option<&'static str> {
    Some(match key {
        KeyCode::ArrowUp => "Joy1Up",
        KeyCode::ArrowDown => "Joy1Down",
        KeyCode::ArrowLeft => "Joy1Left",
        KeyCode::ArrowRight => "Joy1Right",
        KeyCode::KeyZ => "Joy1A",
        KeyCode::KeyX => "Joy1B",
        KeyCode::KeyC => "Joy1C",
        KeyCode::KeyA => "Joy1X",
        KeyCode::KeyS => "Joy1Y",
        KeyCode::KeyD => "Joy1Z",
        KeyCode::Enter => "Joy1Start",
        KeyCode::ShiftRight => "Joy1Mode",
        _ => return None,
    })
}

fn gamepad_button(button: Button) -> Option<&'static str> {
    Some(match button {
        Button::DPadUp => "Up",
        Button::DPadDown => "Down",
        Button::DPadLeft => "Left",
        Button::DPadRight => "Right",
        Button::West => "A",
        Button::South => "B",
        Button::East => "C",
        Button::LeftTrigger => "X",
        Button::North => "Y",
        Button::RightTrigger => "Z",
        Button::Start => "Start",
        Button::Select => "Mode",
        _ => return None,
    })
}

/// A gamepad's left stick as four direction buttons, with a dead zone and hysteresis (`up` is -y: gilrs has up positive).
#[derive(Default, Clone, Copy)]
struct Stick {
    x: f32,
    y: f32,
    held: [bool; 4], // left, right, up, down
}

impl Stick {
    fn axis(&mut self, axis: Axis, value: f32) -> Vec<(&'static str, bool)> {
        match axis {
            Axis::LeftStickX => self.x = value,
            Axis::LeftStickY => self.y = -value,
            _ => return Vec::new(),
        }
        let wanted = [
            (self.x, false, "Left"),
            (self.x, true, "Right"),
            (self.y, false, "Up"),
            (self.y, true, "Down"),
        ];
        let mut changes = Vec::new();
        for (i, (v, positive, name)) in wanted.into_iter().enumerate() {
            let v = if positive { v } else { -v };
            let now = if self.held[i] { v > 0.3 } else { v > 0.5 };
            if now != self.held[i] {
                self.held[i] = now;
                changes.push((name, now));
            }
        }
        changes
    }
}

struct App {
    args: Args,
    machine: Machine,
    presses: Vec<util::ScriptedPress>,
    audio: Option<audio::Audio>,
    gilrs: Option<Gilrs>,
    pads: Vec<(GamepadId, Stick)>,
    window: Option<Arc<Window>>,
    gfx: Option<gfx::Gfx>,
    picture: Option<(u32, u32)>,
    last_rgb: Vec<u8>,
    frame_no: u64,
    paused: bool,
    fullscreen: bool,
    next_frame: Instant,
    fps_since: (Instant, u32),
    result: Result<(), String>,
}

impl App {
    fn shape(&self) -> f32 {
        let (w, h) = self.picture.unwrap_or((320, 224));
        let aspect = match self.machine.pixel_aspect {
            (0, _) | (_, 0) => 1.0,
            (a, b) => f32::from(a) / f32::from(b),
        };
        w as f32 * aspect / h as f32
    }

    fn pad_key(&self, id: GamepadId, name: &str) -> Option<String> {
        let port = self.pads.iter().position(|(p, _)| *p == id)? + 1;
        Some(format!("Joy{port}{name}"))
    }

    fn poll_gamepads(&mut self) {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };
        let mut events = Vec::new();
        while let Some(event) = gilrs.next_event() {
            events.push(event);
        }
        for event in events {
            match event.event {
                EventType::Connected => {
                    if self.pads.len() < 4 && !self.pads.iter().any(|(p, _)| *p == event.id) {
                        let name = self
                            .gilrs
                            .as_ref()
                            .map(|g| g.gamepad(event.id).name().to_string());
                        eprintln!(
                            "gamepad {} is pad {}",
                            name.unwrap_or_default(),
                            self.pads.len() + 1
                        );
                        self.pads.push((event.id, Stick::default()));
                    }
                }
                EventType::Disconnected => self.pads.retain(|(p, _)| *p != event.id),
                EventType::ButtonPressed(button, _) | EventType::ButtonReleased(button, _) => {
                    let pressed = matches!(event.event, EventType::ButtonPressed(..));
                    if let Some(key) =
                        gamepad_button(button).and_then(|n| self.pad_key(event.id, n))
                    {
                        self.machine.key(&key, pressed);
                    }
                }
                EventType::AxisChanged(axis, value, _) => {
                    if let Some(i) = self.pads.iter().position(|(p, _)| *p == event.id) {
                        for (name, pressed) in self.pads[i].1.axis(axis, value) {
                            self.machine.key(&format!("Joy{}{name}", i + 1), pressed);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        self.result = Err(error);
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let scale = f64::from(self.args.scale.max(1));
        let attributes = Window::default_attributes()
            .with_title("rcdwgpu - Sega Mega Drive / Genesis")
            .with_inner_size(LogicalSize::new(320.0 * scale, 224.0 * scale))
            .with_fullscreen(self.args.fullscreen.then_some(Fullscreen::Borderless(None)));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => return self.fail(event_loop, e.to_string()),
        };
        match gfx::Gfx::new(window.clone(), self.args.smooth) {
            Ok(gfx) => {
                eprintln!("graphics: {}", gfx.adapter_description);
                self.gfx = Some(gfx);
            }
            Err(e) => return self.fail(event_loop, e),
        }
        self.window = Some(window);
        self.next_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gfx) = self.gfx.as_mut() {
                    gfx.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                let shape = self.shape();
                if let Some(gfx) = self.gfx.as_mut() {
                    gfx.render(shape);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                if pressed && !event.repeat {
                    match code {
                        KeyCode::Escape => return event_loop.exit(),
                        KeyCode::F11 => {
                            self.fullscreen = !self.fullscreen;
                            if let Some(w) = &self.window {
                                w.set_fullscreen(
                                    self.fullscreen.then_some(Fullscreen::Borderless(None)),
                                );
                            }
                            return;
                        }
                        KeyCode::F10 => return self.machine.reset(),
                        KeyCode::KeyP => {
                            self.paused = !self.paused;
                            return;
                        }
                        _ => {}
                    }
                }
                if !event.repeat
                    && let Some(name) = keyboard_pad(code)
                {
                    self.machine.key(name, pressed);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Poll);
        if self.gfx.is_none() || event_loop.exiting() || self.result.is_err() {
            return;
        }
        if self.paused {
            std::thread::sleep(Duration::from_millis(16));
            self.next_frame = Instant::now();
            return;
        }
        if !self.args.unlimited {
            let now = Instant::now();
            if self.next_frame > now {
                std::thread::sleep(self.next_frame - now);
            }
        }
        self.poll_gamepads();
        for press in &self.presses {
            if self.frame_no == press.frame {
                self.machine.key(&press.key, true);
            }
            if self.frame_no == press.frame + press.frames {
                self.machine.key(&press.key, false);
            }
        }
        let period = self.machine.run_frame();
        self.frame_no += 1;
        if let Some(audio) = &self.audio {
            audio.push(&self.machine.audio());
        }
        if let Some((w, h, rgb)) = self.machine.picture() {
            if let Some(gfx) = self.gfx.as_mut() {
                gfx.upload(w, h, &rgb);
            }
            self.picture = Some((w, h));
            self.last_rgb = rgb;
        }
        let shape = self.shape();
        if let Some(gfx) = self.gfx.as_mut() {
            gfx.render(shape);
        }

        if !self.args.unlimited {
            self.next_frame += period;
            let now = Instant::now();
            if now > self.next_frame + Duration::from_millis(100) {
                self.next_frame = now; // far behind: do not run to catch up
            }
        }
        self.fps_since.1 += 1;
        let elapsed = self.fps_since.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let fps = f64::from(self.fps_since.1) / elapsed.as_secs_f64();
            if let Some(w) = &self.window {
                w.set_title(&format!(
                    "rcdwgpu - Sega Mega Drive / Genesis - {fps:.1} fps"
                ));
            }
            self.fps_since = (Instant::now(), 0);
        }
        if self.args.frames.is_some_and(|n| self.frame_no >= n) {
            if let (Some(path), Some((w, h))) = (self.args.dump_frame.clone(), self.picture) {
                match util::write_png(&path, w, h, &self.last_rgb) {
                    Ok(()) => eprintln!("wrote {} ({w}x{h})", path.display()),
                    Err(e) => self.result = Err(e),
                }
            }
            event_loop.exit();
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let presses = args
        .press
        .iter()
        .map(|p| util::parse_press(p))
        .collect::<Result<Vec<_>, _>>()?;
    let machine = Machine::create(util::load_rom(&args.rom)?)?;
    let audio = audio::Audio::new(machine.audio_rate, usize::from(machine.audio_channels))
        .inspect_err(|e| eprintln!("no sound: {e}"))
        .ok();
    let gilrs = Gilrs::new()
        .inspect_err(|e| eprintln!("no gamepads: {e}"))
        .ok();
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    let mut app = App {
        fullscreen: args.fullscreen,
        args,
        machine,
        presses,
        audio,
        gilrs,
        pads: Vec::new(),
        window: None,
        gfx: None,
        picture: None,
        last_rgb: Vec::new(),
        frame_no: 0,
        paused: false,
        next_frame: Instant::now(),
        fps_since: (Instant::now(), 0),
        result: Ok(()),
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.result
}

fn main() -> std::process::ExitCode {
    match run(Args::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rcdwgpu: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
