//! Driving a libretro core through the public libretro.h ABI. One core at a time: the callbacks have no user data, so the
//! state is global (`run` takes a lock).

use crate::{InputScript, PixelFormat, audio_hash, hex, to_rgb888, video_hash};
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
    if std::env::var_os("REFHARNESS_TRACE").is_some() {
        eprintln!("env {cmd}");
    }
    // Bit 16 marks an experimental command; it is not part of the identity.
    match cmd & 0xFFFF {
        3 => unsafe {
            *(data as *mut bool) = true;
            true
        }, // GET_CAN_DUPE
        9 | 31 => with(|s| unsafe {
            *(data as *mut *const c_char) = s.system_dir.as_ptr();
            true
        }), // system, save dir
        10 => {
            let fmt = unsafe { *(data as *const u32) };
            if std::env::var_os("REFHARNESS_TRACE").is_some() {
                eprintln!("set pixel format {fmt}");
            }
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
            let key = unsafe { CStr::from_ptr((*var)[0]) }
                .to_string_lossy()
                .into_owned();
            if std::env::var_os("REFHARNESS_TRACE").is_some() {
                eprintln!("get variable {key}");
            }
            with(|s| match s.options.get(&key) {
                Some(v) => unsafe {
                    (*var)[1] = v.as_ptr();
                    true
                },
                None => false,
            })
        }
        17 => unsafe {
            *(data as *mut bool) = false;
            true
        }, // GET_VARIABLE_UPDATE
        52 => unsafe {
            *(data as *mut u32) = 0;
            true
        }, // GET_CORE_OPTIONS_VERSION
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

pub struct Options {
    pub core: String,
    pub rom: String,
    pub frames: u64,
    pub system_dir: String,
    pub script: InputScript,
    pub options: Vec<(String, String)>,
    /// Frames after which the picture and the system RAM are kept (1-based), or all of them with `keep_all`.
    pub keep: Vec<u64>,
    pub keep_all: bool,
    pub probe: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub n: u64,
    pub video: String,
    pub width: usize,
    pub height: usize,
    pub audio: String,
    pub samples: usize,
    pub probe: Option<String>,
    pub rgb: Option<Vec<u8>>,
    pub audio_pcm: Option<Vec<i16>>,
    pub ram: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct RunResult {
    pub library_sha256: String,
    pub core_name: String,
    pub core_version: String,
    pub rom_sha256: String,
    pub av: String,
    pub frames: Vec<Frame>,
    pub vram: Option<Vec<u8>>,
    pub save_ram: Option<Vec<u8>>,
    pub sample_rate: f64,
    pub fps: f64,
}

static RUN_LOCK: Mutex<()> = Mutex::new(());

/// Loads the core, runs the game for `frames` frames and returns what each produced.
pub fn run(o: &Options) -> Result<RunResult, String> {
    let _guard = RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut options = HashMap::new();
    for (k, v) in &o.options {
        options.insert(
            k.clone(),
            CString::new(v.as_str()).map_err(|e| e.to_string())?,
        );
    }
    *STATE.lock().unwrap() = Some(State {
        system_dir: CString::new(o.system_dir.as_str()).map_err(|e| e.to_string())?,
        options,
        format: PixelFormat::Xrgb1555,
        mask: 0,
        last_video: None,
        frame_audio: Vec::new(),
    });
    let mut res = RunResult::default();
    let core_bytes = std::fs::read(&o.core).map_err(|e| format!("core: {e}"))?;
    res.library_sha256 = hex(&Sha256::digest(&core_bytes));
    let lib =
        unsafe { libloading::Library::new(&o.core) }.map_err(|e| format!("load core: {e}"))?;
    macro_rules! sym {
        ($name:literal, $ty:ty) => {
            *unsafe { lib.get::<$ty>($name) }.map_err(|e| format!("symbol: {e}"))?
        };
    }
    let api_version = sym!(b"retro_api_version\0", unsafe extern "C" fn() -> u32);
    let get_system_info = sym!(
        b"retro_get_system_info\0",
        unsafe extern "C" fn(*mut SystemInfo)
    );
    let get_av_info = sym!(
        b"retro_get_system_av_info\0",
        unsafe extern "C" fn(*mut AvInfo)
    );
    let set_env = sym!(
        b"retro_set_environment\0",
        unsafe extern "C" fn(extern "C" fn(u32, *mut c_void) -> bool)
    );
    let set_video = sym!(
        b"retro_set_video_refresh\0",
        unsafe extern "C" fn(extern "C" fn(*const c_void, u32, u32, usize))
    );
    let set_sample = sym!(
        b"retro_set_audio_sample\0",
        unsafe extern "C" fn(extern "C" fn(i16, i16))
    );
    let set_batch = sym!(
        b"retro_set_audio_sample_batch\0",
        unsafe extern "C" fn(extern "C" fn(*const i16, usize) -> usize)
    );
    let set_poll = sym!(
        b"retro_set_input_poll\0",
        unsafe extern "C" fn(extern "C" fn())
    );
    let set_state = sym!(
        b"retro_set_input_state\0",
        unsafe extern "C" fn(extern "C" fn(u32, u32, u32, u32) -> i16)
    );
    let init = sym!(b"retro_init\0", unsafe extern "C" fn());
    let load_game = sym!(
        b"retro_load_game\0",
        unsafe extern "C" fn(*const GameInfo) -> bool
    );
    let run_frame = sym!(b"retro_run\0", unsafe extern "C" fn());
    let get_mem = sym!(
        b"retro_get_memory_data\0",
        unsafe extern "C" fn(u32) -> *mut c_void
    );
    let get_mem_size = sym!(
        b"retro_get_memory_size\0",
        unsafe extern "C" fn(u32) -> usize
    );

    if unsafe { api_version() } != 1 {
        return Err("core speaks another libretro API version".into());
    }
    let mut si: SystemInfo = unsafe { std::mem::zeroed() };
    unsafe { get_system_info(&mut si) };
    res.core_name = unsafe { CStr::from_ptr(si.library_name) }
        .to_string_lossy()
        .into_owned();
    res.core_version = unsafe { CStr::from_ptr(si.library_version) }
        .to_string_lossy()
        .into_owned();
    let rom = std::fs::read(&o.rom).map_err(|e| format!("rom: {e}"))?;
    res.rom_sha256 = hex(&Sha256::digest(&rom));
    unsafe {
        set_env(environment);
        init(); // Mesen crashes if the callbacks below are set before retro_init
        set_video(video);
        set_sample(audio_sample);
        set_batch(audio_batch);
        set_poll(input_poll);
        set_state(input_state);
    }
    let cpath = CString::new(o.rom.as_str()).map_err(|e| e.to_string())?;
    let game = GameInfo {
        path: cpath.as_ptr(),
        data: if si.need_fullpath {
            std::ptr::null()
        } else {
            rom.as_ptr() as *const c_void
        },
        size: rom.len(),
        meta: std::ptr::null(),
    };
    if !unsafe { load_game(&game) } {
        return Err("core refused the game".into());
    }
    let mut av = AvInfo::default();
    unsafe { get_av_info(&mut av) };
    res.fps = av.timing.fps;
    res.sample_rate = av.timing.sample_rate;
    res.av = format!(
        "{}x{} fps {:.4} rate {:.1}",
        av.geometry.base_width, av.geometry.base_height, av.timing.fps, av.timing.sample_rate
    );

    let mem = |kind: u32| -> Option<Vec<u8>> {
        let (p, n) = unsafe { (get_mem(kind), get_mem_size(kind)) };
        (!p.is_null() && n != 0)
            .then(|| unsafe { std::slice::from_raw_parts(p as *const u8, n) }.to_vec())
    };
    for frame in 1..=o.frames {
        with(|s| {
            s.mask = o.script.mask_at(frame);
            s.frame_audio.clear();
        });
        unsafe { run_frame() };
        let keep = o.keep_all || o.keep.contains(&frame);
        let f = with(|s| {
            let (rgb, w, h) = s.last_video.clone().unwrap_or_default();
            let probe = o
                .probe
                .and_then(|(x, y)| rgb.get((y * w + x) * 3..(y * w + x) * 3 + 3).map(hex));
            Frame {
                n: frame,
                video: video_hash(&rgb, w, h),
                width: w,
                height: h,
                audio: audio_hash(&s.frame_audio),
                samples: s.frame_audio.len(),
                probe,
                rgb: keep.then_some(rgb),
                audio_pcm: keep.then(|| s.frame_audio.clone()),
                ram: None,
            }
        });
        let mut f = f;
        if keep {
            f.ram = mem(2);
        }
        res.frames.push(f);
    }
    res.vram = mem(3);
    res.save_ram = mem(0);
    // The core stays loaded until the process ends: unloading a core is not something every one survives.
    std::mem::forget(lib);
    Ok(res)
}
