//! Every machine of `rcd` as one libretro core: `retroclawd_libretro`.
//!
//! The functions here are the ones `libretro.h` asks for. The frontend calls them from one thread, one at a time; the core
//! is behind a lock all the same, and a call that finds it taken (the frontend calling back from inside one of its own
//! functions) does nothing. No panic leaves a function.

mod content;
mod ffi;
mod frontend;
mod input;
mod options;
mod session;

use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Mutex, OnceLock, TryLockError};

use crate::ffi::env;
use crate::session::{Request, Session};

/// In front of a save state, whose size differs from one moment to the next while the frontend wants one size.
const STATE_MAGIC: &[u8; 4] = b"RCLR";
const STATE_HEADER: usize = 12;
/// The largest floppy of these machines (an X68000's).
const WRITTEN_DISK: usize = 1280 * 1024;
const MAX_PORTS: usize = 8;

struct Core {
    session: Option<Session>,
    /// What is plugged into each port.
    ports: [c_uint; MAX_PORTS],
    /// Decided when a game starts; the frontend allows no larger one later.
    state_size: usize,
    av: Option<ffi::SystemAvInfo>,
    /// For how many frames the machine has run at another rate than the frontend was told.
    other_rate: u32,
    can_dupe: bool,
    /// The crash was reported.
    crashed: bool,
    /// The disk to start with, as the frontend remembers it.
    first_image: Option<(usize, String)>,
}

static CORE: Mutex<Core> = Mutex::new(Core {
    session: None,
    ports: [ffi::DEVICE_JOYPAD; MAX_PORTS],
    state_size: 0,
    av: None,
    other_rate: 0,
    can_dupe: false,
    crashed: false,
    first_image: None,
});

/// Runs `f`; a panic in it is logged and answered with `or`.
fn guard<T>(or: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("unknown");
        let _ = catch_unwind(|| frontend::log(ffi::LOG_ERROR, &format!("internal error: {text}")));
        or
    })
}

/// Runs `f` on the core, guarded.
fn with_core<T>(or: T, f: impl FnOnce(&mut Core) -> T) -> T {
    let mut core = match CORE.try_lock() {
        Ok(core) => core,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return or,
    };
    guard(or, || f(&mut core))
}

/// The same for a running game.
fn with_session<T>(or: T, f: impl FnOnce(&mut Session) -> Option<T>) -> T {
    with_core(None, |core| core.session.as_mut().and_then(f)).unwrap_or(or)
}

impl Core {
    fn load(&mut self, path: Option<&str>) -> Result<(), String> {
        self.unload();
        let mut format = ffi::PIXEL_FORMAT_XRGB8888;
        if !frontend::environment(env::SET_PIXEL_FORMAT, &mut format) {
            return Err("the frontend has no 32-bit colour".into());
        }
        self.can_dupe = {
            let mut can = false;
            frontend::environment(env::GET_CAN_DUPE, &mut can) && can
        };
        let request = Request::new(path)?;
        options::show_for(Some(&request.machine));
        let mut session = Session::start(request)?;
        frontend::log(
            ffi::LOG_INFO,
            &format!("{} started", session.request.machine),
        );
        if let Some((index, path)) = self.first_image.take()
            && session.request.images.get(index) == Some(&path)
            && index != 0
        {
            session.set_ejected(true)?;
            session.set_image(index)?;
            session.set_ejected(false)?;
        }
        self.state_size = state_room(session.save_state().len());
        self.av = Some(session.look_ahead());
        self.other_rate = 0;
        self.session = Some(session);
        self.crashed = false;
        Ok(())
    }

    fn unload(&mut self) {
        // dropping the machine writes its battery memory and changed disks
        self.session = None;
        self.av = None;
        self.state_size = 0;
        host::inputs::forget();
        host::inputs::cleanup();
    }

