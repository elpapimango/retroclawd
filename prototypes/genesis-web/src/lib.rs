//! PROTOTYPE, throwaway: can the Genesis core run a game at full speed in a browser? Plain exports, no bindgen.

use std::cell::RefCell;

use genesis::{BUTTONS, Config, Genesis, Region, frame_clocks};
use machine::Machine;

#[derive(Default)]
struct Player {
    genesis: Option<Genesis>,
    input: Vec<u8>,
    video: Vec<u8>,
    size: (u32, u32),
    audio: Vec<f32>,
    /// Master clocks run beyond the frames asked for.
    over: u64,
    state: Vec<u8>,
}

thread_local!(static PLAYER: RefCell<Player> = RefCell::default());

fn with<T>(f: impl FnOnce(&mut Player) -> T) -> T {
    PLAYER.with_borrow_mut(f)
}

/// Room for `len` ROM bytes; the page writes them there, then calls `load`.
#[unsafe(no_mangle)]
pub extern "C" fn rom_buffer(len: usize) -> *mut u8 {
    with(|p| {
        p.input = vec![0; len];
        p.input.as_mut_ptr()
    })
}

/// Starts the cartridge in the buffer. Returns the frame rate in mHz, or 0 if it is not a cartridge.
#[unsafe(no_mangle)]
pub extern "C" fn load(force_ntsc: u32) -> u32 {
    with(|p| {
        let Ok(cart) = md_cart::Cartridge::parse(&p.input) else {
            return 0;
        };
        let region = if force_ntsc != 0 {
            Region::Usa
        } else {
            Region::from_header(cart.header.regions)
        };
        let Ok(genesis) = Genesis::new(Config::new(cart.rom, region)) else {
            return 0;
        };
        let rate = genesis.frame_rate();
        p.genesis = Some(genesis);
        (u64::from(rate.num) * 1000 / u64::from(rate.den)) as u32
    })
}

// Saves. The page hands bytes in through `rom_buffer`, as it does the cartridge.

/// The cartridge's battery memory; empty if it has none.
fn battery(p: &Player) -> &[u8] {
    match p.genesis.as_ref().and_then(|g| g.sram()) {
        Some((data, true)) => data,
        _ => &[],
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sram_ptr() -> *const u8 {
    with(|p| battery(p).as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn sram_len() -> usize {
    with(|p| battery(p).len())
}

/// 1 once after the game has changed its battery memory.
#[unsafe(no_mangle)]
pub extern "C" fn take_sram_dirty() -> u32 {
    with(|p| match p.genesis.as_mut() {
        Some(g) if g.sram_dirty() => {
            g.mark_sram_saved();
            1
        }
        _ => 0,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn restore_sram() {
    with(|p| {
        if let Some(g) = p.genesis.as_mut() {
            g.load_sram(&p.input);
        }
    })
}

/// Takes a save state and returns its length; the bytes are at `state_ptr`.
#[unsafe(no_mangle)]
pub extern "C" fn save_state() -> usize {
    with(|p| {
        p.state = p.genesis.as_ref().map_or_else(Vec::new, |g| g.save_state());
        p.state.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn state_ptr() -> *const u8 {
    with(|p| p.state.as_ptr())
}

/// Loads the state in the buffer; 0 if the core refuses it (the machine is then unchanged).
#[unsafe(no_mangle)]
pub extern "C" fn restore_state() -> u32 {
    with(|p| {
        let Some(g) = p.genesis.as_mut() else { return 0 };
        u32::from(g.load_state(&p.input).is_ok())
    })
}

/// Runs one video frame; `draw` = 0 skips the picture (catching up).
#[unsafe(no_mangle)]
pub extern "C" fn frame(draw: u32) {
    with(|p| {
        let Some(g) = p.genesis.as_mut() else { return };
        // Not `Machine::run`: it sleeps to pace itself, which a browser cannot. The page does the pacing.
        let budget = frame_clocks(g.region());
        while p.over < budget {
            p.over += u64::from(g.step());
        }
        p.over -= budget;
        p.audio = g.drain_audio();
        if draw != 0
            && let Some((w, h, rgb)) = g.render_frame()
        {
            p.size = (w, h);
            p.video.clear();
            for c in rgb.chunks_exact(3) {
                p.video.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn video_ptr() -> *const u8 {
    with(|p| p.video.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn video_width() -> u32 {
    with(|p| p.size.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn video_height() -> u32 {
    with(|p| p.size.1)
}

/// Interleaved stereo of the last frame.
#[unsafe(no_mangle)]
pub extern "C" fn audio_ptr() -> *const f32 {
    with(|p| p.audio.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn audio_len() -> usize {
    with(|p| p.audio.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn audio_rate() -> u32 {
    with(|p| p.genesis.as_ref().map_or(0, |g| g.audio_format().sample_rate))
}

/// `button` indexes `genesis::BUTTONS`; the page looks the names up with `button_index`.
#[unsafe(no_mangle)]
pub extern "C" fn set_button(button: usize, pressed: u32) {
    with(|p| {
        if let (Some(g), Some((name, _))) = (p.genesis.as_mut(), BUTTONS.get(button)) {
            let _ = g.set_pad_button(0, name, pressed != 0);
        }
    })
}

/// The index of a button by the first four bytes of its lower-case name, packed little-endian.
#[unsafe(no_mangle)]
pub extern "C" fn button_index(packed: u32) -> i32 {
    let want = packed.to_le_bytes();
    BUTTONS
        .iter()
        .position(|(n, _)| {
            let mut have = [0u8; 4];
            for (d, b) in have.iter_mut().zip(n.bytes()) {
                *d = b.to_ascii_lowercase();
            }
            have == want
        })
        .map_or(-1, |i| i as i32)
}
