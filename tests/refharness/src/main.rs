//! refharness: drive a libretro core (a black box) through libretro.h's public ABI and record what it produces.
//!
//!     refharness CORE ROM --frames N [--system-dir D] [--input script.txt] [--option key=value ...]
//!         [--ram-at N:file ...] [--out-ram file] [--out-vram file] [--out-save file] [--ppm-at N:file ...] [--info]
//!
//! Prints one line per frame: `frame N video <sha256> WxH audio <sha256> <samples>`, after `# ...` header lines naming the
//! core, its version and the library's own SHA-256. The same `InputScript` (see the library) replays against our emulator.
//! Core, ROM and system files are untrusted: nothing from them but the core's declared name and version is printed.

use refharness::{InputScript, PixelFormat, audio_hash, hex, to_rgb888, video_hash};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Mutex;

#[repr(C)]
struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}
#[repr(C)]
struct SystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}
#[repr(C)]
#[derive(Default)]
struct Geometry {
    base_width: u32,
    base_height: u32,
    max_width: u32,
    max_height: u32,
    aspect_ratio: f32,
}
#[repr(C)]
#[derive(Default)]
struct Timing {
    fps: f64,
    sample_rate: f64,
}
#[repr(C)]
#[derive(Default)]
struct AvInfo {
    geometry: Geometry,
    timing: Timing,
}

struct State {
    system_dir: CString,
    options: HashMap<String, CString>,
    format: PixelFormat,
    mask: u16,
    last_video: Option<(Vec<u8>, usize, usize)>,
    frame_audio: Vec<i16>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap().as_mut().expect("state"))
}

extern "C" fn environment(cmd: u32, data: *mut c_void) -> bool {
    if std::env::var_os("REFHARNESS_TRACE").is_some() { eprintln!("env {cmd}"); }
    // Bit 16 marks an experimental command; it is not part of the identity.
    match cmd & 0xFFFF {
        3 => unsafe { *(data as *mut bool) = true; true }, // GET_CAN_DUPE
        9 | 31 => with(|s| unsafe { *(data as *mut *const c_char) = s.system_dir.as_ptr(); true }), // system, save dir
        10 => {
            let fmt = unsafe { *(data as *const u32) };
            with(|s| {
                s.format = match fmt {
                    0 => PixelFormat::Xrgb1555,
                    1 => PixelFormat::Xrgb8888,
                    2 => PixelFormat::Rgb565,
                    _ => return false,
                };
                true
            })
        }
        15 => {
            // GET_VARIABLE { key, value }
            let var = data as *mut [*const c_char; 2];
            let key = unsafe { CStr::from_ptr((*var)[0]) }.to_string_lossy().into_owned();
            with(|s| match s.options.get(&key) {
                Some(v) => unsafe { (*var)[1] = v.as_ptr(); true },
                None => false,
            })
        }
        17 => unsafe { *(data as *mut bool) = false; true }, // GET_VARIABLE_UPDATE
        52 => unsafe { *(data as *mut u32) = 0; true },       // GET_CORE_OPTIONS_VERSION
        11 | 16 | 32 | 35 | 36 | 37 | 8 | 18 | 12 | 1 | 6 => true, // accepted, ignored
        _ => false,
    }
}

extern "C" fn video(data: *const c_void, w: u32, h: u32, pitch: usize) {
    if data.is_null() {
        return; // duplicate frame: the previous picture stays
    }
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, pitch * h as usize) };
    with(|s| {
        let rgb = to_rgb888(bytes, w as usize, h as usize, pitch, s.format);
        s.last_video = Some((rgb, w as usize, h as usize));
    });
}
extern "C" fn audio_sample(l: i16, r: i16) {
    with(|s| s.frame_audio.extend([l, r]));
}
extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    let samples = unsafe { std::slice::from_raw_parts(data, frames * 2) };
    with(|s| s.frame_audio.extend_from_slice(samples));
    frames
}
extern "C" fn input_poll() {}
extern "C" fn input_state(port: u32, device: u32, _index: u32, id: u32) -> i16 {
    if port != 0 || device != 1 || id > 15 {
        return 0;
    }
    with(|s| ((s.mask >> id) & 1) as i16)
}