    fn reset(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.restarts_by_power() && !self.crashed {
            session.reset();
            return;
        }
        let request = session.request.clone();
        let (image, size) = (session.image_index(), session.size);
        self.session = None; // first, so that the new one finds the saved files
        let started = Session::start(request).and_then(|mut session| {
            if image != 0 {
                session.set_ejected(true)?;
                session.set_image(image)?;
                session.set_ejected(false)?;
            }
            session.size = size;
            Ok(session)
        });
        match started {
            Ok(session) => {
                self.session = Some(session);
                self.crashed = false;
            }
            Err(e) => frontend::say(ffi::LOG_ERROR, &e),
        }
    }

    fn run(&mut self) {
        frontend::poll();
        let Some(session) = &mut self.session else {
            return;
        };
        if !self.crashed
            && let Err(e) = session.run_frame(&self.ports)
        {
            self.crashed = true;
            frontend::say(ffi::LOG_ERROR, &format!("The machine stopped: {e}"));
        }
        if self.crashed {
            let (width, height) = session.size.unwrap_or((320, 240));
            if self.can_dupe {
                frontend::video_again(width, height);
            } else {
                frontend::video(&vec![0; (width * height) as usize], width, height);
            }
            return;
        }
        self.announce_timing();
        let Some(session) = &mut self.session else {
            return;
        };
        let size = session.picture().map(|(_, w, h)| (w, h));
        if let Some((width, height)) = size
            && let Some(av) = &mut self.av
        {
            let geometry = session.geometry(width, height);
            if geometry != av.geometry {
                let grows = geometry.max_width > av.geometry.max_width
                    || geometry.max_height > av.geometry.max_height;
                av.geometry = geometry;
                if grows {
                    frontend::environment(env::SET_SYSTEM_AV_INFO, av);
                } else {
                    frontend::environment(env::SET_GEOMETRY, &mut av.geometry);
                }
            }
            session.size = size;
        }
        match size {
            Some((width, height)) => frontend::video(session.pixels(), width, height),
            None => {
                let (width, height) = session.size.unwrap_or((320, 240));
                frontend::video(&vec![0; (width * height) as usize], width, height);
            }
        }
        frontend::audio(session.samples());
    }

    /// Tells the frontend about a new frame or sample rate. It may restart its sound and picture for it, so a difference
    /// nobody hears (one scan line more or less) is not worth it, nor a single odd frame: the frontend stretches the sound.
    fn announce_timing(&mut self) {
        let (Some(session), Some(av)) = (&self.session, &mut self.av) else {
            return;
        };
        let now = session.timing();
        let same = (now.fps / av.timing.fps - 1.0).abs() < 0.01
            && now.sample_rate == av.timing.sample_rate;
        self.other_rate = if same { 0 } else { self.other_rate + 1 };
        if self.other_rate > 20 {
            self.other_rate = 0;
            av.timing = now;
            frontend::environment(env::SET_SYSTEM_AV_INFO, av);
        }
    }
}

/// The buffer a state of `length` bytes gets, taken before the machine runs. Several machines write numbers in as few bytes as
/// they need, so memory that is still empty then takes up to three times the room later; a disk the machine has written to is
/// in the state too.
fn state_room(length: usize) -> usize {
    if length == 0 {
        return 0;
    }
    (STATE_HEADER + length * 3 + 512 * 1024 + 2 * WRITTEN_DISK).next_multiple_of(4096)
}

/// Puts `state` in `buffer` behind its header; `false` when it does not fit.
fn pack_state(state: &[u8], buffer: &mut [u8]) -> bool {
    if state.is_empty() || buffer.len() < STATE_HEADER + state.len() {
        return false;
    }
    let (header, rest) = buffer.split_at_mut(STATE_HEADER);
    header[..4].copy_from_slice(STATE_MAGIC);
    header[4..].copy_from_slice(&(state.len() as u64).to_le_bytes());
    let (body, tail) = rest.split_at_mut(state.len());
    body.copy_from_slice(state);
    tail.fill(0);
    true
}

