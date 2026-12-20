//! rcdsdl: a proof of concept that runs a retroclawd machine in an SDL3 window (rendering, sound, keyboard, gamepads)
//! instead of Bevy. It links the Sega Mega Drive / Genesis adapter and talks to it through the same typed
//! `MachineAdapter` calls the real host (`rcd`) uses; nothing else of `rcd` is reused, so it builds without Bevy.
//!
//! ```text
//! rcdsdl game.md            a file (a .zip is unpacked; `archive.zip#entry` picks an entry)
//! rcdsdl romm:1234          a game of the RomM server (same settings and cache as rcd)
//! ```

mod romm;

use std::time::{Duration, Instant};

use adapter_api::{
    BinaryBlob, MachineAdapter, MachineCommand, MachineCreateRequest, MachineInstanceCallRequest,
    MachineInstanceHandle, MachineResponse,
};
use clap::Parser;
use sdl3::audio::{AudioFormat, AudioSpec};
use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button};
use sdl3::joystick::JoystickId;
use sdl3::keyboard::Keycode;
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{FRect, ScaleMode};

#[derive(Parser)]
#[command(
    version,
    about = "Run a Sega Mega Drive / Genesis game in an SDL3 window (proof of concept)"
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

const MACHINE_ID: &str = "sega-genesis";

/// One machine instance of an adapter, with the few calls the player needs.
struct Machine {
    adapter: &'static dyn MachineAdapter,
    instance: MachineInstanceHandle,
    clock_hz: u64,
    frame_rate: (u32, u32),
    pixel_aspect: (u16, u16),
    audio_channels: u8,
    audio_rate: u32,
    /// The machine has said where its own frames end; the clock budget is then only a safety limit.
    ends_frames: bool,
}

impl Machine {
    fn create(rom: Vec<u8>) -> Result<Self, String> {
        let adapter = sega_adapter_impl::adapter();
        let created = adapter.create_instance(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: None,
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom,
            }],
            options: Vec::new(),
        })?;
        let meta = created.metadata;
        let mut machine = Machine {
            adapter,
            instance: created.instance,
            clock_hz: 0,
            frame_rate: meta.frame_rate,
            pixel_aspect: meta.pixel_aspect,
            audio_channels: meta.audio_channels.max(1),
            audio_rate: if meta.audio_sample_rate == 0 {
                44_100
            } else {
                meta.audio_sample_rate
            },
            ends_frames: false,
        };
        machine.clock_hz = match machine.call(MachineCommand::GetClockHz)? {
            MachineResponse::ClockHz(hz) => hz,
            other => return Err(format!("GetClockHz answered {other:?}")),
        };
        if machine.frame_rate.0 == 0 || machine.frame_rate.1 == 0 {
            machine.frame_rate = match machine.call(MachineCommand::GetFrameHz)? {
                MachineResponse::FrameHz(hz) => (hz as u32, 1),
                other => return Err(format!("GetFrameHz answered {other:?}")),
            };
        }
        Ok(machine)
    }

    fn call(&self, command: MachineCommand) -> Result<MachineResponse, String> {
        self.adapter
            .instance_call(self.instance, MachineInstanceCallRequest { command })
            .map(|r| r.response)
    }

    /// The machine's current frame rate: it can change as it runs (the video registers set it).
    fn current_rate(&self) -> (u32, u32) {
        match self.call(MachineCommand::GetFrameRate) {
            Ok(MachineResponse::FrameRate(n, d)) if n != 0 && d != 0 => (n, d),
            _ => self.frame_rate,
        }
    }

    /// Runs one frame and returns how long it should last in real time.
    fn run_frame(&mut self) -> Duration {
        let _ = self.call(MachineCommand::RequestInterrupt);
        let (num, den) = self.current_rate();
        let budget = (self.clock_hz * u64::from(den) / u64::from(num)).max(1);
        let limit = if self.ends_frames { budget * 2 } else { budget };
        let mut spent = 0u64;
        loop {
            let (cycles, frame_ended) = self.adapter.step_frame(self.instance);
            spent += u64::from(cycles);
            if frame_ended {
                self.ends_frames = true;
            }
            if frame_ended || spent >= limit {
                break;
            }
        }
        Duration::from_secs_f64(f64::from(den) / f64::from(num))
    }

    fn picture(&self) -> Option<(u32, u32, Vec<u8>)> {
        match self.call(MachineCommand::RenderFrame) {
            Ok(MachineResponse::Frame { width, height, rgb }) => Some((width, height, rgb)),
            _ => None,
        }
    }

    fn audio(&self) -> Vec<f32> {
        match self.call(MachineCommand::DrainAudio) {
            Ok(MachineResponse::AudioPcm { samples, .. }) => samples,
            _ => Vec::new(),
        }
    }

    fn key(&self, key: &str, pressed: bool) {
        let _ = self.call(MachineCommand::KeyEvent {
            key: key.to_string(),
            pressed,
        });
    }

    fn reset(&self) {
        let _ = self.call(MachineCommand::Reset);
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.adapter.destroy_instance(self.instance);
    }
}

