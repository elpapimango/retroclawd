//! The callbacks the frontend gave us, as safe functions.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::RwLock;

use crate::ffi::{self, env};

#[derive(Clone, Copy)]
pub struct Callbacks {
    pub environment: Option<ffi::EnvironmentFn>,
    pub video: Option<ffi::VideoFn>,
    pub audio: Option<ffi::AudioSampleFn>,
    pub audio_batch: Option<ffi::AudioBatchFn>,
    pub poll: Option<ffi::InputPollFn>,
    pub state: Option<ffi::InputStateFn>,
}

static CALLBACKS: RwLock<Callbacks> = RwLock::new(Callbacks {
    environment: None,
    video: None,
    audio: None,
    audio_batch: None,
    poll: None,
    state: None,
});

pub fn set(change: impl FnOnce(&mut Callbacks)) {
    change(&mut CALLBACKS.write().unwrap_or_else(|e| e.into_inner()));
}

fn callbacks() -> Callbacks {
    *CALLBACKS.read().unwrap_or_else(|e| e.into_inner())
}

/// Calls the environment with a pointer to `data`, whose type must be the one libretro.h gives for `cmd`.
pub fn environment<T>(cmd: c_uint, data: &mut T) -> bool {
    match callbacks().environment {
        // SAFETY: the frontend's function; `data` is a live value of the type the command wants (the caller's part).
        Some(call) => unsafe { call(cmd, ptr::from_mut(data).cast::<c_void>()) },
        None => false,
    }
}

/// The same for a command that wants the first element of an array (which ends with an empty one).
pub fn environment_list<T>(cmd: c_uint, list: &mut [T]) -> bool {
    match callbacks().environment {
        // SAFETY: as in `environment`; the pointer covers the whole list.
        Some(call) => unsafe { call(cmd, list.as_mut_ptr().cast::<c_void>()) },
        None => false,
    }
}

/// A C string without the NULs the text may hold.
pub fn cstring(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

fn directory(cmd: c_uint) -> Option<PathBuf> {
    let mut path: *const c_char = ptr::null();
    if !environment(cmd, &mut path) || path.is_null() {
        return None;
    }
    // SAFETY: a string of the frontend's, valid during this call.
    let text = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    (!text.is_empty()).then(|| PathBuf::from(text.as_ref()))
}

pub fn system_dir() -> Option<PathBuf> {
    directory(env::GET_SYSTEM_DIRECTORY)
}

pub fn save_dir() -> Option<PathBuf> {
    directory(env::GET_SAVE_DIRECTORY)
}

/// The value the player chose for a core option.
pub fn variable(key: &str) -> Option<String> {
    let key = cstring(key);
    let mut var = ffi::Variable {
        key: key.as_ptr(),
        value: ptr::null(),
    };
    if !environment(env::GET_VARIABLE, &mut var) || var.value.is_null() {
        return None;
    }
    // SAFETY: a string of the frontend's, valid until the next call.
    Some(
        unsafe { CStr::from_ptr(var.value) }
            .to_string_lossy()
            .into_owned(),
    )
}

pub fn log(level: c_int, text: &str) {
    let mut callback = ffi::LogCallback { log: None };
    let line = cstring(&format!("[retroclawd] {text}\n"));
    match callback_log(&mut callback) {
        // SAFETY: printf with one string for the one `%s`.
        Some(log) => unsafe { log(level, c"%s".as_ptr(), line.as_ptr()) },
        None => eprint!("{}", line.to_string_lossy()),
    }
}

fn callback_log(callback: &mut ffi::LogCallback) -> Option<ffi::LogFn> {
    environment(env::GET_LOG_INTERFACE, callback)
        .then_some(callback.log)
        .flatten()
}

/// Shows `text` on the picture, and logs it.
pub fn say(level: c_int, text: &str) {
    log(level, text);
    let text = cstring(text);
    let mut version: c_uint = 0;
    if environment(env::GET_MESSAGE_INTERFACE_VERSION, &mut version) && version >= 1 {
        let mut message = ffi::MessageExt {
            msg: text.as_ptr(),
            duration: if level >= ffi::LOG_ERROR {
                10_000
            } else {
                4_000
            },
            priority: 3,
            level,
            target: 1, // the on-screen display: the log has it already
            kind: 0,
            progress: -1,
        };
        environment(env::SET_MESSAGE_EXT, &mut message);
    } else {
        let mut message = ffi::Message {
            msg: text.as_ptr(),
            frames: 360,
        };
        environment(env::SET_MESSAGE, &mut message);
    }
}

/// Shows one picture (0x00RRGGBB, no padding between lines).
pub fn video(pixels: &[u32], width: u32, height: u32) {
    assert!(pixels.len() >= width as usize * height as usize);
    if let Some(call) = callbacks().video {
        // SAFETY: `pixels` holds `height` lines of `width` pixels.
        unsafe { call(pixels.as_ptr().cast(), width, height, width as usize * 4) }
    }
}

/// Shows the last picture again.
pub fn video_again(width: u32, height: u32) {
    if let Some(call) = callbacks().video {
        // SAFETY: a null picture means "the same again" (the caller checked GET_CAN_DUPE).
        unsafe { call(ptr::null(), width, height, 0) }
    }
}

/// Plays interleaved stereo samples.
pub fn audio(samples: &[i16]) {
    let calls = callbacks();
    if let Some(call) = calls.audio_batch {
        let mut rest = samples;
        while rest.len() >= 2 {
            // SAFETY: `rest` holds that many stereo frames.
            let taken = unsafe { call(rest.as_ptr(), rest.len() / 2) };
            if taken == 0 {
                break;
            }
            rest = &rest[(taken * 2).min(rest.len())..];
        }
    } else if let Some(call) = calls.audio {
        for pair in samples.as_chunks::<2>().0 {
            // SAFETY: the frontend's function with two plain values.
            unsafe { call(pair[0], pair[1]) }
        }
    }
}

pub fn poll() {
    if let Some(call) = callbacks().poll {
        // SAFETY: the frontend's function without arguments.
        unsafe { call() }
    }
}

pub fn input(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    match callbacks().state {
        // SAFETY: the frontend's function with plain values.
        Some(call) => unsafe { call(port, device, index, id) },
        None => 0,
    }
}
