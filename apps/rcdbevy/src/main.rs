//! rcdbevy: the same test as rcdsdl and rcdwgpu, with Bevy. Window, picture, sound, keyboard and gamepads, and nothing
//! else of `rcd` (no UI, hotkeys, shaders, bezels, config, overlays ...). The machine side is identical to theirs.
//! Bevy compiles Vulkan in whatever features are chosen (`bevy_render` enables wgpu's `vulkan`), so Direct3D 12 only is
//! asked for at run time (`WgpuSettings::backends`), not by leaving Vulkan out of the build.
//!
//! ```text
//! rcdbevy game.md           a file (a .zip is unpacked; `archive.zip#entry` picks an entry)
//! rcdbevy romm:1234         a game of the RomM server (same settings and cache as rcd)
//! ```

mod audio;
mod machine;
mod romm;
mod util;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::audio::{AddAudioSource, AudioPlayer, PlaybackSettings};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::settings::{Backends, RenderCreation, WgpuSettings};
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode, WindowPlugin};
use clap::Parser;

use machine::Machine;

#[derive(Parser, Resource)]
#[command(
    version,
    about = "Run a Sega Mega Drive / Genesis game with Bevy (proof of concept)"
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

const KEYS: [(KeyCode, &str); 12] = [
    (KeyCode::ArrowUp, "Joy1Up"),
    (KeyCode::ArrowDown, "Joy1Down"),
    (KeyCode::ArrowLeft, "Joy1Left"),
    (KeyCode::ArrowRight, "Joy1Right"),
    (KeyCode::KeyZ, "Joy1A"),
    (KeyCode::KeyX, "Joy1B"),
    (KeyCode::KeyC, "Joy1C"),
    (KeyCode::KeyA, "Joy1X"),
    (KeyCode::KeyS, "Joy1Y"),
    (KeyCode::KeyD, "Joy1Z"),
    (KeyCode::Enter, "Joy1Start"),
    (KeyCode::ShiftRight, "Joy1Mode"),
];

const BUTTONS: [(GamepadButton, &str); 12] = [
    (GamepadButton::DPadUp, "Up"),
    (GamepadButton::DPadDown, "Down"),
    (GamepadButton::DPadLeft, "Left"),
    (GamepadButton::DPadRight, "Right"),
    (GamepadButton::West, "A"),
    (GamepadButton::South, "B"),
    (GamepadButton::East, "C"),
    (GamepadButton::LeftTrigger, "X"),
    (GamepadButton::North, "Y"),
    (GamepadButton::RightTrigger, "Z"),
    (GamepadButton::Start, "Start"),
    (GamepadButton::Select, "Mode"),
];

/// A gamepad's left stick as four direction buttons, with a dead zone and hysteresis.
#[derive(Default, Clone, Copy)]
struct Stick {
    held: [bool; 4], // left, right, up, down
}

impl Stick {
    /// `y` is positive down here. Returns the (button, pressed) changes.
    fn set(&mut self, x: f32, y: f32) -> Vec<(&'static str, bool)> {
        let wanted = [(-x, "Left"), (x, "Right"), (-y, "Up"), (y, "Down")];
        let mut changes = Vec::new();
        for (i, (v, name)) in wanted.into_iter().enumerate() {
            let now = if self.held[i] { v > 0.3 } else { v > 0.5 };
            if now != self.held[i] {
                self.held[i] = now;
                changes.push((name, now));
            }
        }
        changes
    }
}

#[derive(Resource)]
struct Player {
    machine: Machine,
    presses: Vec<util::ScriptedPress>,
    audio: audio::Queue,
    max_audio_samples: usize,
    frame_no: u64,
    paused: bool,
    next_frame: Instant,
    fps_since: (Instant, u32),
    picture: (u32, u32),
    last_rgb: Vec<u8>,
    done: bool,
    /// Shared with `run`: `App::run` moves the world away, so a resource cannot be read after it returns.
    error: Arc<Mutex<Option<String>>>,
}

#[derive(Resource)]
struct Screen(Handle<Image>);

#[derive(Resource, Default)]
struct Pads(Vec<(Entity, Stick)>);