/// The machine key a keyboard key stands for (pad 1; the names are the adapter's own).
fn keyboard_pad(key: Keycode) -> Option<&'static str> {
    Some(match key {
        Keycode::Up => "Joy1Up",
        Keycode::Down => "Joy1Down",
        Keycode::Left => "Joy1Left",
        Keycode::Right => "Joy1Right",
        Keycode::Z => "Joy1A",
        Keycode::X => "Joy1B",
        Keycode::C => "Joy1C",
        Keycode::A => "Joy1X",
        Keycode::S => "Joy1Y",
        Keycode::D => "Joy1Z",
        Keycode::Return => "Joy1Start",
        Keycode::RShift => "Joy1Mode",
        _ => return None,
    })
}

/// The button name of pad `port` (1-4) a gamepad button stands for.
fn gamepad_button(port: usize, button: Button) -> Option<String> {
    let name = match button {
        Button::DPadUp => "Up",
        Button::DPadDown => "Down",
        Button::DPadLeft => "Left",
        Button::DPadRight => "Right",
        Button::West => "A",
        Button::South => "B",
        Button::East => "C",
        Button::LeftShoulder => "X",
        Button::North => "Y",
        Button::RightShoulder => "Z",
        Button::Start => "Start",
        Button::Back => "Mode",
        _ => return None,
    };
    Some(format!("Joy{port}{name}"))
}

/// The left stick as four direction buttons, with a dead zone and hysteresis.
#[derive(Default, Clone, Copy)]
struct Stick {
    x: i16,
    y: i16,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
}

impl Stick {
    const ON: i16 = 16_000;
    const OFF: i16 = 10_000;

    fn hold(down: bool, value: i16, positive: bool) -> bool {
        let v = if positive { value } else { -value };
        if down { v > Self::OFF } else { v > Self::ON }
    }

    /// Updates from an axis event and returns the (button, pressed) changes.
    fn axis(&mut self, axis: Axis, value: i16) -> Vec<(&'static str, bool)> {
        let mut changes = Vec::new();
        match axis {
            Axis::LeftX => self.x = value,
            Axis::LeftY => self.y = value,
            _ => return changes,
        }
        let (x, y) = (self.x, self.y);
        let now = [
            (Self::hold(self.left, x, false), "Left"),
            (Self::hold(self.right, x, true), "Right"),
            (Self::hold(self.up, y, false), "Up"),
            (Self::hold(self.down, y, true), "Down"),
        ];
        let before = [self.left, self.right, self.up, self.down];
        for ((pressed, name), was) in now.into_iter().zip(before) {
            if pressed != was {
                changes.push((name, pressed));
            }
        }
        [self.left, self.right, self.up, self.down] = now.map(|(p, _)| p);
        changes
    }
}

/// A scripted key press for `--press`.
struct ScriptedPress {
    frame: u64,
    key: String,
    frames: u64,
}

fn parse_press(text: &str) -> Result<ScriptedPress, String> {
    let mut parts = text.split(':');
    let bad = || format!("--press \"{text}\": expected FRAME:KEY[:FRAMES]");
    let frame = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
    let key = parts.next().ok_or_else(bad)?;
    let frames = parts
        .next()
        .map_or(Ok(3), |p| p.parse())
        .map_err(|_| bad())?;
    let key = if key.to_ascii_lowercase().starts_with("joy") {
        key.to_string()
    } else {
        format!("Joy1{key}")
    };
    Ok(ScriptedPress { frame, key, frames })
}