fn die(msg: &str) -> ! {
    eprintln!("refharness: {msg}");
    std::process::exit(2)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut positional, mut frames) = (Vec::new(), 0u64);
    let (mut system_dir, mut input, mut info_only) = (String::from("."), None, false);
    let mut options = HashMap::new();
    let (mut ram_at, mut ppm_at) = (Vec::new(), Vec::new());
    let (mut out_ram, mut out_vram, mut out_save) = (None, None, None);
    let split = |v: String| -> (u64, String) {
        let (n, f) = v.split_once(':').unwrap_or_else(|| die("expected FRAME:FILE"));
        (n.parse().unwrap_or_else(|_| die("bad frame number")), f.to_string())
    };
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
        match a.as_str() {
            "--frames" => frames = val().parse().unwrap_or_else(|_| die("bad --frames")),
            "--system-dir" => system_dir = val(),
            "--input" => input = Some(val()),
            "--option" => {
                let v = val();
                let (k, v) = v.split_once('=').unwrap_or_else(|| die("--option key=value"));
                options.insert(k.to_string(), CString::new(v).unwrap());
            }
            "--ram-at" => ram_at.push(split(val())),
            "--ppm-at" => ppm_at.push(split(val())),
            "--out-ram" => out_ram = Some(val()),
            "--out-vram" => out_vram = Some(val()),
            "--out-save" => out_save = Some(val()),
            "--info" => info_only = true,
            _ => positional.push(a),
        }
    }
    let core_path = positional.first().unwrap_or_else(|| die("usage: refharness CORE ROM --frames N"));
    let script = match &input {
        Some(p) => InputScript::parse(&std::fs::read_to_string(p).unwrap_or_else(|e| die(&format!("{p}: {e}"))))
            .unwrap_or_else(|e| die(&e)),
        None => InputScript::default(),
    };
    *STATE.lock().unwrap() = Some(State {
        system_dir: CString::new(system_dir).unwrap(),
        options,
        format: PixelFormat::Xrgb1555,
        mask: 0,
        last_video: None,
        frame_audio: Vec::new(),
    });

    let core_bytes = std::fs::read(core_path).unwrap_or_else(|e| die(&format!("core: {e}")));
    println!("# library-sha256 {}", hex(&Sha256::digest(&core_bytes)));
    let lib = unsafe { libloading::Library::new(core_path) }.unwrap_or_else(|e| die(&format!("load core: {e}")));
    macro_rules! sym {
        ($name:literal, $ty:ty) => {
            *unsafe { lib.get::<$ty>($name) }.unwrap_or_else(|e| die(&format!("symbol: {e}")))
        };
    }
    let api_version = sym!(b"retro_api_version\0", unsafe extern "C" fn() -> u32);
    let get_system_info = sym!(b"retro_get_system_info\0", unsafe extern "C" fn(*mut SystemInfo));
    let get_av_info = sym!(b"retro_get_system_av_info\0", unsafe extern "C" fn(*mut AvInfo));
    let set_env = sym!(b"retro_set_environment\0", unsafe extern "C" fn(extern "C" fn(u32, *mut c_void) -> bool));
    let set_video = sym!(b"retro_set_video_refresh\0", unsafe extern "C" fn(extern "C" fn(*const c_void, u32, u32, usize)));
    let set_sample = sym!(b"retro_set_audio_sample\0", unsafe extern "C" fn(extern "C" fn(i16, i16)));
    let set_batch = sym!(b"retro_set_audio_sample_batch\0", unsafe extern "C" fn(extern "C" fn(*const i16, usize) -> usize));
    let set_poll = sym!(b"retro_set_input_poll\0", unsafe extern "C" fn(extern "C" fn()));
    let set_state = sym!(b"retro_set_input_state\0", unsafe extern "C" fn(extern "C" fn(u32, u32, u32, u32) -> i16));
    let init = sym!(b"retro_init\0", unsafe extern "C" fn());
    let load_game = sym!(b"retro_load_game\0", unsafe extern "C" fn(*const GameInfo) -> bool);
    let run = sym!(b"retro_run\0", unsafe extern "C" fn());
    let get_mem = sym!(b"retro_get_memory_data\0", unsafe extern "C" fn(u32) -> *mut c_void);
    let get_mem_size = sym!(b"retro_get_memory_size\0", unsafe extern "C" fn(u32) -> usize);

    if unsafe { api_version() } != 1 {
        die("core speaks another libretro API version");
    }
    let mut si: SystemInfo = unsafe { std::mem::zeroed() };
    unsafe { get_system_info(&mut si) };
    let name = unsafe { CStr::from_ptr(si.library_name) }.to_string_lossy().into_owned();
    let version = unsafe { CStr::from_ptr(si.library_version) }.to_string_lossy().into_owned();
    println!("# core {name} {version}");
    if info_only {
        return;
    }
    let rom_path = positional.get(1).unwrap_or_else(|| die("ROM missing"));
    let rom = std::fs::read(rom_path).unwrap_or_else(|e| die(&format!("rom: {e}")));
    println!("# rom-sha256 {}", hex(&Sha256::digest(&rom)));

    unsafe {
        let t = |m: &str| if std::env::var_os("REFHARNESS_TRACE").is_some() { eprintln!("step {m}") };
        set_env(environment);
        t("env");
        init();
        t("init");
        set_video(video); t("set_video");
        set_sample(audio_sample); t("set_sample");
        set_batch(audio_batch); t("set_batch");
        set_poll(input_poll); t("set_poll");
        set_state(input_state); t("set_state");
        t("callbacks");
    }
    let cpath = CString::new(rom_path.as_str()).unwrap();
    let game = GameInfo {
        path: cpath.as_ptr(),
        data: if si.need_fullpath { std::ptr::null() } else { rom.as_ptr() as *const c_void },
        size: rom.len(),
        meta: std::ptr::null(),
    };
    if !unsafe { load_game(&game) } {
        die("core refused the game");
    }
    let mut av = AvInfo::default();
    unsafe { get_av_info(&mut av) };
    println!("# av {}x{} fps {:.4} rate {:.1}", av.geometry.base_width, av.geometry.base_height, av.timing.fps, av.timing.sample_rate);

    let dump = |kind: u32, path: &str| {
        let (p, n) = unsafe { (get_mem(kind), get_mem_size(kind)) };
        if p.is_null() || n == 0 {
            eprintln!("refharness: core has no memory of kind {kind}");
            return;
        }
        std::fs::write(path, unsafe { std::slice::from_raw_parts(p as *const u8, n) }).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    };
    for frame in 1..=frames {
        with(|s| {
            s.mask = script.mask_at(frame);
            s.frame_audio.clear();
        });
        unsafe { run() };
        let (vh, w, h, ah, n) = with(|s| {
            let (rgb, w, h) = s.last_video.clone().unwrap_or_default();
            (video_hash(&rgb, w, h), w, h, audio_hash(&s.frame_audio), s.frame_audio.len())
        });
        println!("frame {frame} video {vh} {w}x{h} audio {ah} {n}");
        for (_, f) in ram_at.iter().filter(|(n, _)| *n == frame) {
            dump(2, f);
        }
        for (_, f) in ppm_at.iter().filter(|(n, _)| *n == frame) {
            let (rgb, w, h) = with(|s| s.last_video.clone().unwrap_or_default());
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            out.extend(rgb);
            std::fs::write(f, out).unwrap_or_else(|e| die(&format!("{f}: {e}")));
        }
    }
    if let Some(f) = out_ram { dump(2, &f) }
    if let Some(f) = out_vram { dump(3, &f) }
    if let Some(f) = out_save { dump(0, &f) }
    // The core stays loaded until the process ends: unloading a core is not something every one survives.
}