fn blank_image(width: u32, height: u32, smooth: bool) -> Image {
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        vec![0u8; (width * height * 4) as usize],
        // sRGB texture on Bevy's sRGB surface: the machine's colours come out unchanged.
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    image.sampler = if smooth {
        ImageSampler::linear()
    } else {
        ImageSampler::nearest()
    };
    image
}

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut sounds: ResMut<Assets<audio::EmulatorAudio>>,
    player: Res<Player>,
    args: Res<Args>,
) {
    let handle = images.add(blank_image(320, 224, args.smooth));
    commands.spawn(Camera2d);
    commands.spawn(Sprite::from_image(handle.clone()));
    commands.insert_resource(Screen(handle));
    match audio::output_rate() {
        Some(out_rate) => {
            let source = sounds.add(audio::EmulatorAudio {
                queue: player.audio.clone(),
                in_rate: player.machine.audio_rate,
                in_channels: usize::from(player.machine.audio_channels),
                out_rate,
            });
            commands.spawn((AudioPlayer(source), PlaybackSettings::LOOP));
        }
        None => eprintln!("no sound: no audio output device"),
    }
}

fn input(
    mut player: ResMut<Player>,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<(Entity, &Gamepad)>,
    mut pads: ResMut<Pads>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    if keys.just_pressed(KeyCode::F10) {
        player.machine.reset();
    }
    if keys.just_pressed(KeyCode::KeyP) {
        player.paused = !player.paused;
    }
    if keys.just_pressed(KeyCode::F11)
        && let Ok(mut window) = windows.single_mut()
    {
        window.mode = if matches!(window.mode, WindowMode::Windowed) {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        } else {
            WindowMode::Windowed
        };
    }
    for (code, name) in KEYS {
        if keys.just_pressed(code) {
            player.machine.key(name, true);
        }
        if keys.just_released(code) {
            player.machine.key(name, false);
        }
    }

    // The first gamepad connected is pad 1, the next pad 2, ...
    pads.0.retain(|(e, _)| gamepads.contains(*e));
    for (entity, _) in &gamepads {
        if pads.0.len() < 4 && !pads.0.iter().any(|(e, _)| *e == entity) {
            pads.0.push((entity, Stick::default()));
            eprintln!("gamepad is pad {}", pads.0.len());
        }
    }
    for (port, (entity, stick)) in pads.0.iter_mut().enumerate() {
        let Ok((_, gamepad)) = gamepads.get(*entity) else {
            continue;
        };
        let port = port + 1;
        for (button, name) in BUTTONS {
            if gamepad.just_pressed(button) {
                player.machine.key(&format!("Joy{port}{name}"), true);
            }
            if gamepad.just_released(button) {
                player.machine.key(&format!("Joy{port}{name}"), false);
            }
        }
        let axis = gamepad.left_stick();
        for (name, pressed) in stick.set(axis.x, -axis.y) {
            player.machine.key(&format!("Joy{port}{name}"), pressed);
        }
    }
}