fn load_rom(source: &str) -> Result<Vec<u8>, String> {
    let path = match romm::parse_source(source) {
        Some(id) => romm::fetch(id?)?.to_string_lossy().into_owned(),
        None => source.to_string(),
    };
    let mut loader = file_loader::FileLoader::new(file_loader::LoaderConfig::default())?;
    Ok(loader.load_binary(&path)?.bytes)
}

fn write_png(path: &std::path::Path, width: u32, height: u32, rgb: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgb).map_err(|e| e.to_string())
}

fn run(args: Args) -> Result<(), String> {
    let presses = args
        .press
        .iter()
        .map(|p| parse_press(p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut machine = Machine::create(load_rom(&args.rom)?)?;

    // Gamepads on Windows need the joystick thread when no window has focus.
    sdl3::hint::set("SDL_JOYSTICK_THREAD", "1");
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let video = sdl.video().map_err(|e| e.to_string())?;
    let audio = sdl.audio().map_err(|e| e.to_string())?;
    let gamepads = sdl.gamepad().map_err(|e| e.to_string())?;

    let scale = args.scale.max(1);
    let mut window = video
        .window(
            "rcdsdl - Sega Mega Drive / Genesis",
            320 * scale,
            224 * scale,
        )
        .position_centered()
        .resizable()
        .build()
        .map_err(|e| e.to_string())?;
    if args.fullscreen {
        window.set_fullscreen(true).map_err(|e| e.to_string())?;
    }
    let mut canvas = window.into_canvas();
    let texture_creator = canvas.texture_creator();
    let mut texture: Option<(sdl3::render::Texture<'_>, u32, u32)> = None;

    // Sound: a stream the machine's samples are queued on; the device converts to what it plays.
    let spec = AudioSpec {
        freq: Some(machine.audio_rate as i32),
        channels: Some(i32::from(machine.audio_channels)),
        format: Some(AudioFormat::f32_sys()),
    };
    let audio_stream = audio
        .open_playback_device(&spec)
        .and_then(|device| device.open_device_stream(Some(&spec)))
        .inspect_err(|e| eprintln!("no sound: {e}"))
        .ok();
    if let Some(stream) = &audio_stream {
        stream.resume().map_err(|e| e.to_string())?;
    }
    let bytes_per_second = machine.audio_rate as usize * usize::from(machine.audio_channels) * 4;

    // Gamepads: the first one connected is pad 1, the next pad 2, ...; keyed by SDL's instance id.
    let mut pads: Vec<(JoystickId, sdl3::gamepad::Gamepad, Stick)> = Vec::new();
    let open_pad = |id, pads: &mut Vec<(JoystickId, sdl3::gamepad::Gamepad, Stick)>| {
        if pads.len() >= 4 || pads.iter().any(|(i, _, _)| *i == id) {
            return;
        }
        match gamepads.open(id) {
            Ok(pad) => {
                eprintln!(
                    "gamepad {} is pad {}",
                    pad.name().unwrap_or_else(|| "(unnamed)".into()),
                    pads.len() + 1
                );
                pads.push((id, pad, Stick::default()));
            }
            Err(e) => eprintln!("cannot open gamepad: {e}"),
        }
    };
    for id in gamepads.gamepads().unwrap_or_default() {
        open_pad(id, &mut pads);
    }

    let mut events = sdl.event_pump().map_err(|e| e.to_string())?;
    let mut frame_no = 0u64;
    let mut paused = false;
    let mut fullscreen = args.fullscreen;
    let mut last_picture: Option<(u32, u32, Vec<u8>)> = None;
    let mut next_frame = Instant::now();
    let mut fps_since = (Instant::now(), 0u32);

    'running: loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                Event::KeyDown {
                    keycode: Some(key),
                    repeat: false,
                    ..
                } => match key {
                    Keycode::F11 => {
                        fullscreen = !fullscreen;
                        let _ = canvas.window_mut().set_fullscreen(fullscreen);
                    }
                    Keycode::F10 => machine.reset(),
                    Keycode::P => paused = !paused,
                    _ => {
                        if let Some(name) = keyboard_pad(key) {
                            machine.key(name, true);
                        }
                    }
                },
                Event::KeyUp {
                    keycode: Some(key), ..
                } => {
                    if let Some(name) = keyboard_pad(key) {
                        machine.key(name, false);
                    }
                }
                Event::GamepadAdded { which, .. } => open_pad(which, &mut pads),
                Event::GamepadRemoved { which, .. } => pads.retain(|(id, _, _)| *id != which),
                Event::GamepadButtonDown { which, button, .. }
                | Event::GamepadButtonUp { which, button, .. } => {
                    let pressed = matches!(event, Event::GamepadButtonDown { .. });
                    if let Some(port) = pads.iter().position(|(id, _, _)| *id == which)
                        && let Some(name) = gamepad_button(port + 1, button)
                    {
                        machine.key(&name, pressed);
                    }
                }
                Event::GamepadAxisMotion {
                    which, axis, value, ..
                } => {
                    if let Some(port) = pads.iter().position(|(id, _, _)| *id == which) {
                        for (name, pressed) in pads[port].2.axis(axis, value) {
                            machine.key(&format!("Joy{}{name}", port + 1), pressed);
                        }
                    }
                }
                _ => {}
            }
        }

        if !paused {
            for press in &presses {
                if frame_no == press.frame {
                    machine.key(&press.key, true);
                }
                if frame_no == press.frame + press.frames {
                    machine.key(&press.key, false);
                }
            }
            let period = machine.run_frame();
            frame_no += 1;

            let samples = machine.audio();
            if let Some(stream) = &audio_stream {
                // Never let the queue grow past a quarter of a second: a stall must not become a delay.
                if stream.queued_bytes().unwrap_or(0) as usize > bytes_per_second / 4 {
                    let _ = stream.clear();
                }
                let _ = stream.put_data_f32(&samples);
            }
            if let Some(picture) = machine.picture() {
                last_picture = Some(picture);
            }

            if !args.unlimited {
                next_frame += period;
                let now = Instant::now();
                if next_frame > now {
                    std::thread::sleep(next_frame - now);
                } else if now - next_frame > Duration::from_millis(100) {
                    next_frame = now; // far behind (a drag of the window, say): do not run to catch up
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(16));
            next_frame = Instant::now();
        }

        if let Some((w, h, rgb)) = &last_picture {
            if texture
                .as_ref()
                .is_none_or(|(_, tw, th)| (*tw, *th) != (*w, *h))
            {
                let mut t = texture_creator
                    .create_texture_streaming(PixelFormat::RGB24, *w, *h)
                    .map_err(|e| e.to_string())?;
                t.set_scale_mode(if args.smooth {
                    ScaleMode::Linear
                } else {
                    ScaleMode::Nearest
                });
                texture = Some((t, *w, *h));
            }
            if let Some((t, _, _)) = texture.as_mut() {
                t.update(None, rgb, *w as usize * 3)
                    .map_err(|e| e.to_string())?;
            }
            // Letterbox: the largest picture of the right shape that fits the window.
            let (ww, wh) = canvas.output_size().map_err(|e| e.to_string())?;
            let (par_w, par_h) = match machine.pixel_aspect {
                (0, _) | (_, 0) => (1.0, 1.0),
                (a, b) => (f32::from(a), f32::from(b)),
            };
            let shape = *w as f32 * par_w / par_h / *h as f32;
            let (ww, wh) = (ww as f32, wh as f32);
            let (dw, dh) = if ww / wh > shape {
                (wh * shape, wh)
            } else {
                (ww, ww / shape)
            };
            canvas.set_draw_color(Color::BLACK);
            canvas.clear();
            if let Some((t, _, _)) = &texture {
                canvas
                    .copy(
                        t,
                        None,
                        Some(FRect::new((ww - dw) / 2.0, (wh - dh) / 2.0, dw, dh)),
                    )
                    .map_err(|e| e.to_string())?;
            }
            canvas.present();
        }

        fps_since.1 += 1;
        if fps_since.0.elapsed() >= Duration::from_secs(1) {
            let fps = f64::from(fps_since.1) / fps_since.0.elapsed().as_secs_f64();
            let _ = canvas.window_mut().set_title(&format!(
                "rcdsdl - Sega Mega Drive / Genesis - {fps:.1} fps"
            ));
            fps_since = (Instant::now(), 0);
        }

        if args.frames.is_some_and(|n| frame_no >= n) {
            if let (Some(path), Some((w, h, rgb))) = (&args.dump_frame, &last_picture) {
                write_png(path, *w, *h, rgb)?;
                eprintln!("wrote {} ({w}x{h})", path.display());
            }
            break;
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run(Args::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rcdsdl: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