fn unpack_state(buffer: &[u8]) -> Option<&[u8]> {
    let length = buffer.strip_prefix(STATE_MAGIC)?.get(..8)?;
    let length = usize::try_from(u64::from_le_bytes(length.try_into().ok()?)).ok()?;
    buffer.get(STATE_HEADER..)?.get(..length)
}

fn extensions() -> String {
    let machines: Vec<&str> = options::profiles()
        .iter()
        .map(|p| p.machine_id.as_str())
        .collect();
    content::extensions(&machines).join("|")
}

/// # Safety
/// `text` is null or a C string.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .ok()
        .filter(|t| !t.is_empty())
}

// ------------------------------------------------------------ the functions of libretro.h

/// # Safety
/// `callback` is the frontend's environment function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_set_environment(callback: Option<ffi::EnvironmentFn>) {
    frontend::set(|c| c.environment = callback);
    guard((), || {
        frontend::environment(env::SET_SUPPORT_NO_GAME, &mut true);
        options::declare();
        options::show_for(None);

        let pad = ffi::ControllerDescription {
            desc: c"RetroPad".as_ptr(),
            id: ffi::DEVICE_JOYPAD,
        };
        let nothing = ffi::ControllerDescription {
            desc: c"None".as_ptr(),
            id: ffi::DEVICE_NONE,
        };
        // the frontend keeps the pointers
        let types: &'static [ffi::ControllerDescription; 2] = Box::leak(Box::new([pad, nothing]));
        let mut ports: Vec<ffi::ControllerInfo> = (0..4)
            .map(|_| ffi::ControllerInfo {
                types: types.as_ptr(),
                num_types: 2,
            })
            .collect();
        ports.push(ffi::ControllerInfo {
            types: ptr::null(),
            num_types: 0,
        });
        frontend::environment_list(env::SET_CONTROLLER_INFO, ports.leak());

        let mut keyboard = ffi::KeyboardCallback {
            callback: Some(keyboard_event),
        };
        frontend::environment(env::SET_KEYBOARD_CALLBACK, &mut keyboard);

        let mut disks = ffi::DiskControlExt {
            set_eject_state,
            get_eject_state,
            get_image_index,
            set_image_index,
            get_num_images,
            replace_image_index,
            add_image_index,
            set_initial_image,
            get_image_path,
            get_image_label,
        };
        let mut version: c_uint = 0;
        let extended = frontend::environment(env::GET_DISK_CONTROL_INTERFACE_VERSION, &mut version)
            && version >= 1;
        let command = if extended {
            env::SET_DISK_CONTROL_EXT_INTERFACE
        } else {
            env::SET_DISK_CONTROL_INTERFACE
        };
        frontend::environment(command, &mut disks);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_video_refresh(callback: Option<ffi::VideoFn>) {
    frontend::set(|c| c.video = callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample(callback: Option<ffi::AudioSampleFn>) {
    frontend::set(|c| c.audio = callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample_batch(callback: Option<ffi::AudioBatchFn>) {
    frontend::set(|c| c.audio_batch = callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_poll(callback: Option<ffi::InputPollFn>) {
    frontend::set(|c| c.poll = callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_state(callback: Option<ffi::InputStateFn>) {
    frontend::set(|c| c.state = callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_init() {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_deinit() {
    with_core((), Core::unload);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_api_version() -> c_uint {
    ffi::API_VERSION
}

/// # Safety
/// `info` points to a `retro_system_info`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_info(info: *mut ffi::SystemInfo) {
    static TEXTS: OnceLock<(CString, CString)> = OnceLock::new();
    let (version, extensions) = TEXTS.get_or_init(|| {
        let version = format!("{} {}", env!("CARGO_PKG_VERSION"), env!("RC_GIT_COMMIT"));
        (
            frontend::cstring(&version),
            frontend::cstring(&guard(String::new(), extensions)),
        )
    });
    if info.is_null() {
        return;
    }
    // SAFETY: the caller's promise; the texts are never freed.
    unsafe {
        info.write(ffi::SystemInfo {
            library_name: c"retroclawd".as_ptr(),
            library_version: version.as_ptr(),
            valid_extensions: extensions.as_ptr(),
            need_fullpath: true,
            block_extract: true,
        });
    }
}

/// # Safety
/// `info` points to a `retro_system_av_info`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut ffi::SystemAvInfo) {
    let av = with_core(None, |core| core.av);
    if let (Some(av), false) = (av, info.is_null()) {
        // SAFETY: the caller's promise.
        unsafe { info.write(av) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_controller_port_device(port: c_uint, device: c_uint) {
    with_core((), |core| {
        if let Some(slot) = core.ports.get_mut(port as usize) {
            *slot = device;
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_reset() {
    with_core((), Core::reset);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_run() {
    with_core((), Core::run);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_serialize_size() -> usize {
    with_core(0, |core| core.state_size)
}

/// # Safety
/// `data` points to `size` bytes that may be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
    if data.is_null() {
        return false;
    }
    with_session(false, |session| {
        // SAFETY: the caller's promise.
        let buffer = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), size) };
        let state = session.save_state();
        let fits = pack_state(&state, buffer);
        if !fits {
            frontend::log(
                ffi::LOG_ERROR,
                &format!("a state of {} bytes does not fit in {size}", state.len()),
            );
        }
        Some(fits)
    })
}

/// # Safety
/// `data` points to `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_unserialize(data: *const c_void, size: usize) -> bool {
    if data.is_null() {
        return false;
    }
    with_session(false, |session| {
        // SAFETY: the caller's promise.
        let buffer = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
        let loaded = unpack_state(buffer)
            .ok_or_else(|| "not a state of this core".to_string())
            .and_then(|state| session.load_state(state));
        if let Err(e) = &loaded {
            frontend::say(ffi::LOG_ERROR, &format!("State not loaded: {e}"));
        }
        Some(loaded.is_ok())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_cheat_reset() {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_cheat_set(_index: c_uint, _enabled: bool, _code: *const c_char) {}

/// # Safety
/// `game` is null or points to a `retro_game_info` whose path is null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_load_game(game: *const ffi::GameInfo) -> bool {
    // SAFETY: the caller's promise.
    let path = match unsafe { game.as_ref() } {
        None => None,
        Some(game) => match unsafe { text(game.path) } {
            Some(path) => Some(path),
            None => {
                frontend::say(ffi::LOG_ERROR, "The frontend gave no path for the game");
                return false;
            }
        },
    };
    with_core(false, |core| match core.load(path) {
        Ok(()) => true,
        Err(e) => {
            core.unload();
            frontend::say(ffi::LOG_ERROR, &e);
            false
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_load_game_special(
    _kind: c_uint,
    _games: *const ffi::GameInfo,
    _count: usize,
) -> bool {
    false
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_unload_game() {
    with_core((), Core::unload);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_region() -> c_uint {
    with_core(ffi::REGION_NTSC, |core| match core.av {
        Some(av) if av.timing.fps < 55.0 => ffi::REGION_PAL,
        _ => ffi::REGION_NTSC,
    })
}

/// The machines write their battery memory themselves, so there is no memory for the frontend to save.
#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_data(_id: c_uint) -> *mut c_void {
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_size(_id: c_uint) -> usize {
    0
}

// ------------------------------------------------------------ the callbacks we give the frontend

unsafe extern "C" fn keyboard_event(down: bool, keycode: c_uint, _character: u32, _modifiers: u16) {
    with_session((), |session| {
        session.input.key(keycode, down);
        Some(())
    });
}

/// Tells the player why the disk was not changed.
fn reported(result: Result<(), String>) -> Option<bool> {
    if let Err(e) = &result {
        frontend::say(ffi::LOG_ERROR, &format!("Disk not changed: {e}"));
    }
    Some(result.is_ok())
}

unsafe extern "C" fn set_eject_state(ejected: bool) -> bool {
    with_session(false, |s| reported(s.set_ejected(ejected)))
}

unsafe extern "C" fn get_eject_state() -> bool {
    with_session(false, |s| Some(s.is_ejected()))
}

unsafe extern "C" fn get_image_index() -> c_uint {
    with_session(0, |s| Some(s.image_index() as c_uint))
}

unsafe extern "C" fn set_image_index(index: c_uint) -> bool {
    with_session(false, |s| reported(s.set_image(index as usize)))
}

unsafe extern "C" fn get_num_images() -> c_uint {
    with_session(0, |s| Some(s.request.images.len() as c_uint))
}

unsafe extern "C" fn replace_image_index(index: c_uint, info: *const ffi::GameInfo) -> bool {
    // SAFETY: null or the frontend's structure, valid during the call.
    let path = unsafe { info.as_ref() }.and_then(|info| unsafe { text(info.path) });
    with_session(false, |s| {
        Some(s.replace_image(index as usize, path.map(str::to_string)))
    })
}

unsafe extern "C" fn add_image_index() -> bool {
    with_session(false, |s| {
        s.add_image();
        Some(true)
    })
}

unsafe extern "C" fn set_initial_image(index: c_uint, path: *const c_char) -> bool {
    // SAFETY: null or the frontend's string, valid during the call.
    let Some(path) = (unsafe { text(path) }) else {
        return false;
    };
    with_core(false, |core| {
        core.first_image = Some((index as usize, path.to_string()));
        true
    })
}

/// Writes `value` to the frontend's buffer of `length` bytes.
fn give(value: &str, buffer: *mut c_char, length: usize) -> bool {
    let value = frontend::cstring(value);
    let bytes = value.as_bytes_with_nul();
    if buffer.is_null() || bytes.len() > length {
        return false;
    }
    // SAFETY: the buffer has room for `length` bytes, and these are no more.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr().cast(), buffer, bytes.len()) };
    true
}

unsafe extern "C" fn get_image_path(index: c_uint, buffer: *mut c_char, length: usize) -> bool {
    with_session(false, |s| {
        let path = s.request.images.get(index as usize)?;
        Some(!path.is_empty() && give(path, buffer, length))
    })
}

unsafe extern "C" fn get_image_label(index: c_uint, buffer: *mut c_char, length: usize) -> bool {
    with_session(false, |s| {
        let path = s.request.images.get(index as usize)?;
        Some(!path.is_empty() && give(&session::file_name(path), buffer, length))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_survives_the_fixed_size_buffer() {
        let state = vec![7u8; 1000];
        let mut buffer = vec![0xFF; state_room(state.len())];
        assert!(pack_state(&state, &mut buffer));
        assert_eq!(unpack_state(&buffer), Some(&state[..]));
        // one that has grown past the buffer is refused, not cut
        assert!(!pack_state(&vec![1; buffer.len()], &mut buffer));
        assert_eq!(unpack_state(b"RCLR\xff\xff\xff\xff\xff\xff\xff\xff"), None);
        assert_eq!(unpack_state(b"RCL"), None);
        assert_eq!(unpack_state(b"junk junk junk junk"), None);
    }

    /// The checked-in `.info` file (what a frontend shows before it loads the core) says what the core says.
    /// `RC_WRITE_INFO=1 cargo test -p retroclawd-libretro info_file` writes it anew.
    #[test]
    #[cfg(feature = "all-machines")]
    fn the_info_file_lists_every_file_type() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/retroclawd_libretro.info");
        let text = std::fs::read_to_string(path).unwrap();
        let line = format!("supported_extensions = \"{}\"", extensions());
        let old = text
            .lines()
            .find(|l| l.starts_with("supported_extensions"))
            .unwrap();
        if std::env::var_os("RC_WRITE_INFO").is_some() {
            std::fs::write(path, text.replace(old, &line)).unwrap();
            return;
        }
        assert_eq!(old, line, "see this test's comment");
    }
}