fn emulate(
    mut player: ResMut<Player>,
    args: Res<Args>,
    screen: Res<Screen>,
    mut images: ResMut<Assets<Image>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    if player.done {
        return;
    }
    if player.paused {
        std::thread::sleep(Duration::from_millis(16));
        player.next_frame = Instant::now();
        return;
    }
    if !args.unlimited {
        let now = Instant::now();
        if player.next_frame > now {
            std::thread::sleep(player.next_frame - now);
        }
    }
    let frame_no = player.frame_no;
    for i in 0..player.presses.len() {
        let (frame, frames) = (player.presses[i].frame, player.presses[i].frames);
        if frame_no == frame {
            player.machine.key(&player.presses[i].key, true);
        }
        if frame_no == frame + frames {
            player.machine.key(&player.presses[i].key, false);
        }
    }
    let period = player.machine.run_frame();
    player.frame_no += 1;
    {
        let samples = player.machine.audio();
        let mut queue = player.audio.lock().unwrap();
        queue.extend(samples);
        let excess = queue.len().saturating_sub(player.max_audio_samples);
        queue.drain(..excess);
    }
    if let Some((w, h, rgb)) = player.machine.picture()
        && let Some(mut image) = images.get_mut(&screen.0)
    {
        if (w, h) != player.picture {
            image.resize(Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            });
            player.picture = (w, h);
        }
        let rgba = image.data.get_or_insert_with(Vec::new);
        rgba.clear();
        for px in rgb.as_chunks::<3>().0 {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        player.last_rgb = rgb;
    }

    if !args.unlimited {
        player.next_frame += period;
        let now = Instant::now();
        if now > player.next_frame + Duration::from_millis(100) {
            player.next_frame = now; // far behind: do not run to catch up
        }
    }
    player.fps_since.1 += 1;
    let elapsed = player.fps_since.0.elapsed();
    if elapsed >= Duration::from_secs(1) {
        let fps = f64::from(player.fps_since.1) / elapsed.as_secs_f64();
        if let Ok(mut window) = windows.single_mut() {
            window.title = format!("rcdbevy - Sega Mega Drive / Genesis - {fps:.1} fps");
        }
        player.fps_since = (Instant::now(), 0);
    }
    if args.frames.is_some_and(|n| player.frame_no >= n) {
        if let Some(path) = &args.dump_frame {
            let (w, h) = player.picture;
            match util::write_png(path, w, h, &player.last_rgb) {
                Ok(()) => eprintln!("wrote {} ({w}x{h})", path.display()),
                Err(e) => *player.error.lock().unwrap() = Some(e),
            }
        }
        player.done = true;
        exit.write(AppExit::Success);
    }
}

/// Letterbox: the largest picture of the right shape that fits the window.
fn layout(
    player: Res<Player>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut sprites: Query<&mut Sprite>,
) {
    let (Ok(window), Ok(mut sprite)) = (windows.single(), sprites.single_mut()) else {
        return;
    };
    let aspect = match player.machine.pixel_aspect {
        (0, _) | (_, 0) => 1.0,
        (a, b) => f32::from(a) / f32::from(b),
    };
    let shape = player.picture.0 as f32 * aspect / player.picture.1 as f32;
    let (ww, wh) = (window.width(), window.height());
    sprite.custom_size = Some(if ww / wh > shape {
        Vec2::new(wh * shape, wh)
    } else {
        Vec2::new(ww, ww / shape)
    });
}

fn run(args: Args) -> Result<(), String> {
    let presses = args
        .press
        .iter()
        .map(|p| util::parse_press(p))
        .collect::<Result<Vec<_>, _>>()?;
    let machine = Machine::create(util::load_rom(&args.rom)?)?;
    let max_audio_samples = machine.audio_rate as usize * usize::from(machine.audio_channels) / 4;
    let scale = args.scale.max(1) as f32;
    let mode = if args.fullscreen {
        WindowMode::BorderlessFullscreen(MonitorSelection::Current)
    } else {
        WindowMode::Windowed
    };
    let error = Arc::new(Mutex::new(None));
    let player = Player {
        machine,
        presses,
        audio: Arc::new(Mutex::new(VecDeque::new())),
        max_audio_samples,
        frame_no: 0,
        paused: false,
        next_frame: Instant::now(),
        fps_since: (Instant::now(), 0),
        picture: (320, 224),
        last_rgb: Vec::new(),
        done: false,
        error: error.clone(),
    };
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "rcdbevy - Sega Mega Drive / Genesis".to_string(),
                    resolution: ((320.0 * scale) as u32, (224.0 * scale) as u32).into(),
                    mode,
                    present_mode: PresentMode::AutoNoVsync,
                    ..default()
                }),
                ..default()
            })
            .set(RenderPlugin {
                render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                    backends: Some(Backends::DX12),
                    ..default()
                })),
                ..default()
            }),
    )
    .add_audio_source::<audio::EmulatorAudio>()
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(args)
    .insert_resource(player)
    .init_resource::<Pads>()
    .add_systems(Startup, setup)
    .add_systems(Update, (input, emulate, layout).chain());
    app.run();
    let result = error.lock().unwrap().take();
    result.map_or(Ok(()), Err)
}

fn main() -> std::process::ExitCode {
    match run(Args::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rcdbevy: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
