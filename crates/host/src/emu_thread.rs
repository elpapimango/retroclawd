use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::input::MouseButton;
use crate::speed::SpeedMeter;
use machine::Machine;

use crate::adapter_bridge::HostedMachine;
#[cfg(feature = "debug")]
use crate::debugger::{DebuggerCommandSender, DebuggerLink, DebuggerStateHandle};
#[cfg(feature = "debug")]
use crate::debuggers::format_debug_value;

/// Samples queued between the emu thread generating them and the audio
/// backend actually consuming them (see `gui::audio`'s `EmulatorAudioDecoder`,
/// which drains this on the audio backend's own thread). A plain
/// `Mutex<VecDeque>` rather than a lock-free ring buffer: contention here
/// is negligible (one push per emu-thread tick, one pop per output sample,
/// never held across any blocking work).
pub type AudioQueue = Arc<Mutex<VecDeque<f32>>>;

/// Upper bound on queued-but-unplayed samples: ~2 seconds of the machine's
/// own `machine::AudioFormat`, whole frames only -- if the audio backend
/// falls behind for any reason, `tick` drops the oldest frames rather than
/// growing this unboundedly; a couple of seconds of latency is already far
/// past the point of being useful to keep.
fn max_queued_audio_samples(format: machine::AudioFormat) -> usize {
    format.sample_rate as usize * 2 * usize::from(format.channels.max(1))
}

#[cfg(feature = "debug")]
/// How often `--show-overlay`'s memory/disk/tape panel data (a
/// `GetChipSnapshots` adapter round trip plus a small `read_memory` loop)
/// is refreshed from the outer tick loop -- deliberately not every tick
/// (50-60Hz): matches `gui::debug_overlay::DEBUG_OVERLAY_INTERVAL`'s own
/// "glanced at, not read live" refresh rate, so this never fetches data
/// the GUI side wouldn't even redraw yet.
const OVERLAY_DATA_INTERVAL: Duration = Duration::from_millis(500);

#[cfg(feature = "debug")]
/// Byte width of the `--show-overlay` memory panel's hex-dump window,
/// read starting at the current PC.
const MEMORY_HEX_WINDOW: u16 = 16;

/// The emu thread's latest rendered frame -- `gui::video::render_screen`
/// reads whatever's here at Bevy's own render pace, independent of how
/// often the emu thread actually produces a new one.
pub type FrameBuffer = Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>;

/// Snapshot of the machine's halted flag + registers, refreshed every emu
/// thread tick -- `gui::debug_overlay::update_debug_overlay` reads this
/// instead of the machine directly, since the machine only lives on the
/// emu thread now.
#[derive(Default)]
pub struct DebugSnapshot {
    /// What is running: the game, disk, tape or program, else the machine's name.
    pub title: String,
    /// How fast it runs, measured by the emulation thread.
    pub speed: crate::speed::Speed,
    pub halted: bool,
    /// The program counter, for what waits for the machine to reach a place (`--run`'s typing).
    pub pc: u64,
    /// Every register, for the overlay: `rcdd` only, empty in the players.
    pub registers: Vec<(&'static str, u64)>,
    /// Small fixed-size memory window at the current PC, for the
    /// `--show-overlay` memory panel's hex dump -- refreshed at
    /// `OVERLAY_DATA_INTERVAL`, independent of `halted`/`registers`'
    /// every-tick refresh rate (see `tick`'s own publish site, which
    /// mutates only those two fields so this one survives between the
    /// slower refreshes).
    pub memory_hex: Vec<u8>,
    pub memory_hex_addr: machine::Addr,
    /// Machine-agnostic memory/disk/tape overlay telemetry -- see
    /// `adapter_bridge::OverlayDebugSnapshot`'s own doc comment. Same
    /// slower-refresh-rate reasoning as `memory_hex`.
    pub overlay: crate::adapter_bridge::OverlayDebugSnapshot,
}

pub type DebugSnapshotHandle = Arc<Mutex<DebugSnapshot>>;

#[cfg(feature = "debug")]
fn register_value(registers: &[(&'static str, u64)], name: &str) -> Option<u64> {
    registers
        .iter()
        .find(|(reg_name, _)| *reg_name == name)
        .map(|(_, value)| *value)
}

#[cfg(feature = "debug")]
fn is_cpc_firmware_boot_pc(pc: u64) -> bool {
    let pc = pc as u16;
    // Heuristic "warm reboot" window for CPC firmware flow: low reset
    // vectors plus boot-window PCs repeatedly seen in captured traces.
    // Includes both `0x0C14`-style and `0xC14D`-style addresses.
    pc <= 0x01FF || (0x0C00..=0x0DFF).contains(&pc) || (0xC000..=0xC3FF).contains(&pc)
}

/// Cumulative count of audio-queue underruns (the audio backend asking for
/// a sample when the queue was empty) -- incremented from the audio
/// backend's own real-time thread in `gui::audio::EmulatorAudioDecoder`,
/// read back here once/second for debugger diagnostics (see `spawn`'s
/// thread loop). Diagnostic only: whether this is climbing or flat is
/// evidence for root-causing reported audio skipping, not something the
/// app itself reacts to.
pub type UnderrunCount = Arc<AtomicU64>;

/// Cumulative count of every sample the audio backend has requested
/// (successful pops and underruns both), incremented alongside
/// `UnderrunCount` from the same real-time callback thread. Diagnostic
/// only, same reasoning as `UnderrunCount` -- lets the 1Hz diagnostics log
/// show the backend's *actual* observed pull rate (`requested` delta per
/// second) directly, rather than assuming it matches the declared
/// `machine::AUDIO_SAMPLE_RATE`. A backend resampling our declared rate to
/// a different real output device rate would show up here as a rate other
/// than 44100/sec, which the underrun count alone can't distinguish from
/// a genuine production stall.
pub type RequestedCount = Arc<AtomicU64>;

/// How many whole ticks a key stays down before its release is applied.
///
/// The machine only looks at its keyboard matrix when its own scan runs (the C64 KERNAL in its 50/60 Hz
/// IRQ, the CPC firmware on its ticker), so a key that goes down and up inside one 20 ms tick is never
/// seen. Typing quickly does exactly that -- `1 pint helo` for `10 print "hello"` -- whenever the host
/// delivers a press and its release together (a slow GUI frame, or two keys overlapping). Two ticks
/// guarantee at least one full scan with the key down, with margin for a debounce.
const MIN_KEY_HOLD_TICKS: u64 = 2;

/// How many whole ticks a key stays up before it can be pressed again. The firmware tells a new press of a
/// key from the old one only by seeing it released: pressed again one tick after its release (`0000`), the CPC
/// firmware saw one long press and typed a single `0` -- measured by typing with exact frame timings, where
/// every gap of two or more ticks typed all four and every gap of one typed one.
const MIN_KEY_GAP_TICKS: u64 = 2;

/// The host's key events waiting for the machine, applied in order with two rules.
///
/// 1. A *release* waits until its key has been down for `MIN_KEY_HOLD_TICKS` ticks (see above); the
///    events behind it wait too, so order holds.
/// 2. A *press* of a key waits until that key has been up for `MIN_KEY_GAP_TICKS` ticks.
/// 3. A *press* that follows a *release* in the same tick waits for the next tick. The host sends
///    "release Shift, press the key" for a chord such as Shift+8 = `*`; applied together, the switch can
///    land in the middle of the machine's keyboard scan (the C64 KERNAL reads the matrix column by column
///    in its IRQ), which then sees the old Shift and the new key at once and decodes the key shifted --
///    39 of 870 switch offsets in `c64/tests/key_switch_race.rs`. One tick between the two leaves no scan
///    that can see both.
#[derive(Default)]
struct KeyQueue {
    pending: VecDeque<(String, bool)>,
    /// The tick each key still held down was pressed on.
    pressed_at: std::collections::HashMap<String, u64>,
    /// The tick each key was last released on.
    released_at: std::collections::HashMap<String, u64>,
    tick: u64,
}

impl KeyQueue {
    fn push(&mut self, event: (String, bool)) {
        self.pending.push_back(event);
    }

    /// The events to apply this tick, taken off the front of the queue.
    fn take(&mut self) -> Vec<(String, bool)> {
        self.tick += 1;
        let mut batch = Vec::new();
        let mut released = false;
        while let Some((key, pressed)) = self.pending.front() {
            if *pressed {
                if released
                    || self
                        .released_at
                        .get(key)
                        .is_some_and(|at| self.tick < at + MIN_KEY_GAP_TICKS)
                {
                    break;
                }
            } else if self
                .pressed_at
                .get(key)
                .is_some_and(|at| self.tick < at + MIN_KEY_HOLD_TICKS)
            {
                break;
            }
            let (key, pressed) = self.pending.pop_front().expect("front was just checked");
            if pressed {
                self.pressed_at.entry(key.clone()).or_insert(self.tick);
            } else {
                self.pressed_at.remove(&key);
                self.released_at.insert(key.clone(), self.tick);
                released = true;
            }
            batch.push((key, pressed));
        }
        batch
    }
}

/// One tick's worth of work: apply any queued input, step the machine for
/// one `frame_hz()` tick's full cycle budget, then publish audio/frame/debug
/// state for the Bevy side to pick up. Kept as a plain function (not inlined
/// into `spawn`'s loop, see Task 2) so it's testable directly, without a
/// real thread or real sleeping.
/// A single tick taking longer than this in wall-clock time eats visibly
/// into the ~20ms (at 50Hz) real-time budget the pacing loop expects --
/// worth an explicit diagnostics log line with a phase breakdown, since
/// reported audio skipping traced back to a queue that's genuinely running
/// dry (see `UnderrunCount`'s doc comment) rather than a steady drift.
const SLOW_TICK_THRESHOLD: Duration = Duration::from_millis(10);

/// Cycles one Frame spends: `clock_hz / frame_rate`, an integer division when the rate is whole
/// (so the existing machines keep their exact budget) and exact on the ratio otherwise.
fn cycle_budget(m: &dyn machine::Machine) -> u64 {
    budget_for(m.clock_hz(), m.frame_rate())
}

fn budget_for(clock_hz: u64, rate: machine::FrameRate) -> u64 {
    (clock_hz * u64::from(rate.den) / u64::from(rate.num).max(1)).max(1)
}

/// Advances `m` through exactly one `frame_hz()` tick: raises the frame
/// interrupt, then burns a full `clock_hz()/frame_hz()` cycle budget --
/// deliberately never breaking early on `m.halted()` (see the comment
/// below for the audio-underrun bug this fixes; the same reasoning applies
/// to a speculative run-ahead tick's timing, not just real audio). Shared
/// by the real tick and every speculative run-ahead tick in `tick` below,
/// so both advance identically -- a correctness/timing fix to one can't
/// silently diverge from the other.
///
/// `should_break` is called after every `m.step()` (with the machine in its
/// post-instruction state) and returning `true` stops the loop before the
/// tick's full cycle budget is spent -- generic hook used by callers that
/// need an early-stop condition. `|_| false` means "never stop early",
/// bit-identical to this function's own behavior before breakpoints existed
/// -- a monomorphized generic closure, not `&mut dyn FnMut`, so the compiler
/// inlines a trivial `|_| false` away entirely, same "zero cost when off"
/// precedent as `run_ahead_frames == 0`. The speculative run-ahead call
/// site always passes `|_| false`, unconditionally, so a speculative clone
/// can never trigger or be stopped by a real-machine breakpoint.
pub fn advance_one_frame(
    m: &mut HostedMachine,
    mut should_break: impl FnMut(&dyn Machine) -> bool,
) -> u64 {
    // Once per tick, matching real hardware's frame interrupt (see
    // `Machine::request_interrupt`'s doc comment). Only sets a pending
    // flag -- doesn't clear `halted()` by itself, so the loop below must
    // call `step()` at least once even if `m.halted()` is currently true,
    // or a HALT-with-interrupts-enabled ROM loop would never get the
    // chance to wake back up.
    m.request_interrupt();

    let budget = frame_budget(m);
    let mut spent = 0u64;
    // Deliberately does NOT break early on `m.halted()` -- root cause of a
    // real, reported audio-skipping bug, found by reading `ZxSpectrum::
    // step`: its audio sample generation is driven purely by the cycle
    // count each `step()` call returns (see `audio_cycle_accumulator`'s
    // doc comment there), so a step loop that stops calling `step()` the
    // moment the CPU re-halts mid-tick silently stops producing audio for
    // the rest of that tick's real 20ms too, even though real hardware
    // keeps burning T-states (and therefore keeps needing new sample
    // output) the whole time it idles in HALT. A game whose main loop is
    // EI/HALT-per-frame (the common case -- most work happens in the
    // interrupt handler, which re-HALTs almost immediately after
    // returning) hit this on nearly every single tick, which is why the
    // underrun rate stayed essentially constant no matter what else got
    // fixed. `m.step()` while halted is cheap (a constant no-op instruction
    // step on current machine adapters), so always spending the full budget costs
    // nothing worth avoiding.
    loop {
        spent += m.step() as u64;
        if should_break(m) {
            break;
        }
        // a machine that says where its frames end ends the host's frame there
        if m.take_frame_end() || spent >= budget {
            break;
        }
    }
    #[cfg(feature = "debug")]
    m.end_log_frame();
    spent
}

/// The most a frame may spend: `cycle_budget`, or for a machine that says where its frames end (a register write can move
/// that end after the frame began) twice that, a safety limit only.
fn frame_budget(m: &HostedMachine) -> u64 {
    let budget = cycle_budget(m);
    if m.ends_frames() { budget * 2 } else { budget }
}
/// Debugger-enabled sibling to `advance_one_frame`: same frame interrupt +
/// full cycle-budget stepping, but checks debugger breakpoints after each
/// real instruction and pauses as soon as one matches.
#[cfg(feature = "debug")]
pub(crate) fn advance_one_frame_with_debugger(
    m: &mut HostedMachine,
    dbg: &mut DebuggerLink,
) -> u64 {
    dbg.begin_frame(m);

    let budget = frame_budget(m);
    let mut spent = 0u64;
    loop {
        dbg.before_running_step(m);
        let cycles = m.step() as u64;
        spent += cycles;
        dbg.record_cycles(cycles);
        if dbg.on_post_step_running(m) {
            break;
        }
        if m.take_frame_end() || spent >= budget {
            break;
        }
    }
    #[cfg(feature = "debug")]
    m.end_log_frame();
    spent
}

/// One mouse or analogue input event, queued from the GUI's own
/// mouse-handling system (`gui::input::mouse_input`) or pad system
/// (`gui::input::pad_input`, `Axis`) into the emu thread -- mirrors
/// `(KeyCode, bool)`'s "GUI reads real input, emu thread applies it" split,
/// just carrying the real mouse event shapes (relative motion, a button
/// edge, a scroll tick) and an analogue axis position instead of a key.
pub enum MouseEvent {
    /// Relative motion since the last event, already clamped to `i8`
    /// range -- see `mouse_input`'s own doc comment for why this is a
    /// relative delta, not an absolute position, and why Y isn't
    /// inverted (an unverified engineering choice, not a confirmed real
    /// Kempston-mouse-driver convention).
    Motion {
        dx: i8,
        dy: i8,
    },
    Button {
        button: MouseButton,
        pressed: bool,
    },
    /// One scroll-wheel tick, sign gives direction -- see `zx_spectrum::
    /// ZxSpectrum::scroll_mouse`'s own doc comment for why this
    /// accumulates rather than sets an absolute value.
    Scroll {
        delta: i8,
    },
    /// A machine analogue axis (`MachineProfile::axis_names`) moved to
    /// `value` -- see `gui::pads` for the value range and directions.
    Axis {
        axis: String,
        value: i16,
    },
}

/// A host-level action the GUI's hotkey system asks the emu thread to carry
/// out (see `gui::hotkeys`). Everything here touches the machine or the
/// files written for it, so it runs on the emu thread, between ticks.
#[derive(Debug, Clone)]
pub enum EmuCommand {
    /// `Machine::reset` (CPU only, RAM kept -- the RESET button).
    Reset,
    /// The cartridge's freeze button.
    Freeze,
    /// Hide or show layers of the picture (`HostedMachine::change_layers`); debug builds only.
    Layers(String),
    TogglePause,
    /// Save the current frame as a PNG under `screenshots/`.
    Screenshot,
    /// Start recording the picture and sound to `videos/` as an AVI, or stop and close the file.
    ToggleRecording,
    /// Save/load the machine state of the current slot under `states/`.
    QuickSave,
    QuickLoad,
    /// Move the quick-save slot by this many places (wraps 0-9).
    StateSlot(i8),
    /// Hold-to-run-faster on/off.
    FastForward(bool),
    /// Hold-to-rewind on/off (`--rewind`): while held, the machine steps back through its recent past.
    Rewind(bool),
    /// A file dialog (or its in-app prompt) is open (`true`) or done
    /// (`false`): the machine holds still and is silent meanwhile, like a
    /// pause the player did not ask for, and a real pause is not undone by it.
    Dialog(bool),
    /// Put media in, take it out, load or replace saved machine state.
    Media(MediaOp),
    /// Asks whether the disk has unsaved writes (answered on the channel).
    DiskStatus(Sender<DiskStatus>),
    /// Serialises something for a "save" dialog (answered on the channel;
    /// `Ok(None)` means there is nothing to save).
    Export(Export, Sender<Result<Option<Vec<u8>>, String>>),
}

/// Media changes requested from a file dialog. The bytes were read on the
/// dialog thread; the emu thread (which owns the machine) applies them and
/// reports the outcome as a toast.
#[derive(Debug, Clone)]
pub enum MediaOp {
    AttachTape {
        extension: String,
        bytes: Vec<u8>,
        path: std::path::PathBuf,
    },
    AttachDisk {
        extension: String,
        bytes: Vec<u8>,
        /// The file the image came from (where "overwrite original" goes).
        path: std::path::PathBuf,
    },
    EjectTape,
    EjectDisk,
    LoadSnapshot {
        extension: String,
        bytes: Vec<u8>,
        path: std::path::PathBuf,
    },
    LoadState {
        bytes: Vec<u8>,
    },
    /// The disk image was written out: its changes are no longer unsaved.
    DiskSaved,
    /// The same for the second drive (drive B of a CPC664/6128 or +3). Replacing or ejecting a drive B disk with unsaved changes is
    /// refused unless the changes can be written to the `--disk-b` file or `--disk-b-save` first.
    AttachDiskB {
        extension: String,
        bytes: Vec<u8>,
        path: std::path::PathBuf,
    },
    EjectDiskB,
    DiskBSaved,
    /// The ACSI hard disk behind this target (0 to 7) was written out: its changes are no longer unsaved.
    AcsiSaved(u8),
    /// The next (or previous) CD of the machine's own list.
    StepDisc {
        forward: bool,
    },
}

/// What a "save" dialog wants serialised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Export {
    /// The drive's current image, guest writes applied (modified or not).
    Disk,
    /// The same for drive B.
    DiskB,
    /// The ACSI hard disk behind this target (0 to 7), guest writes applied.
    Acsi(u8),
    /// The cassette recording as `cdt`/`tzx`/`voc`.
    Tape {
        format: String,
    },
    /// The internal `.state` format.
    State,
    Snapshot {
        extension: String,
    },
}

/// Answer to `EmuCommand::DiskStatus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskStatus {
    /// The guest wrote to the disk since it was attached or last saved.
    pub modified: bool,
    /// The file the disk was loaded from, when known.
    pub original: Option<std::path::PathBuf>,
}

/// Where the software that gave [`Title`] its name is: taking that out leaves the machine without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleSource {
    Tape,
    Disk,
    /// A program, snapshot, cartridge or CD.
    Other,
}

/// The name of what is running, for the overlay: the file's name without its extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub source: TitleSource,
}

impl Title {
    /// `None` when `path` has no usable name.
    pub fn new(path: &str, source: TitleSource) -> Option<Title> {
        let name = crate::host_files::media_title(path)?;
        Some(Title { name, source })
    }
}

/// What the media actions need to know about how the session was started.
#[derive(Debug, Clone, Default)]
pub struct MediaSettings {
    /// Turbo multiplier for tapes loaded from a dialog (`--tape-speed`).
    pub tape_speed: u32,
    /// `--disk-writeback`: a disk swapped in is written back to its own file
    /// on exit, like the one given on the command line would have been.
    pub disk_writeback: bool,
    /// `--disk-save`: where modified disks go on exit.
    pub disk_save: Option<std::path::PathBuf>,
    /// The `--disk` file the session started with.
    pub disk_path: Option<std::path::PathBuf>,
    /// `--disk-b-save`: where a modified drive B image goes.
    pub disk_b_save: Option<std::path::PathBuf>,
    /// The `--disk-b` file (or the last disk put in drive B).
    pub disk_b_path: Option<std::path::PathBuf>,
    /// `--record-format mp4`: window recordings are MP4 files instead of AVI.
    pub record_mp4: bool,
    /// What was loaded, as a file-name friendly stem (`host_files::game_stem`): screenshots and quick-save states are named
    /// `<machine>-<game>-...` so two games on one machine keep separate slots. `None` when nothing was loaded.
    pub game: Option<String>,
    /// What is running now, for the overlay; follows the media put in and taken out.
    pub title: Option<Title>,
    /// `--rewind SECONDS`: how far back the rewind hotkey can go (0 = off, nothing is recorded).
    pub rewind_seconds: u32,
}

/// Short messages for the player ("State saved: slot 2", "Paused", errors),
/// pushed by the emu thread and shown by the GUI's toast system.
pub type Messages = Arc<Mutex<VecDeque<String>>>;

/// How many ticks fast-forward runs per real tick period (the pacing sleep
/// is divided by this; the machine itself is not skipped or approximated).
const FAST_FORWARD_FACTOR: u32 = 8;

/// State the emu thread keeps for the hotkey actions, owned by the thread
/// and handed to `tick` -- not shared with the GUI, which only sends
/// `EmuCommand`s and reads `Messages`.
pub struct HostControl {
    run_ahead_frames: u32,
    machine_id: String,
    paused: bool,
    fast_forward: bool,
    /// Ticks run during the current fast-forward, so only every
    /// `FAST_FORWARD_FACTOR`-th one pays for rendering a frame.
    fast_forward_ticks: u32,
    slot: u8,
    /// Where `screenshots/` and `states/` live (the working directory).
    base_dir: std::path::PathBuf,
    messages: Messages,
    /// A file dialog or prompt is open (`EmuCommand::Dialog`).
    dialog_open: bool,
    media: MediaSettings,
    /// The adapter has crashed (reported once): the machine is held like a pause, since every further call would only fail.
    crashed: bool,
    /// The recording in progress (`EmuCommand::ToggleRecording`) and the sound heard since its last frame.
    recording: Option<Recording>,
    /// Set while `recording` runs (the window shows its "REC" mark from this).
    pub recording_flag: Arc<AtomicBool>,
    /// Finished recordings `ffmpeg` is still encoding; waited for when the machine is closed.
    encoding: Vec<JoinHandle<()>>,
    /// The recent past kept for the rewind hotkey (off when `--rewind` is 0).
    rewind: Rewind,
}

/// Ticks between two saved states while rewind is on: ten a second at 50-60 Hz.
const REWIND_EVERY_TICKS: u32 = 6;
/// The most memory the saved states may take, whatever `--rewind` asks for.
const REWIND_MAX_BYTES: usize = 512 * 1024 * 1024;

/// A ring of saved machine states. While the rewind key is held each tick restores the newest one and drops it, so
/// the machine runs backwards six frames a tick; it is kept apart from run-ahead (which only clones) and from the
/// states written to disk.
#[derive(Debug, Default)]
struct Rewind {
    ring: VecDeque<Vec<u8>>,
    /// How many states fit (seconds asked for x ten); 0 = rewind is off.
    capacity: usize,
    bytes: usize,
    ticks: u32,
    holding: bool,
}

impl Rewind {
    fn new(seconds: u32) -> Self {
        Rewind {
            capacity: seconds as usize * 10,
            ..Rewind::default()
        }
    }

    /// Counts a tick and says whether this one should be saved.
    fn due(&mut self) -> bool {
        if self.capacity == 0 {
            return false;
        }
        self.ticks += 1;
        if self.ticks < REWIND_EVERY_TICKS {
            return false;
        }
        self.ticks = 0;
        true
    }

    fn push(&mut self, state: Vec<u8>) {
        self.bytes += state.len();
        self.ring.push_back(state);
        while self.ring.len() > self.capacity
            || (self.bytes > REWIND_MAX_BYTES && self.ring.len() > 1)
        {
            if let Some(old) = self.ring.pop_front() {
                self.bytes -= old.len();
            }
        }
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        let state = self.ring.pop_back()?;
        self.bytes -= state.len();
        Some(state)
    }
}

/// A window recording: an AVI written as the frames are shown (`ffmpeg` makes an MP4 of it at the end).
struct Recording {
    writer: crate::video_out::VideoWriter,
    path: std::path::PathBuf,
    frames: u64,
    /// Sound made since the last recorded frame.
    audio: Vec<f32>,
}

/// Queues a one-line message for the player (the GUI's toast shows it).
/// Shared with the file-dialog thread, which reports its own outcomes.
pub fn post_message(messages: &Messages, message: impl Into<String>) {
    let message = message.into();
    tracing::info!(target: "retroclawd::hotkeys", "{message}");
    let mut queue = messages.lock().unwrap();
    queue.push_back(message);
    while queue.len() > 8 {
        queue.pop_front();
    }
}

impl Drop for HostControl {
    /// Quitting while recording still closes the file properly.
    fn drop(&mut self) {
        self.stop_recording();
        for encoder in self.encoding.drain(..) {
            let _ = encoder.join();
        }
    }
}

impl HostControl {
    pub fn new(
        run_ahead_frames: u32,
        machine_id: &str,
        messages: Messages,
        media: MediaSettings,
    ) -> Self {
        let file_tag = crate::host_files::game_tag(machine_id, media.game.as_deref());
        HostControl {
            dialog_open: false,
            crashed: false,
            recording: None,
            recording_flag: Arc::new(AtomicBool::new(false)),
            encoding: Vec::new(),
            rewind: Rewind::new(media.rewind_seconds),
            media,
            run_ahead_frames,
            machine_id: file_tag,
            paused: false,
            fast_forward: false,
            fast_forward_ticks: 0,
            slot: 0,
            base_dir: std::path::PathBuf::from("."),
            messages,
        }
    }

    #[cfg(feature = "debug")]
    pub(crate) fn messages(&self) -> &Messages {
        &self.messages
    }

    fn say(&self, message: impl Into<String>) {
        post_message(&self.messages, message);
    }

    /// Saves the state for the rewind ring when one is due (called after each stepped tick).
    fn rewind_capture(&mut self, machine: &HostedMachine) {
        if self.rewind.due() {
            let state = machine.save_state();
            if !state.is_empty() {
                self.rewind.push(state);
            }
        }
    }

    /// While the rewind key is held and a state is saved: restores the newest one instead of running the machine.
    /// Returns whether it did, so the caller skips the normal step.
    fn rewind_step(&mut self, machine: &mut HostedMachine) -> bool {
        if !self.rewind.holding {
            return false;
        }
        let Some(state) = self.rewind.pop() else {
            return false;
        };
        if let Err(error) = machine.load_state(&state) {
            self.say(format!("Rewind failed: {error}"));
            self.rewind = Rewind::new(0);
            return false;
        }
        true
    }

    /// Carries out one command. Returns `true` if the machine's picture or
    /// state may have changed outside a normal step (so the caller should
    /// republish the frame even while paused).
    pub fn apply(&mut self, command: EmuCommand, machine: &mut HostedMachine) -> bool {
        match command {
            EmuCommand::Reset => {
                tracing::warn!("machine reset requested: source=reset_hotkey");
                machine.reset();
                self.say("Reset");
                true
            }
            EmuCommand::Freeze => {
                match machine.freeze() {
                    Ok(()) => self.say("Freeze"),
                    Err(e) => self.say(format!("Freeze: {e}")),
                }
                true
            }
            EmuCommand::Dialog(open) => {
                self.dialog_open = open;
                false
            }
            EmuCommand::DiskStatus(reply) => {
                let modified = machine
                    .export_disk(0, true)
                    .is_ok_and(|image| image.is_some());
                let _ = reply.send(DiskStatus {
                    modified,
                    original: self.media.disk_path.clone(),
                });
                false
            }
            EmuCommand::Export(what, reply) => {
                let result = match what {
                    Export::State => Ok(Some(machine.save_state())),
                    Export::Snapshot { extension } => machine.save_snapshot(&extension).map(Some),
                    Export::Disk => machine.export_disk(0, false),
                    Export::DiskB => machine.export_disk(1, false),
                    Export::Acsi(target) => {
                        machine.export_disk(HostedMachine::ACSI_DRIVE_BASE + target, false)
                    }
                    Export::Tape { format } => machine.export_tape(&format),
                };
                let _ = reply.send(result);
                false
            }
            EmuCommand::Media(op) => self.apply_media(op, machine),
            EmuCommand::TogglePause => {
                self.paused = !self.paused;
                self.say(if self.paused { "Paused" } else { "Resumed" });
                false
            }
            EmuCommand::Rewind(on) => {
                self.rewind.holding = on && self.rewind.capacity > 0;
                if on && self.rewind.capacity == 0 {
                    self.say("Rewind is off: start with --rewind SECONDS");
                }
                false
            }
            EmuCommand::FastForward(on) => {
                self.fast_forward = on;
                self.fast_forward_ticks = 0;
                false
            }
            EmuCommand::StateSlot(delta) => {
                self.slot = crate::host_files::step_slot(self.slot, delta);
                let path = crate::host_files::saved_state_path(
                    &self.base_dir.join("states"),
                    &self.machine_id,
                    self.slot,
                );
                let used = if path.exists() { "in use" } else { "empty" };
                self.say(format!("State slot {} ({used})", self.slot));
                false
            }
            #[cfg(feature = "debug")]
            EmuCommand::Layers(change) => {
                match machine.change_layers(&change) {
                    Ok(shown) => self.say(shown),
                    Err(e) => self.say(format!("Layers failed: {e}")),
                }
                true
            }
            #[cfg(not(feature = "debug"))]
            EmuCommand::Layers(_) => {
                self.say("Layers failed: only the debug program (rcdd) can hide them");
                false
            }
            EmuCommand::ToggleRecording => {
                if self.recording.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording(machine);
                }
                false
            }
            EmuCommand::Screenshot => {
                match machine.render_frame() {
                    Some((width, height, rgb)) => self.write_screenshot(width, height, &rgb),
                    None => self.say("Screenshot failed: no picture"),
                }
                false
            }
            EmuCommand::QuickSave => {
                let path = crate::host_files::state_path(
                    &self.base_dir.join("states"),
                    &self.machine_id,
                    self.slot,
                );
                let result = path
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&path, machine.save_state()));
                match result {
                    Ok(()) => self.say(format!("State saved: slot {}", self.slot)),
                    Err(e) => self.say(format!("State save failed: {e}")),
                }
                false
            }
            EmuCommand::QuickLoad => {
                let path = crate::host_files::saved_state_path(
                    &self.base_dir.join("states"),
                    &self.machine_id,
                    self.slot,
                );
                match std::fs::read(&path) {
                    Err(_) => {
                        self.say(format!("No saved state in slot {}", self.slot));
                        false
                    }
                    Ok(bytes) => match machine.load_state(&bytes) {
                        Ok(()) => {
                            self.say(format!("State loaded: slot {}", self.slot));
                            true
                        }
                        Err(e) => {
                            self.say(format!("State load failed: {e}"));
                            false
                        }
                    },
                }
            }
        }
    }

    /// `path` was put in: it is what runs now.
    fn now_running(&mut self, path: &std::path::Path, source: TitleSource) {
        self.media.title = Title::new(&path.to_string_lossy(), source);
    }

    /// The media in `source` was taken out.
    fn taken_out(&mut self, source: TitleSource) {
        self.media.title.take_if(|title| title.source == source);
    }

    /// Carries out one media change from a file dialog; reports the outcome
    /// as a toast. Returns whether the picture/state may have changed.
    fn apply_media(&mut self, op: MediaOp, machine: &mut HostedMachine) -> bool {
        match op {
            MediaOp::AttachTape {
                extension,
                bytes,
                path,
            } => {
                match machine.apply_tape(&extension, &bytes, self.media.tape_speed.max(1)) {
                    Ok(()) => {
                        self.now_running(&path, TitleSource::Tape);
                        self.say("Tape loaded");
                    }
                    Err(e) => self.say(format!("Tape load failed: {e}")),
                }
                true
            }
            MediaOp::AttachDisk {
                extension,
                bytes,
                path,
            } => {
                match machine.apply_disk(&extension, &bytes) {
                    Ok(()) => {
                        // A swapped-in disk is covered by the same exit policy
                        // as the one on the command line: under
                        // `--disk-writeback` its own file, else `--disk-save`'s
                        // target, else a warning if it was modified. Never a
                        // silent discard.
                        let save_to = if self.media.disk_writeback
                            && crate::inputs::is_writable_file(&path.to_string_lossy())
                        {
                            Some(path.clone())
                        } else {
                            self.media.disk_save.clone()
                        };
                        machine.set_disk_exit_policy(crate::adapter_bridge::DiskExitPolicy {
                            save_to,
                        });
                        self.media.disk_path = Some(path.clone());
                        self.now_running(&path, TitleSource::Disk);
                        self.say(format!("Disk loaded: {}", file_label(&path)));
                    }
                    Err(e) => self.say(format!("Disk load failed: {e}")),
                }
                true
            }
            MediaOp::EjectTape => {
                match machine.detach_media(adapter_api::MediaSlot::Tape) {
                    Ok(()) => {
                        self.taken_out(TitleSource::Tape);
                        self.say("Tape ejected");
                    }
                    Err(e) => self.say(format!("Tape eject failed: {e}")),
                }
                true
            }
            MediaOp::EjectDisk => {
                match machine.detach_media(adapter_api::MediaSlot::Disk { drive: 0 }) {
                    Ok(()) => {
                        self.media.disk_path = None;
                        self.taken_out(TitleSource::Disk);
                        self.say("Disk ejected");
                    }
                    Err(e) => self.say(format!("Disk eject failed: {e}")),
                }
                true
            }
            MediaOp::LoadSnapshot {
                extension,
                bytes,
                path,
            } => {
                match machine.apply_snapshot(&extension, &bytes) {
                    Ok(()) => {
                        self.now_running(&path, TitleSource::Other);
                        self.say("Snapshot loaded");
                    }
                    Err(e) => self.say(format!("Snapshot load failed: {e}")),
                }
                true
            }
            MediaOp::LoadState { bytes } => {
                match machine.load_state(&bytes) {
                    Ok(()) => self.say("State loaded"),
                    Err(e) => self.say(format!("State load failed: {e}")),
                }
                true
            }
            MediaOp::DiskSaved => {
                if let Err(e) = machine.mark_disk_saved(0) {
                    self.say(format!("Could not mark the disk saved: {e}"));
                }
                false
            }
            MediaOp::AttachDiskB {
                extension,
                bytes,
                path,
            } => {
                if !self.drive_b_can_be_replaced(machine, "replacing it") {
                    return false;
                }
                match machine.apply_disk_in(1, &extension, &bytes) {
                    Ok(()) => {
                        let save_to = if self.media.disk_writeback
                            && crate::inputs::is_writable_file(&path.to_string_lossy())
                        {
                            Some(path.clone())
                        } else {
                            self.media.disk_b_save.clone()
                        };
                        machine.set_disk_exit_policy_for(
                            1,
                            crate::adapter_bridge::DiskExitPolicy { save_to },
                        );
                        self.say(format!("Drive B loaded: {}", file_label(&path)));
                        self.media.disk_b_path = Some(path);
                    }
                    Err(e) => self.say(format!("Drive B load failed: {e}")),
                }
                true
            }
            MediaOp::EjectDiskB => {
                if !self.drive_b_can_be_replaced(machine, "ejecting it") {
                    return false;
                }
                match machine.detach_media(adapter_api::MediaSlot::Disk { drive: 1 }) {
                    Ok(()) => {
                        self.media.disk_b_path = None;
                        self.say("Drive B ejected");
                    }
                    Err(e) => self.say(format!("Drive B eject failed: {e}")),
                }
                true
            }
            MediaOp::DiskBSaved => {
                if let Err(e) = machine.mark_disk_saved(1) {
                    self.say(format!("Could not mark drive B saved: {e}"));
                }
                false
            }
            MediaOp::StepDisc { forward } => {
                match machine.step_disc(forward) {
                    Ok((number, count)) => self.say(format!("Disc {number} of {count}")),
                    Err(e) => self.say(format!("Disc change failed: {e}")),
                }
                false
            }
            MediaOp::AcsiSaved(target) => {
                if let Err(e) = machine.mark_disk_saved(HostedMachine::ACSI_DRIVE_BASE + target) {
                    self.say(format!("Could not mark ACSI {target} saved: {e}"));
                }
                false
            }
        }
    }

    /// Before the disk in drive B leaves it: unsaved writes are never dropped silently. They are written to the `--disk-b` file
    /// (`--disk-writeback`) or `--disk-b-save` when one of those was given; otherwise the change of disk is refused.
    fn drive_b_can_be_replaced(&mut self, machine: &HostedMachine, doing: &str) -> bool {
        let image = match machine.export_disk(1, true) {
            Ok(Some(image)) => image,
            _ => return true,
        };
        let target = match (&self.media.disk_b_path, self.media.disk_writeback) {
            (Some(path), true) if crate::inputs::is_writable_file(&path.to_string_lossy()) => {
                Some(path.clone())
            }
            _ => self.media.disk_b_save.clone(),
        };
        let Some(target) = target else {
            self.say(format!(
                "Drive B has unsaved changes: save them first (save_disk_b), or start with --disk-b-save, before {doing}"
            ));
            return false;
        };
        match crate::adapter_bridge::write_file_atomically(&target, &image) {
            Ok(()) => {
                let _ = machine.mark_disk_saved(1);
                self.say(format!("Drive B saved to {}", file_label(&target)));
                true
            }
            Err(e) => {
                self.say(format!("Drive B save failed: {e} -- not {doing}"));
                false
            }
        }
    }

    fn start_recording(&mut self, machine: &HostedMachine) {
        let dir = self.base_dir.join("videos");
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let extension = if self.media.record_mp4 { "mp4" } else { "avi" };
        let name = crate::host_files::timestamped_name(&self.machine_id, secs, extension);
        let path = crate::host_files::unique_path(dir.join(name));
        let rate = machine.frame_rate();
        let format = machine.audio_format();
        let writer = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                crate::video_out::VideoWriter::create(
                    &path.to_string_lossy(),
                    None,
                    (rate.num, rate.den),
                    crate::video_out::AudioSpec {
                        channels: u16::from(format.channels),
                        sample_rate: format.sample_rate,
                    },
                    1,
                )
            });
        match writer {
            Ok(writer) => {
                self.say(format!("Recording: {}", path.display()));
                self.recording_flag.store(true, Ordering::Relaxed);
                self.recording = Some(Recording {
                    writer,
                    path,
                    frames: 0,
                    audio: Vec::new(),
                });
            }
            Err(e) => self.say(format!("Recording failed: {e}")),
        }
    }

    /// Closes the recording, if any, and says what was saved.
    fn stop_recording(&mut self) {
        let Some(rec) = self.recording.take() else {
            return;
        };
        self.recording_flag.store(false, Ordering::Relaxed);
        let messages = self.messages.clone();
        let mp4 = self.media.record_mp4;
        let finish = move || {
            let outcome = match rec.writer.finish() {
                Ok(()) => format!(
                    "Recording saved: {} ({} frames)",
                    rec.path.display(),
                    rec.frames
                ),
                Err(e) => format!("Recording failed: {e}"),
            };
            post_message(&messages, outcome);
        };
        if mp4 {
            // `ffmpeg` takes a while: the machine goes on meanwhile
            self.say("Recording stopped; making the MP4");
            self.encoding.push(std::thread::spawn(finish));
        } else {
            finish();
        }
    }

    /// Adds the frame just shown (and the sound since the last one) to the recording.
    fn record_frame(&mut self, frame: &(u32, u32, Vec<u8>)) {
        let Some(rec) = self.recording.as_mut() else {
            return;
        };
        let audio = std::mem::take(&mut rec.audio);
        match rec.writer.push(frame.0, frame.1, &frame.2, &audio) {
            Ok(()) => rec.frames += 1,
            Err(e) => {
                self.say(format!("Recording stopped: {e}"));
                self.stop_recording();
            }
        }
    }

    fn write_screenshot(&self, width: u32, height: u32, rgb: &[u8]) {
        let dir = self.base_dir.join("screenshots");
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = crate::host_files::unique_path(crate::host_files::screenshot_path(
            &dir,
            &self.machine_id,
            secs,
        ));
        let result = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| crate::util::write_png(&path.to_string_lossy(), width, height, rgb));
        match result {
            Ok(()) => self.say(format!("Screenshot saved: {}", path.display())),
            Err(e) => self.say(format!("Screenshot failed: {e}")),
        }
    }
}

/// A path's file name for messages ("Disk loaded: game.dsk").
fn file_label(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Bundles the three receiver channels `tick` drains at its very top --
/// exists to keep `tick`'s own parameter list under clippy's
/// `too_many_arguments` threshold; all three are one-way GUI-thread-to-
/// emu-thread signal channels with the exact same drain-then-apply shape
/// (see `tick`'s own body), so grouping them is a real simplification,
/// not an arbitrary parameter-count dodge.
struct TickInputs<'a> {
    input_rx: &'a Receiver<(String, bool)>,
    /// Key events `tick` has taken off `input_rx` but not applied yet -- see
    /// `KeyQueue`. Empty between ticks unless one was deferred.
    held_over: &'a RefCell<KeyQueue>,
    command_rx: &'a Receiver<EmuCommand>,
    mouse_rx: &'a Receiver<MouseEvent>,
}

/// One tick's worth of work: apply any queued input, step the machine for
/// one `frame_hz()` tick's full cycle budget, then publish audio/frame/debug
/// state for the Bevy side to pick up. Kept as a plain function (not
/// inlined into `spawn`'s loop, see Task 2) so it's testable directly,
/// without a real thread or real sleeping.
///
/// `run_ahead_frames` (`0` = disabled, the default/original behavior) is
/// the run-ahead input-latency-reduction knob (see `--run-ahead` in
/// `main.rs`): after the real machine's own step above, a disposable
/// `HostedMachine::clone()` is stepped `run_ahead_frames` further frames
/// ahead using whatever input is currently *held* (no new real input has
/// happened yet for those future frames -- and since input arrives as
/// persistent press/release bits in the keyboard matrix/Kempston state
/// rather than a per-tick impulse, cloning the real machine right after
/// applying this tick's real input already captures "hold the last-known
/// input steady" for free, no separate tracking needed), and *that*
/// clone's rendered frame is what's published to `FrameBuffer` instead of
/// the real machine's own. The clone is dropped at the end of this call --
/// nothing speculative ever persists across ticks, and the real machine
/// itself is never mutated by this (see the `run_ahead_never_mutates_the_
/// real_machine` test). Every speculative tick's audio is drained and
/// discarded, never reaching `audio_queue` -- speculative frames are a
/// "maybe future" that may be thrown away, so their sound must never reach
/// the sound card (RetroArch mutes audio during run-ahead for the same
/// reason).
/// `debugger` is `None` whenever no debugger was requested -- every
/// branch below that touches it is gated behind that single check, so the
/// whole feature collapses to a cheap `Option::is_none()` when unused,
/// matching this session's established "zero cost when a feature is off"
/// precedent from `run_ahead_frames == 0`. When `Some`, a paused debugger skips
/// stepping/audio/rendering entirely for the tick (except exactly one
/// instruction when a step was requested), and a breakpoint hit on the real
/// machine auto-pauses it -- see `debugger::DebuggerLink`'s own doc
/// comments for the full state machine. Never consulted by the speculative
/// run-ahead branch below: that call always passes `|_| false` to
/// `advance_one_frame`, unconditionally, so a speculative clone can never
/// trigger or be affected by a real-machine breakpoint.
///
/// Returns the time the machine frame took (`speed::Speed::frame_ms`), `None` when none was run.
fn tick(
    machine: &mut HostedMachine,
    inputs: &TickInputs,
    audio_queue: &AudioQueue,
    frame_buffer: &FrameBuffer,
    debug_snapshot: &DebugSnapshotHandle,
    control: &mut HostControl,
    #[cfg(feature = "debug")] debugger: &mut Option<DebuggerLink>,
) -> Option<Duration> {
    let tick_start = Instant::now();
    let run_ahead_frames = control.run_ahead_frames;

    // Drained before keyboard input, same "apply commands before stepping"
    // ordering `debugger.drain_commands` below already uses -- a reset
    // queued this tick should land before any keypress also queued this
    // tick gets applied against the (about to be stale) pre-reset machine.
    // `Machine::reset` only touches CPU state (see its own doc comment),
    // so this is safe to call unconditionally with no debugger involved --
    // unlike `DebuggerCommand`, this hotkey works with or without
    // a debugger.
    let mut republish = false;
    while let Ok(command) = inputs.command_rx.try_recv() {
        // A hotkey command (reset, state load, media...) is not something a debugger replay can repeat.
        #[cfg(feature = "debug")]
        if let Some(dbg) = debugger.as_mut() {
            dbg.note_untracked_input();
        }
        republish |= control.apply(command, machine);
    }

    let mut drained_keys = 0_u32;
    let batch = {
        let mut held_over = inputs.held_over.borrow_mut();
        while let Ok(event) = inputs.input_rx.try_recv() {
            held_over.push(event);
        }
        held_over.take()
    };
    for (key, pressed) in batch {
        drained_keys += 1;
        tracing::info!(target: "retroclawd::input", event = drained_keys, key, pressed, "key event consumed");
        machine.key_event_name(&key, pressed);
        #[cfg(feature = "debug")]
        if let Some(dbg) = debugger.as_mut() {
            dbg.note_key(&key, pressed);
        }
        if let Some(tape) = machine.tape_debug_snapshot() {
            tracing::info!(
                target: "retroclawd::input",
                event = drained_keys,
                key = ?key,
                pressed,
                machine = %tape.machine,
                motor = tape.motor_on,
                pos = tape.position,
                events = tape.events,
                playing = tape.playing,
                finished = tape.finished,
                speed = tape.speed_multiplier,
                ear = tape.ear_bit,
                edge_cycles = tape.cycles_until_next_edge,
                spin_down = tape.spin_down_cycles,
                pc = format!("0x{:04X}", machine.pc()),
                "post-key tape snapshot"
            );
        }
    }
    if drained_keys > 1 {
        tracing::info!(target: "retroclawd::input", count = drained_keys, "input burst consumed in one tick");
    }

    while let Ok(event) = inputs.mouse_rx.try_recv() {
        #[cfg(feature = "debug")]
        if let Some(dbg) = debugger.as_mut() {
            dbg.note_untracked_input();
        }
        machine.mouse_event(event);
    }

    #[cfg(feature = "debug")]
    if let Some(dbg) = debugger.as_mut() {
        dbg.drain_commands(machine);
        while let Some((action, reply)) = dbg.take_action() {
            dbg.note_untracked_input();
            let _ = reply.send(crate::scripted::perform_reporting(
                control, &action, machine,
            ));
        }
    }
    #[cfg(feature = "debug")]
    let debugger_paused = debugger.as_ref().is_some_and(|d| d.is_paused());
    #[cfg(not(feature = "debug"))]
    let debugger_paused = false;
    // A hotkey pause freezes everything like a debugger pause does, but
    // without the debugger's single-step requests.
    // A crashed adapter answers every call with an error, and the step loop's clock query would panic this thread: say so once and
    // hold the machine (its last picture stays up) instead.
    if !control.crashed
        && let Some(message) = machine.crash_message()
    {
        control.crashed = true;
        tracing::error!(target: "retroclawd::adapter", "{message}");
        eprintln!("the machine adapter crashed: {message}");
        control.say("The machine crashed (see the console); reset the app to continue");
    }
    let is_paused = debugger_paused || control.paused || control.dialog_open || control.crashed;

    let m = &mut *machine;

    let step_start = Instant::now();
    let mut frame_run = false;
    if is_paused {
        #[cfg(feature = "debug")]
        if !control.paused
            && !control.dialog_open
            && let Some(dbg) = debugger.as_mut()
        {
            dbg.execute_pending(m);
        }
    } else if control.rewind_step(m) {
        // An earlier state was restored; the machine does not run this tick.
    } else {
        // Scoped tightly around just the step loop -- this is the part
        // meant to be measured in Tracy, not the audio/frame/debug work
        // below it.
        #[cfg(feature = "profiling")]
        let _span = tracing::info_span!("emu_thread_step_budget").entered();
        #[cfg(feature = "debug")]
        if let Some(dbg) = debugger.as_mut() {
            advance_one_frame_with_debugger(m, dbg);
            dbg.frame_done();
        } else {
            advance_one_frame(m, |_| false);
        }
        #[cfg(not(feature = "debug"))]
        advance_one_frame(m, |_| false);
        control.rewind_capture(m);
        frame_run = true;
    }
    let step_elapsed = step_start.elapsed();

    let audio_start = Instant::now();
    if !is_paused {
        let mut samples = m.drain_audio();
        // The sound of a machine running backwards is noise: dropped while the rewind key is held.
        if control.rewind.holding {
            samples.clear();
        }
        if !control.fast_forward
            && let Some(rec) = control.recording.as_mut()
        {
            rec.audio.extend_from_slice(&samples);
        }
        // Fast-forward drops its audio (sped-up sound is just noise, and
        // queueing it would add seconds of latency after the key is released).
        if !samples.is_empty() && !control.fast_forward {
            let mut queue = audio_queue.lock().unwrap();
            queue.extend(samples);
            // Drop the oldest frames rather than let a stalled audio backend
            // grow this without bound -- see `max_queued_audio_samples`.
            let format = m.audio_format();
            let max = max_queued_audio_samples(format);
            if queue.len() > max {
                let channels = usize::from(format.channels.max(1));
                let excess = (queue.len() - max).div_ceil(channels) * channels;
                let excess = excess.min(queue.len());
                queue.drain(..excess);
            }
        }
    }
    let audio_elapsed = audio_start.elapsed();

    // Written from the real machine, right after its own step/audio and
    // before any speculative cloning below -- makes "the debug overlay
    // always reflects real state, never a speculative run-ahead frame"
    // true by construction rather than by convention.
    {
        let mut snapshot = debug_snapshot.lock().unwrap();
        snapshot.halted = m.halted();
        snapshot.pc = m.pc();
        #[cfg(feature = "debug")]
        {
            snapshot.registers = m.registers();
        }
    }

    let render_start = Instant::now();
    let mut speculative_elapsed = Duration::ZERO;
    // Fast-forward renders only every FAST_FORWARD_FACTOR-th tick: the window
    // shows ~60 frames a second whatever the emulation speed, and rendering
    // is often the most expensive part of a tick.
    let skip_fast_forward_render = control.fast_forward && !is_paused && {
        control.fast_forward_ticks = control.fast_forward_ticks.wrapping_add(1);
        !control
            .fast_forward_ticks
            .is_multiple_of(FAST_FORWARD_FACTOR)
    };
    if (is_paused && !republish) || skip_fast_forward_render {
        // Nothing changed (aside from at most one stepped instruction,
        // already reflected in `debug_snapshot`/the debugger's own state
        // below) -- skip rendering entirely rather than republishing a
        // frame identical to what's already in `FrameBuffer`. The GUI
        // simply keeps showing the last frame it has, "frozen" from the
        // viewer's perspective at zero extra cost.
    } else if run_ahead_frames == 0 || is_paused {
        if let Some(frame) = m.render_frame() {
            *frame_buffer.lock().unwrap() = Some(frame);
        }
    } else {
        // tick clones fresh from the now-current real state and drops the
        // clone at the end of this call (matching RetroArch's own
        // per-frame re-clone design) -- no speculative state ever persists
        // across ticks.
        let speculative_start = Instant::now();
        let mut speculative = machine.clone();
        let spec_m = &mut speculative;
        let mut last_frame = None;
        for i in 0..run_ahead_frames {
            advance_one_frame(spec_m, |_| false);
            let _ = spec_m.drain_audio(); // discarded -- never touches audio_queue
            if i + 1 == run_ahead_frames {
                last_frame = spec_m.render_frame();
            }
        }
        if let Some(frame) = last_frame {
            *frame_buffer.lock().unwrap() = Some(frame);
        }
        speculative_elapsed = speculative_start.elapsed();
    }
    if control.recording.is_some() && !is_paused && !control.fast_forward {
        let frame = frame_buffer.lock().unwrap().clone();
        if let Some(frame) = frame {
            control.record_frame(&frame);
        }
    }
    let render_elapsed = render_start.elapsed();
    let frame_time = frame_run.then(|| step_start.elapsed());

    #[cfg(feature = "debug")]
    if let Some(dbg) = debugger.as_mut() {
        dbg.publish(machine);
        dbg.answer_waiters(machine);
    }

    let total_elapsed = tick_start.elapsed();
    if total_elapsed > SLOW_TICK_THRESHOLD {
        tracing::info!(
            "slow tick: total={total_elapsed:?} step={step_elapsed:?} audio={audio_elapsed:?} render={render_elapsed:?} speculative={speculative_elapsed:?}"
        );
    }
    frame_time
}

/// Owns the background thread `spawn` starts, and every shared handoff
/// point it writes to. Dropping this (see `Drop` impl below) is the only
/// way to stop the thread -- there's no separate `stop()` method, so a
/// caller can't forget to shut it down.
pub struct EmuThreadHandle {
    pub audio_queue: AudioQueue,
    /// The layout of `audio_queue`'s samples (the machine's `audio_format`).
    pub audio_format: machine::AudioFormat,
    pub frame_buffer: FrameBuffer,
    pub debug_snapshot: DebugSnapshotHandle,
    pub underrun_count: UnderrunCount,
    pub requested_count: RequestedCount,
    pub input_tx: Sender<(String, bool)>,
    /// One-way host actions (reset, pause, screenshot, quick save/load,
    /// fast-forward) -- mirrors `input_tx`'s shape. Works with or without
    /// debugger support (unlike `debugger_commands` below), since hotkeys
    /// are basic features, not debug-only ones.
    pub command_tx: Sender<EmuCommand>,
    /// Player-facing messages from those actions; drained by the GUI's toast.
    pub messages: Messages,
    pub mouse_tx: Sender<MouseEvent>,
    /// Whether the window is being recorded now.
    pub recording: Arc<AtomicBool>,
    /// `Some` only when `spawn` was called with `debugger_enabled: true` --
    /// `gui::run_gui` only starts debugger hosting when both are
    /// `Some`, so debugger-off runs never construct these at all.
    #[cfg(feature = "debug")]
    pub debugger_commands: Option<DebuggerCommandSender>,
    #[cfg(feature = "debug")]
    pub debugger_state: Option<DebuggerStateHandle>,
    /// Set when a debugger asks to end the program.
    #[cfg(feature = "debug")]
    pub debugger_quit: Option<Arc<AtomicBool>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for EmuThreadHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            // `Drop` itself must stay panic-free -- log a panicking emu
            // thread rather than silently discarding it, but don't
            // propagate the panic from here.
            if let Err(err) = join.join() {
                tracing::info!("emu thread panicked: {err:?}");
            }
        }
    }
}

/// Moves `machine` onto its own thread, running it at its own `frame_hz()`
/// pace via a fixed-deadline real-time sleep loop (see the `next_tick`
/// comment below for why it's a deadline schedule rather than a plain
/// "sleep for the remainder of this tick"), with audio/frame/debug side
/// effects added at each tick -- see `tick` above. Bevy-agnostic: depends
/// only on `std` and `HostedMachine`, so it works the same for every machine
/// with no per-machine code, same as the host-machine abstraction itself.
pub fn spawn(
    mut machine: HostedMachine,
    machine_id: &str,
    run_ahead_frames: u32,
    debugger_enabled: bool,
    overlay_data_wanted: Arc<AtomicBool>,
    media: MediaSettings,
) -> EmuThreadHandle {
    let audio_queue: AudioQueue = Arc::new(Mutex::new(VecDeque::new()));
    let audio_format = machine.audio_format();
    let frame_buffer: FrameBuffer = Arc::new(Mutex::new(None));
    let debug_snapshot: DebugSnapshotHandle = Arc::new(Mutex::new(DebugSnapshot {
        title: media
            .title
            .clone()
            .map_or_else(|| machine.display_name(), |t| t.name),
        ..DebugSnapshot::default()
    }));
    let (input_tx, input_rx) = mpsc::channel::<(String, bool)>();
    let (command_tx, command_rx) = mpsc::channel::<EmuCommand>();
    let messages: Messages = Arc::new(Mutex::new(VecDeque::new()));
    let mut control = HostControl::new(run_ahead_frames, machine_id, messages.clone(), media);
    let recording = control.recording_flag.clone();
    let (mouse_tx, mouse_rx) = mpsc::channel::<MouseEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    let underrun_count: UnderrunCount = Arc::new(AtomicU64::new(0));
    let requested_count: RequestedCount = Arc::new(AtomicU64::new(0));

    // `debugger_enabled` gates whether any of this is even constructed --
    // debugger-off means no channel, no shared state, and `tick`'s own
    // `debugger: &mut Option<DebuggerLink>` stays `None` for the thread's
    // entire lifetime.
    #[cfg(feature = "debug")]
    let debugger_setup = debugger_enabled.then(|| {
        let (tx, rx) = mpsc::channel();
        let state = DebuggerLink::new_handle();
        (tx, rx, state)
    });
    #[cfg(feature = "debug")]
    let debugger_commands = debugger_setup.as_ref().map(|(tx, _, _)| tx.clone());
    #[cfg(feature = "debug")]
    let debugger_state = debugger_setup.as_ref().map(|(_, _, state)| state.clone());
    #[cfg(feature = "debug")]
    let mut debugger_link = debugger_setup.map(|(_, rx, state)| DebuggerLink::new(rx, state));
    #[cfg(feature = "debug")]
    let debugger_quit = debugger_link.as_ref().map(DebuggerLink::quit_flag);

    let thread_audio_queue = audio_queue.clone();
    let thread_frame_buffer = frame_buffer.clone();
    let thread_debug_snapshot = debug_snapshot.clone();
    let thread_underrun_count = underrun_count.clone();
    let thread_requested_count = requested_count.clone();
    let thread_stop = stop.clone();

    let join = thread::Builder::new()
        .name("emu".into())
        .spawn(move || {
            crate::priority::raise_this_thread();
            // the frame's length as the machine reports it; a machine whose frame changes as it runs (a console's video
            // registers) is asked again every tick
            let mut tick_duration = Duration::from_secs_f64(1.0 / machine.frame_rate().hz());
            // only a debugger's diagnostics look at these
            #[cfg(not(feature = "debug"))]
            let _ = (
                debugger_enabled,
                &overlay_data_wanted,
                &thread_underrun_count,
                &thread_requested_count,
            );
            #[cfg(feature = "debug")]
            let mut logged_halt = false;
            #[cfg(feature = "debug")]
            let diagnostics_enabled = debugger_enabled;

            // Fixed deadline schedule rather than "sleep for tick_duration
            // minus this tick's own elapsed time": `thread::sleep` only
            // guarantees *at least* the requested duration (often more, due
            // to OS scheduling), so measuring from each tick's own start
            // never recovers lost time -- every tick period ends up >=
            // target, and the shortfall compounds. Tracking one absolute
            // `next_tick` deadline instead means tick N's deadline is always
            // `start + N * tick_duration`, so a single overrun doesn't push
            // every later tick back too.
            let mut next_tick = Instant::now() + tick_duration;
            #[cfg(feature = "debug")]
            // Diagnostic only (see `UnderrunCount`'s doc comment) -- logged
            // at 1Hz rather than every tick so it stays cheap, and so a
            // human reading the log can see a trend (climbing vs. flat)
            // rather than 50 lines/sec of noise.
            let mut last_diag_log = Instant::now();
            #[cfg(feature = "debug")]
            let mut last_requested = 0u64;
            #[cfg(feature = "debug")]
            let mut last_underruns = 0u64;
            #[cfg(feature = "debug")]
            // Real ticks actually completed since the last diagnostic log --
            // distinct from `slow tick:`'s per-tick internal-cost check:
            // this catches the OS oversleeping `thread::sleep` requests
            // (Windows' default timer resolution is commonly ~15.6ms, so a
            // requested ~20ms sleep can routinely take 30ms+) even when
            // `tick()`'s own CPU-bound work never exceeds SLOW_TICK_THRESHOLD
            // -- a real tick rate well under `frame_hz()` would starve audio
            // production exactly like this, with no single tick ever
            // looking slow in isolation.
            let mut tick_count = 0u64;
            #[cfg(feature = "debug")]
            let mut last_tape_position = None::<usize>;
            #[cfg(feature = "debug")]
            let mut last_tape_edge_cycles = None::<u64>;
            #[cfg(feature = "debug")]
            let mut stagnant_tape_diag_seconds = 0u32;
            #[cfg(feature = "debug")]
            let mut last_tape_motor_on = None::<bool>;
            #[cfg(feature = "debug")]
            let mut last_tape_observed_position = None::<usize>;
            #[cfg(feature = "debug")]
            let mut last_cpu_pc = None::<u64>;
            #[cfg(feature = "debug")]
            let mut last_cpu_sp = None::<u64>;
            #[cfg(feature = "debug")]
            let mut last_overlay_fetch = Instant::now();

            #[cfg(feature = "debug")]
            let log_tape = |prefix: &str, snap: &crate::adapter_bridge::TapeDebugSnapshot| {
                let motor = match snap.motor_on {
                    Some(true) => "on",
                    Some(false) => "off",
                    None => "n/a",
                };
                let ear = match snap.ear_bit {
                    Some(true) => "high",
                    Some(false) => "low",
                    None => "n/a",
                };
                let attached = if snap.attached { "yes" } else { "no" };
                let edge_cycles = snap
                    .cycles_until_next_edge
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "n/a".to_string());
                let spin_down = snap
                    .spin_down_cycles
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "n/a".to_string());
                tracing::info!(
                    "{prefix}: machine={} attached={} motor={} pos={}/{} playing={} finished={} speed={}x ear={} edge_cycles={} spin_down={}",
                    snap.machine,
                    attached,
                    motor,
                    snap.position,
                    snap.events,
                    snap.playing,
                    snap.finished,
                    snap.speed_multiplier,
                    ear,
                    edge_cycles,
                    spin_down
                );
            };
            #[cfg(feature = "debug")]
            // Formats whatever fields the machine's generic `chip_id:
            // "overlay"` snapshot happens to carry -- no hardcoded CPC-only
            // field-name knowledge, unlike the fixed-shape version this
            // replaced (which only ever worked for CPC and silently dropped
            // the whole log line if even one expected field was missing).
            let log_overlay_diagnostics = |prefix: &str, snap: &adapter_api::ChipSnapshot| {
                let fields_text = snap
                    .fields
                    .iter()
                    .map(|field| format!("{}={}", field.key, format_debug_value(&field.value)))
                    .collect::<Vec<_>>()
                    .join(" ");
                let waveform = snap
                    .blobs
                    .iter()
                    .find(|blob| blob.key == "tape_waveform")
                    .map(|blob| blob.bytes.as_slice())
                    .unwrap_or(&[]);
                let mut waveform_tail = String::new();
                for &level in waveform.iter().rev().take(48).rev() {
                    waveform_tail.push(if level == 0 { '0' } else { '1' });
                }
                if waveform_tail.is_empty() {
                    waveform_tail.push('-');
                }
                tracing::info!("{prefix}: {fields_text} waveform_tail={waveform_tail}");
            };
            #[cfg(feature = "debug")]
            let log_cpu = |prefix: &str, snap: &DebugSnapshot| {
                use std::fmt::Write as _;

                let mut regs = String::new();
                for (idx, (name, value)) in snap.registers.iter().enumerate() {
                    if idx > 0 {
                        regs.push(' ');
                    }
                    let _ = write!(&mut regs, "{name}=0x{value:X}");
                }
                tracing::info!("{prefix}: halted={} {regs}", snap.halted);
            };
            #[cfg(feature = "debug")]
            let mut last_tape_signature = if diagnostics_enabled {
                machine.tape_debug_snapshot().map(|s| {
                    (
                        s.machine,
                        s.motor_on,
                        s.playing,
                        s.finished,
                        s.speed_multiplier,
                    )
                })
            } else {
                None
            };
            #[cfg(feature = "debug")]
            if diagnostics_enabled
                && let Some(ref snap) = machine.tape_debug_snapshot()
            {
                log_tape("tape state", snap);
            }


            // One queue for the whole run: what `tick` holds back (a press behind a release, a release
            // still inside its minimum hold) must survive to the next tick.
            let held_over = RefCell::new(KeyQueue::default());
            let machine_name = machine.display_name();
            let mut meter = SpeedMeter::new(Instant::now());
            while !thread_stop.load(Ordering::Relaxed) {
                let frame_time = tick(
                    &mut machine,
                    &TickInputs {
                        input_rx: &input_rx,
                        held_over: &held_over,
                        command_rx: &command_rx,
                        mouse_rx: &mouse_rx,
                    },
                    &thread_audio_queue,
                    &thread_frame_buffer,
                    &thread_debug_snapshot,
                    &mut control,
                    #[cfg(feature = "debug")]
                    &mut debugger_link,
                );
                #[cfg(feature = "debug")]
                if overlay_data_wanted.load(Ordering::Relaxed)
                    && last_overlay_fetch.elapsed() >= OVERLAY_DATA_INTERVAL
                {
                    last_overlay_fetch = Instant::now();
                    let pc = {
                        let snapshot = thread_debug_snapshot.lock().unwrap();
                        register_value(&snapshot.registers, "PC").unwrap_or(0)
                    };
                    let memory_hex: Vec<u8> = (0..MEMORY_HEX_WINDOW)
                        .map(|offset| machine.read_memory(pc.wrapping_add(u64::from(offset))))
                        .collect();
                    let overlay = machine.overlay_debug_snapshot();
                    let mut snapshot = thread_debug_snapshot.lock().unwrap();
                    snapshot.memory_hex = memory_hex;
                    snapshot.memory_hex_addr = pc;
                    snapshot.overlay = overlay;
                }
                #[cfg(feature = "debug")]
                if diagnostics_enabled {
                    tick_count += 1;

                    let tape_snapshot = machine.tape_debug_snapshot();
                    let tape_signature = tape_snapshot.clone().map(|s| {
                        (
                            s.machine,
                            s.motor_on,
                            s.playing,
                            s.finished,
                            s.speed_multiplier,
                        )
                    });
                    if tape_signature != last_tape_signature {
                        if let Some(ref snap) = tape_snapshot {
                            log_tape("tape state", snap);
                        } else if last_tape_signature.is_some() {
                            tracing::info!("tape state: detached");
                        }
                        last_tape_signature = tape_signature;
                    }

                    let (pc_now, sp_now) = {
                        let snapshot = thread_debug_snapshot.lock().unwrap();
                        (
                            register_value(&snapshot.registers, "PC"),
                            register_value(&snapshot.registers, "SP"),
                        )
                    };

                    if let Some(ref snap) = tape_snapshot {
                        let cpc_machine = snap.machine.starts_with("amstrad-cpc");
                        let motor_fell =
                            matches!(last_tape_motor_on, Some(true)) && snap.motor_on == Some(false);
                        let reboot_pc = pc_now.is_some_and(is_cpc_firmware_boot_pc)
                            || last_cpu_pc.is_some_and(is_cpc_firmware_boot_pc);
                        if cpc_machine && snap.playing && !snap.finished && motor_fell {
                            let prev_pc = last_cpu_pc.unwrap_or(0);
                            let prev_sp = last_cpu_sp.unwrap_or(0);
                            let pc = pc_now.unwrap_or(0);
                            let sp = sp_now.unwrap_or(0);
                            let pos_delta = last_tape_observed_position
                                .map(|prev| snap.position.saturating_sub(prev))
                                .unwrap_or(0);
                            tracing::warn!(
                                "cpc tape motor dropped during active playback: machine={} prev_pc=0x{prev_pc:04X} pc=0x{pc:04X} prev_sp=0x{prev_sp:04X} sp=0x{sp:04X} tape_pos={}/{} tape_delta={} reboot_pc={} playing={} finished={}",
                                snap.machine,
                                snap.position,
                                snap.events,
                                pos_delta,
                                reboot_pc,
                                snap.playing,
                                snap.finished,
                            );
                            if reboot_pc {
                                tracing::warn!(
                                    "firmware restart signature: machine={} prev_pc=0x{prev_pc:04X} pc=0x{pc:04X} prev_sp=0x{prev_sp:04X} sp=0x{sp:04X} tape_pos={}/{} tape_delta={} motor=on->off playing={} finished={}",
                                    snap.machine,
                                    snap.position,
                                    snap.events,
                                    pos_delta,
                                    snap.playing,
                                    snap.finished,
                                );
                            }
                        }
                        last_tape_motor_on = snap.motor_on;
                        last_tape_observed_position = Some(snap.position);
                    } else {
                        last_tape_motor_on = None;
                        last_tape_observed_position = None;
                    }

                    if let Some(pc) = pc_now {
                        last_cpu_pc = Some(pc);
                    }
                    if let Some(sp) = sp_now {
                        last_cpu_sp = Some(sp);
                    }

                    let diag_now = Instant::now();
                    let elapsed = diag_now.duration_since(last_diag_log);
                    if elapsed >= Duration::from_secs(1) {
                        let queue_len = thread_audio_queue.lock().unwrap().len();
                        let underruns = thread_underrun_count.load(Ordering::Relaxed);
                        let requested = thread_requested_count.load(Ordering::Relaxed);
                        // Delta-per-second, not just cumulative totals -- this
                        // is what directly answers "is the backend pulling
                        // samples faster than machine::AUDIO_SAMPLE_RATE?"
                        // without the human needing to do the subtraction
                        // across log lines themselves.
                        let requested_rate =
                            (requested - last_requested) as f64 / elapsed.as_secs_f64();
                        let underrun_rate =
                            (underruns - last_underruns) as f64 / elapsed.as_secs_f64();
                        let tick_rate = tick_count as f64 / elapsed.as_secs_f64();
                        tracing::info!("audio diag: queue_len={queue_len} requested/s={requested_rate:.0} underruns/s={underrun_rate:.0} total_underruns={underruns} ticks/s={tick_rate:.1}");
                        {
                            let snapshot = thread_debug_snapshot.lock().unwrap();
                            log_cpu("cpu diag", &snapshot);
                        }
                        let overlay_snapshot = machine.overlay_diagnostic_snapshot();
                        if let Some(ref overlay) = overlay_snapshot {
                            log_overlay_diagnostics("overlay diag", overlay);
                        }
                        if let Some(ref snap) = tape_snapshot {
                            log_tape("tape diag", snap);
                            if snap.playing && !snap.finished {
                                let progressed_within_event =
                                    match (last_tape_edge_cycles, snap.cycles_until_next_edge) {
                                        (Some(prev), Some(now)) => now < prev,
                                        _ => false,
                                    };
                                if Some(snap.position) == last_tape_position
                                    && !progressed_within_event
                                {
                                    stagnant_tape_diag_seconds =
                                        stagnant_tape_diag_seconds.saturating_add(1);
                                } else {
                                    stagnant_tape_diag_seconds = 0;
                                }
                                if stagnant_tape_diag_seconds >= 5 {
                                    let motor = match snap.motor_on {
                                        Some(true) => "on",
                                        Some(false) => "off",
                                        None => "n/a",
                                    };
                                    let ear = match snap.ear_bit {
                                        Some(true) => "high",
                                        Some(false) => "low",
                                        None => "n/a",
                                    };
                                    let edge_cycles = snap
                                        .cycles_until_next_edge
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "n/a".to_string());
                                    let edge_prev = last_tape_edge_cycles
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "n/a".to_string());
                                    let spin_down = snap
                                        .spin_down_cycles
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "n/a".to_string());
                                    let pc = pc_now.unwrap_or(0);
                                    let sp = sp_now.unwrap_or(0);
                                    let pos_delta = last_tape_observed_position
                                        .map(|prev| snap.position.saturating_sub(prev))
                                        .unwrap_or(0);
                                    tracing::warn!(
                                        "tape progress stalled: machine={} attached={} motor={} pos={}/{} tape_delta={} playing={} finished={} speed={}x stagnant_s={} edge_prev={} edge_now={} edge_progress={} spin_down={} ear={} pc=0x{pc:04X} sp=0x{sp:04X}",
                                        snap.machine,
                                        if snap.attached { "yes" } else { "no" },
                                        motor,
                                        snap.position,
                                        snap.events,
                                        pos_delta,
                                        snap.playing,
                                        snap.finished,
                                        snap.speed_multiplier,
                                        stagnant_tape_diag_seconds,
                                        edge_prev,
                                        edge_cycles,
                                        progressed_within_event,
                                        spin_down,
                                        ear,
                                    );
                                    if let Some(ref overlay) = overlay_snapshot {
                                        log_overlay_diagnostics("overlay stall diag", overlay);
                                    }
                                }
                                last_tape_position = Some(snap.position);
                                last_tape_edge_cycles = snap.cycles_until_next_edge;
                            } else {
                                last_tape_position = None;
                                last_tape_edge_cycles = None;
                                stagnant_tape_diag_seconds = 0;
                            }

                        }
                        last_diag_log = diag_now;
                        last_requested = requested;
                        last_underruns = underruns;
                        tick_count = 0;
                    }
                }

                #[cfg(feature = "debug")]
                if diagnostics_enabled {
                    // Read halted/PC from the snapshot `tick` just wrote above,
                    // rather than re-querying the machine -- `tick` already did
                    // this same `registers()` lookup once this tick.
                    let halted = {
                        let snapshot = thread_debug_snapshot.lock().unwrap();
                        if snapshot.halted && !logged_halt {
                            let pc = snapshot
                                .registers
                                .iter()
                                .find(|(name, _)| *name == "PC")
                                .map(|(_, v)| *v)
                                .unwrap_or(0);
                            tracing::info!("machine halted at pc=0x{pc:04X}");
                        }
                        snapshot.halted
                    };
                    logged_halt = halted;
                }

                let rate = machine.frame_rate().hz();
                tick_duration = Duration::from_secs_f64(1.0 / rate);
                {
                    let speed = meter.tick(Instant::now(), frame_time, control.fast_forward, rate);
                    let title = control.media.title.as_ref().map_or(&machine_name, |t| &t.name);
                    let mut snapshot = thread_debug_snapshot.lock().unwrap();
                    snapshot.speed = speed;
                    if snapshot.title != *title {
                        snapshot.title.clone_from(title);
                    }
                }
                // Fast-forward shortens the tick period instead of skipping
                // work: every tick still steps the full cycle budget.
                let period = if control.fast_forward {
                    tick_duration / FAST_FORWARD_FACTOR
                } else {
                    tick_duration
                };
                let now = Instant::now();
                if now < next_tick {
                    thread::sleep(next_tick - now);
                } else if now.saturating_duration_since(next_tick) > period * 4 {
                    // A long stall (debugger pause, OS suspend, ...) left
                    // `next_tick` far in the past -- resync instead of
                    // bursting through a pile of overdue ticks back-to-back
                    // to "catch up". (Also what ends a fast-forward cleanly:
                    // the deadline it ran ahead of is simply dropped.)
                    next_tick = now;
                }
                next_tick += period;
            }
        })
        .expect("failed to spawn emu thread");

    EmuThreadHandle {
        audio_queue,
        audio_format,
        frame_buffer,
        debug_snapshot,
        underrun_count,
        requested_count,
        input_tx,
        command_tx,
        messages,
        mouse_tx,
        recording,
        #[cfg(feature = "debug")]
        debugger_commands,
        #[cfg(feature = "debug")]
        debugger_state,
        #[cfg(feature = "debug")]
        debugger_quit,
        stop,
        join: Some(join),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cycle_budget_of_a_whole_rate_is_the_old_integer_division_and_a_fractional_one_is_exact()
    {
        // C64 PAL: 985248 / 50 truncates, as it always did.
        assert_eq!(budget_for(985_248, machine::FrameRate::whole(50)), 19_704);
        // 3 579 545 Hz at 60000/1001 Hz is 59 718 cycles per frame, where 60 Hz gives 59 659.
        let ntsc = machine::FrameRate {
            num: 60_000,
            den: 1001,
        };
        assert_eq!(budget_for(3_579_545, ntsc), 59_718);
        assert_eq!(budget_for(3_579_545, machine::FrameRate::whole(60)), 59_659);
    }

    fn events(list: &[(&str, bool)]) -> VecDeque<(String, bool)> {
        list.iter().map(|(k, p)| (k.to_string(), *p)).collect()
    }

    fn batch(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        events(list).into()
    }

    fn queue(list: &[(&str, bool)]) -> KeyQueue {
        let mut q = KeyQueue::default();
        for (k, p) in list {
            q.push((k.to_string(), *p));
        }
        q
    }

    #[test]
    fn a_press_after_a_release_waits_for_the_next_tick() {
        // Shift+8: the host releases Shift and presses the key in one frame (Shift has been down a while).
        let mut q = queue(&[("ShiftLeft", false), ("Asterisk", true), ("KeyA", true)]);
        q.pressed_at.insert("ShiftLeft".to_string(), 0);
        q.tick = 10;
        assert_eq!(q.take(), batch(&[("ShiftLeft", false)]));
        // Next tick: the deferred press and everything behind it, in order.
        assert_eq!(q.take(), batch(&[("Asterisk", true), ("KeyA", true)]));
        assert!(q.pending.is_empty());
    }

    #[test]
    fn presses_and_releases_of_other_keys_are_not_delayed() {
        let mut q = queue(&[("A", true), ("B", true)]);
        assert_eq!(q.take().len(), 2, "rollover: two presses at once");
        // Release, release, press: only the press waits.
        let mut q = queue(&[("A", false), ("B", false), ("C", true)]);
        assert_eq!(q.take().len(), 2);
        assert_eq!(q.take(), batch(&[("C", true)]));
        assert!(q.take().is_empty());
    }

    fn a_key_stays_down_for_a_whole_scan_before_its_release() {
        // A fast typist: the press and the release reach the thread together (a slow GUI frame).
        let mut q = queue(&[
            ("KeyL", true),
            ("KeyL", false),
            ("KeyL", true),
            ("KeyL", false),
        ]);
        assert_eq!(
            q.take(),
            batch(&[("KeyL", true)]),
            "down, and not up in the same tick"
        );
        assert!(q.take().is_empty(), "still down one tick later");
        assert_eq!(
            q.take(),
            batch(&[("KeyL", false)]),
            "up after two ticks down"
        );
        // The second L may press only once the key has been up for two ticks, and then stays down two ticks too.
        assert!(q.take().is_empty(), "still up, one tick");
        assert_eq!(q.take(), batch(&[("KeyL", true)]));
        assert!(q.take().is_empty());
        assert_eq!(q.take(), batch(&[("KeyL", false)]));
        assert!(q.pending.is_empty());
    }

    #[test]
    fn a_key_is_up_for_two_ticks_before_it_can_be_pressed_again() {
        // `0000` at full speed: each press comes straight after the last release.
        let mut q = queue(&[
            ("Digit0", true),
            ("Digit0", false),
            ("Digit0", true),
            ("Digit0", false),
        ]);
        let mut downs = Vec::new();
        let mut ups = Vec::new();
        for t in 1..=12 {
            for (_, pressed) in q.take() {
                if pressed { downs.push(t) } else { ups.push(t) }
            }
        }
        assert_eq!((downs.len(), ups.len()), (2, 2));
        assert!(downs[1] >= ups[0] + MIN_KEY_GAP_TICKS, "{downs:?} {ups:?}");
        assert!(ups[0] >= downs[0] + MIN_KEY_HOLD_TICKS, "{downs:?} {ups:?}");
        // A different key is not held up by it.
        let mut q = queue(&[("A", true), ("A", false)]);
        for _ in 0..3 {
            q.take();
        }
        q.push(("B".to_string(), true));
        assert_eq!(q.take(), batch(&[("B", true)]));
    }

    fn a_blocked_release_keeps_the_order_of_what_follows() {
        let mut q = queue(&[("A", true), ("A", false), ("B", true)]);
        assert_eq!(q.take(), batch(&[("A", true)]));
        assert!(q.take().is_empty());
        assert_eq!(q.take(), batch(&[("A", false)]));
        assert_eq!(q.take(), batch(&[("B", true)]));
    }
    /// Merged (every check kept): `a_key_stays_down_for_a_whole_scan_before_its_release`, `a_blocked_release_keeps_the_order_of_what_follows`.
    #[test]
    fn a_key_stays_down_for_a_whole_scan_and_the_order_holds() {
        a_key_stays_down_for_a_whole_scan_before_its_release();
        a_blocked_release_keeps_the_order_of_what_follows();
    }

    use super::*;
    use adapter_api::MachineCreateRequest;

    /// The stub machine: it runs NOPs, has a disk slot and a tape slot.
    fn machine() -> HostedMachine {
        crate::adapter_bridge::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine")
    }

    struct Rig {
        machine: HostedMachine,
        control: HostControl,
        messages: Messages,
    }

    impl Rig {
        fn new(media: MediaSettings) -> Rig {
            let messages: Messages = Arc::new(Mutex::new(VecDeque::new()));
            Rig {
                machine: machine(),
                control: HostControl::new(0, "stub-machine", messages.clone(), media),
                messages,
            }
        }

        fn apply(&mut self, command: EmuCommand) {
            self.control.apply(command, &mut self.machine);
        }

        fn said(&self) -> Vec<String> {
            self.messages.lock().unwrap().drain(..).collect()
        }

        fn disk_status(&mut self) -> DiskStatus {
            let (tx, rx) = mpsc::channel();
            self.apply(EmuCommand::DiskStatus(tx));
            rx.recv().unwrap()
        }

        fn export(&mut self, what: Export) -> Result<Option<Vec<u8>>, String> {
            let (tx, rx) = mpsc::channel();
            self.apply(EmuCommand::Export(what, tx));
            rx.recv().unwrap()
        }
    }

    fn blank_disk() -> Vec<u8> {
        dsk::Disk::new(1).to_bytes()
    }

    #[test]
    fn the_rewind_ring_keeps_only_what_the_seconds_asked_for_and_gives_the_newest_back_first() {
        let mut ring = Rewind::new(1); // ten states
        for n in 0..15u8 {
            ring.push(vec![n; 4]);
        }
        assert_eq!(ring.ring.len(), 10);
        assert_eq!(ring.pop(), Some(vec![14; 4]));
        assert_eq!(ring.pop(), Some(vec![13; 4]));
        assert_eq!(ring.bytes, 8 * 4);
        let mut off = Rewind::new(0);
        assert!(!(0..100).any(|_| off.due()), "off: nothing is ever due");
        let mut on = Rewind::new(1);
        let due: Vec<bool> = (0..REWIND_EVERY_TICKS * 2).map(|_| on.due()).collect();
        assert_eq!(due.iter().filter(|&&d| d).count(), 2);
    }

    #[test]
    fn holding_rewind_puts_the_machine_back_in_an_earlier_state() {
        let mut rig = Rig::new(MediaSettings {
            rewind_seconds: 2,
            ..MediaSettings::default()
        });
        let mut at = Vec::new();
        for frame in 0..REWIND_EVERY_TICKS * 3 {
            advance_one_frame(&mut rig.machine, |_| false);
            rig.control.rewind_capture(&rig.machine);
            if (frame + 1) % REWIND_EVERY_TICKS == 0 {
                at.push(rig.machine.save_state());
            }
        }
        assert_eq!(at.len(), 3);
        assert_ne!(at[0], at[2], "the stub machine moves");
        // Not held: nothing is restored.
        assert!(!rig.control.rewind_step(&mut rig.machine));
        rig.apply(EmuCommand::Rewind(true));
        // The newest saved state is the one at the last capture, then one earlier, then the first.
        assert!(rig.control.rewind_step(&mut rig.machine));
        assert_eq!(rig.machine.save_state(), at[2]);
        assert!(rig.control.rewind_step(&mut rig.machine));
        assert_eq!(rig.machine.save_state(), at[1]);
        assert!(rig.control.rewind_step(&mut rig.machine));
        assert_eq!(rig.machine.save_state(), at[0]);
        assert!(
            !rig.control.rewind_step(&mut rig.machine),
            "the past is used up"
        );
    }

    #[test]
    fn the_rewind_key_without_the_option_says_so_and_does_nothing() {
        let mut rig = Rig::new(MediaSettings::default());
        rig.apply(EmuCommand::Rewind(true));
        assert_eq!(rig.said(), ["Rewind is off: start with --rewind SECONDS"]);
        assert!(!rig.control.rewind_step(&mut rig.machine));
    }

    #[test]
    fn a_disk_can_be_swapped_and_ejected_while_running() {
        let mut rig = Rig::new(MediaSettings::default());
        assert_eq!(
            rig.export(Export::Disk),
            Ok(None),
            "an empty drive exports nothing"
        );

        rig.apply(EmuCommand::Media(MediaOp::AttachDisk {
            extension: "dsk".to_string(),
            bytes: blank_disk(),
            path: "games/first.dsk".into(),
        }));
        assert_eq!(rig.said(), ["Disk loaded: first.dsk"]);
        let status = rig.disk_status();
        assert!(!status.modified);
        assert_eq!(
            status.original.as_deref(),
            Some(std::path::Path::new("games/first.dsk"))
        );
        assert!(matches!(rig.export(Export::Disk), Ok(Some(_))));

        // A second disk replaces the first, and its path becomes "the original".
        rig.apply(EmuCommand::Media(MediaOp::AttachDisk {
            extension: "dsk".to_string(),
            bytes: blank_disk(),
            path: "games/second.dsk".into(),
        }));
        assert_eq!(
            rig.disk_status().original.as_deref(),
            Some(std::path::Path::new("games/second.dsk"))
        );

        rig.apply(EmuCommand::Media(MediaOp::EjectDisk));
        assert_eq!(rig.said(), ["Disk loaded: second.dsk", "Disk ejected"]);
        assert_eq!(rig.export(Export::Disk), Ok(None));
        assert_eq!(rig.disk_status().original, None);
    }

    /// A machine that says where its frames end ends the host's frame there (here every 100 instructions).
    #[test]
    fn a_machine_that_says_where_its_frames_end_ends_the_host_s_frame_there() {
        let mut rig = Rig::new(MediaSettings::default());
        let whole = advance_one_frame(&mut rig.machine, |_| false);
        rig.machine
            .try_key_event(test_adapter_impl::FRAME_EVERY_100_KEY, true)
            .unwrap();
        let first = advance_one_frame(&mut rig.machine, |_| false);
        let second = advance_one_frame(&mut rig.machine, |_| false);
        assert_eq!(
            whole,
            1_000_000 / 50,
            "without frame ends: the clock budget"
        );
        assert!(first <= 400, "{first}");
        assert_eq!(second, 100 * 4, "100 instructions of 4 cycles");
    }

    /// A machine that reports its frame as it runs gets that frame's budget; one that does not keeps its metadata's.
    #[test]
    fn a_machine_that_reports_its_frame_gets_that_budget() {
        let plain = Rig::new(MediaSettings::default());
        assert_eq!(cycle_budget(&plain.machine), 1_000_000 / 50);
        let mut rig = Rig::new(MediaSettings::default());
        rig.machine
            .try_key_event(test_adapter_impl::FRAME_RATE_40_KEY, true)
            .unwrap();
        assert_eq!(cycle_budget(&rig.machine), 1_000_000 / 40);
        assert_eq!(rig.machine.frame_rate().hz(), 40.0);
    }

    #[test]
    fn an_acsi_hard_disk_is_saved_at_exit_only_when_the_guest_wrote_to_it() {
        let dir = std::env::temp_dir().join(format!("rc-emu-acsi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = dir.join("hd-copy.img");
        let mut rig = Rig::new(MediaSettings::default());
        let drive = crate::adapter_bridge::HostedMachine::ACSI_DRIVE_BASE;
        rig.machine
            .apply_disk_in(drive, "dsk", &blank_disk())
            .unwrap();
        rig.machine.set_acsi_save(0, save.clone());
        // Untouched: nothing is written.
        rig.machine.finish_acsi_on_exit();
        assert!(!save.exists());
        // The guest writes: the image goes to the file, atomically, and counts as saved.
        rig.machine.set_acsi_save(0, save.clone());
        rig.machine
            .try_key_event(test_adapter_impl::DIRTY_HARD_DISK_KEY, true)
            .unwrap();
        rig.machine.finish_acsi_on_exit();
        assert_eq!(std::fs::read(&save).unwrap(), blank_disk());
        assert_eq!(
            rig.machine.export_disk(drive, true),
            Ok(None),
            "marked saved"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn drive_b_takes_its_own_disk_and_guards_unsaved_changes() {
        let dir = std::env::temp_dir().join(format!("rc-emu-driveb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = dir.join("saved-b.dsk");
        let mut rig = Rig::new(MediaSettings {
            disk_b_save: Some(save.clone()),
            ..MediaSettings::default()
        });
        let attach_b = |name: &str| {
            EmuCommand::Media(MediaOp::AttachDiskB {
                extension: "dsk".to_string(),
                bytes: blank_disk(),
                path: dir.join(name),
            })
        };
        // Drive B and drive A are separate: loading B leaves A empty.
        rig.apply(attach_b("one.dsk"));
        assert_eq!(rig.said(), ["Drive B loaded: one.dsk"]);
        assert!(matches!(rig.export(Export::DiskB), Ok(Some(_))));
        assert_eq!(rig.export(Export::Disk), Ok(None), "drive A is still empty");

        // The guest writes to B: replacing it first writes the changes to --disk-b-save, then loads the new disk.
        rig.machine
            .try_key_event(test_adapter_impl::DIRTY_DISK_B_KEY, true)
            .unwrap();
        rig.apply(attach_b("two.dsk"));
        assert_eq!(
            rig.said(),
            ["Drive B saved to saved-b.dsk", "Drive B loaded: two.dsk"]
        );
        assert!(save.exists(), "the changes were written before the swap");
        assert_eq!(
            rig.control.media.disk_b_path.as_deref(),
            Some(dir.join("two.dsk").as_path())
        );

        // Without a place to put them, the swap is refused and the disk stays.
        let mut rig = Rig::new(MediaSettings::default());
        rig.apply(attach_b("one.dsk"));
        rig.said();
        rig.machine
            .try_key_event(test_adapter_impl::DIRTY_DISK_B_KEY, true)
            .unwrap();
        rig.apply(attach_b("two.dsk"));
        let said = rig.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("Drive B has unsaved changes"),
            "{said:?}"
        );
        assert!(
            matches!(rig.export(Export::DiskB), Ok(Some(_))),
            "B kept its disk"
        );
        rig.apply(EmuCommand::Media(MediaOp::EjectDiskB));
        assert!(rig.said()[0].starts_with("Drive B has unsaved changes"));
        // Saving it by hand (the dialog's Save As) counts as saved, and then the eject goes through.
        rig.apply(EmuCommand::Media(MediaOp::DiskBSaved));
        rig.apply(EmuCommand::Media(MediaOp::EjectDiskB));
        assert_eq!(rig.said(), ["Drive B ejected"]);
        assert_eq!(rig.export(Export::DiskB), Ok(None));
        // A disk that was never written is replaced without a word.
        rig.apply(attach_b("three.dsk"));
        rig.apply(EmuCommand::Media(MediaOp::EjectDiskB));
        assert_eq!(rig.said(), ["Drive B loaded: three.dsk", "Drive B ejected"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_title_follows_the_media_put_in_and_taken_out() {
        let mut rig = Rig::new(MediaSettings {
            title: Title::new("games/Elite.d64", TitleSource::Disk),
            ..MediaSettings::default()
        });
        let title = |rig: &Rig| rig.control.media.title.clone().map(|t| t.name);
        assert_eq!(title(&rig).as_deref(), Some("Elite"));
        let attach = |bytes| {
            EmuCommand::Media(MediaOp::AttachDisk {
                extension: "dsk".to_string(),
                bytes,
                path: "games/Jet Set Willy (1984).dsk".into(),
            })
        };
        rig.apply(attach(vec![1, 2, 3]));
        assert_eq!(title(&rig).as_deref(), Some("Elite"), "a disk that fails");
        rig.apply(attach(blank_disk()));
        assert_eq!(title(&rig).as_deref(), Some("Jet Set Willy (1984)"));
        rig.apply(EmuCommand::Media(MediaOp::EjectTape));
        assert_eq!(title(&rig).as_deref(), Some("Jet Set Willy (1984)"));
        rig.apply(EmuCommand::Media(MediaOp::EjectDisk));
        assert_eq!(title(&rig), None);
    }

    #[test]
    fn quick_save_states_are_named_after_the_game() {
        let dir = std::env::temp_dir().join(format!("rc-emu-states-{}", std::process::id()));
        for (game, file) in [
            (Some("Elite"), "stub-machine-Elite-slot0.state"),
            (None, "stub-machine-slot0.state"),
        ] {
            let mut rig = Rig::new(MediaSettings {
                game: game.map(str::to_string),
                ..MediaSettings::default()
            });
            rig.control.base_dir = dir.clone();
            rig.apply(EmuCommand::QuickSave);
            assert!(
                dir.join("states").join(file).exists(),
                "{file} was not written"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_window_recording_can_be_an_mp4_and_says_when_it_is_running() {
        if !crate::video_out::ffmpeg_available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("rc-emu-mp4-{}", std::process::id()));
        let mut rig = Rig::new(MediaSettings {
            record_mp4: true,
            ..MediaSettings::default()
        });
        rig.control.base_dir = dir.clone();
        let flag = rig.control.recording_flag.clone();
        assert!(!flag.load(Ordering::Relaxed));
        rig.apply(EmuCommand::ToggleRecording);
        assert!(flag.load(Ordering::Relaxed));
        for _ in 0..5 {
            rig.control
                .record_frame(&(16u32, 16u32, vec![90u8; 16 * 16 * 3]));
        }
        rig.apply(EmuCommand::ToggleRecording);
        assert!(!flag.load(Ordering::Relaxed));
        let messages = rig.messages.clone();
        drop(rig); // waits for ffmpeg
        let said: Vec<String> = messages.lock().unwrap().drain(..).collect();
        assert!(
            said.iter().any(|m| m.starts_with("Recording saved: ")),
            "{said:?}"
        );
        let files: Vec<_> = std::fs::read_dir(dir.join("videos"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "no temporary file is left: {files:?}");
        assert_eq!(files[0].extension().unwrap(), "mp4");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_record_toggle_writes_an_avi_of_the_frames_shown_and_closes_it() {
        let dir = std::env::temp_dir().join(format!("rc-emu-video-{}", std::process::id()));
        let mut rig = Rig::new(MediaSettings::default());
        rig.control.base_dir = dir.clone();
        rig.apply(EmuCommand::ToggleRecording);
        assert!(rig.said()[0].starts_with("Recording: "));
        for _ in 0..3 {
            let frame = (8u32, 4u32, vec![90u8; 8 * 4 * 3]);
            rig.control.record_frame(&frame);
        }
        rig.apply(EmuCommand::ToggleRecording);
        let said = rig.said();
        assert!(said[0].starts_with("Recording saved: "), "{said:?}");
        assert!(said[0].ends_with("(3 frames)"), "{said:?}");
        let file = std::fs::read_dir(dir.join("videos"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(file.extension().unwrap(), "avi");
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"AVI ");
        // leaving while recording closes the file too
        rig.apply(EmuCommand::ToggleRecording);
        rig.control
            .record_frame(&(8u32, 4u32, vec![90u8; 8 * 4 * 3]));
        drop(rig);
        assert_eq!(std::fs::read_dir(dir.join("videos")).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bad_disk_file_is_reported_not_swallowed() {
        let mut rig = Rig::new(MediaSettings::default());
        rig.apply(EmuCommand::Media(MediaOp::AttachDisk {
            extension: "dsk".to_string(),
            bytes: b"not a disk".to_vec(),
            path: "junk.dsk".into(),
        }));
        let said = rig.said();
        assert_eq!(said.len(), 1);
        assert!(said[0].starts_with("Disk load failed:"), "{said:?}");
        assert!(matches!(rig.export(Export::Disk), Ok(None)));
    }

    #[test]
    fn tapes_load_and_eject_and_unsupported_exports_are_errors() {
        let mut rig = Rig::new(MediaSettings {
            tape_speed: 4,
            ..MediaSettings::default()
        });
        rig.apply(EmuCommand::Media(MediaOp::AttachTape {
            extension: "xyz".to_string(),
            bytes: vec![1, 2, 3],
            path: "none.tap".into(),
        }));
        assert!(rig.said()[0].starts_with("Tape load failed:"));
        rig.apply(EmuCommand::Media(MediaOp::EjectTape));
        assert_eq!(rig.said(), ["Tape ejected"]);
        // Nothing recorded yet: no tape file to save.
        assert_eq!(
            rig.export(Export::Tape {
                format: "cdt".to_string()
            }),
            Ok(None)
        );
        // The stub machine saves `.sna`, not `.z80`.
        assert!(
            rig.export(Export::Snapshot {
                extension: "z80".to_string()
            })
            .is_err()
        );
    }

    #[test]
    fn state_exported_by_a_dialog_loads_back_through_media() {
        let mut rig = Rig::new(MediaSettings::default());
        let state = rig.export(Export::State).unwrap().expect("a state");
        rig.apply(EmuCommand::Media(MediaOp::LoadState { bytes: state }));
        assert_eq!(rig.said(), ["State loaded"]);
        rig.apply(EmuCommand::Media(MediaOp::LoadState {
            bytes: vec![0, 1, 2],
        }));
        assert!(rig.said()[0].starts_with("State load failed:"));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn an_open_dialog_holds_the_machine_still_until_it_closes() {
        let mut rig = Rig::new(MediaSettings::default());
        let audio: AudioQueue = Arc::new(Mutex::new(VecDeque::new()));
        let frames: FrameBuffer = Arc::new(Mutex::new(None));
        let debug: DebugSnapshotHandle = Arc::new(Mutex::new(DebugSnapshot::default()));
        let (_input_tx, input_rx) = mpsc::channel();
        let (command_tx, command_rx) = mpsc::channel();
        let (_mouse_tx, mouse_rx) = mpsc::channel();
        let inputs = TickInputs {
            input_rx: &input_rx,
            held_over: &RefCell::default(),
            command_rx: &command_rx,
            mouse_rx: &mouse_rx,
        };
        let step_tick = |rig: &mut Rig| {
            tick(
                &mut rig.machine,
                &inputs,
                &audio,
                &frames,
                &debug,
                &mut rig.control,
                #[cfg(feature = "debug")]
                &mut None,
            );
            machine::Machine::pc(&rig.machine)
        };

        let start = step_tick(&mut rig);
        let running = step_tick(&mut rig);
        assert_ne!(start, running, "NOPs advance the program counter");

        command_tx.send(EmuCommand::Dialog(true)).unwrap();
        let held = step_tick(&mut rig);
        let still = step_tick(&mut rig);
        assert_eq!(held, still, "no instruction runs while a dialog is open");

        command_tx.send(EmuCommand::Dialog(false)).unwrap();
        assert_ne!(step_tick(&mut rig), still, "closing the dialog resumes");
    }

    #[cfg(feature = "debug")]
    /// Regression: the queue lived in a `TickInputs` built anew every tick, so a press held back behind a release was thrown away
    /// with it (`0` after another digit never reached the machine). The queue must outlive the tick.
    #[test]
    fn a_deferred_key_press_survives_to_the_next_tick() {
        let mut rig = Rig::new(MediaSettings::default());
        let audio: AudioQueue = Arc::new(Mutex::new(VecDeque::new()));
        let frames: FrameBuffer = Arc::new(Mutex::new(None));
        let debug: DebugSnapshotHandle = Arc::new(Mutex::new(DebugSnapshot::default()));
        let (input_tx, input_rx) = mpsc::channel();
        let (_command_tx, command_rx) = mpsc::channel();
        let (_mouse_tx, mouse_rx) = mpsc::channel();
        let queue = RefCell::new(KeyQueue::default());
        let inputs = TickInputs {
            input_rx: &input_rx,
            held_over: &queue,
            command_rx: &command_rx,
            mouse_rx: &mouse_rx,
        };
        let run_tick = |rig: &mut Rig| {
            tick(
                &mut rig.machine,
                &inputs,
                &audio,
                &frames,
                &debug,
                &mut rig.control,
                #[cfg(feature = "debug")]
                &mut None,
            );
        };
        // A key goes down and stays down past its minimum hold, then one frame releases it and presses another.
        input_tx.send(("KeyA".to_string(), true)).unwrap();
        for _ in 0..3 {
            run_tick(&mut rig);
        }
        input_tx.send(("KeyA".to_string(), false)).unwrap();
        input_tx.send(("KeyB".to_string(), true)).unwrap();
        run_tick(&mut rig);
        assert_eq!(queue.borrow().pending.len(), 1, "the press waits a tick");
        run_tick(&mut rig);
        assert!(
            queue.borrow().pending.is_empty(),
            "and is applied on the next one"
        );
        assert!(queue.borrow().pressed_at.contains_key("KeyB"));
    }

    #[cfg(feature = "debug")]
    /// An adapter panic is remembered process-wide (`adapter_api::guard`), so this test crashes the stub in a copy of the test
    /// binary of its own and only the parent checks that the child passed; no other test sees the crash.
    #[test]
    fn a_crashed_adapter_is_reported_once_and_the_machine_is_held() {
        const CHILD: &str = "RC_CRASH_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "a_crashed_adapter_is_reported_once",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output.status.success(),
                "the child run failed:
{text}"
            );
            assert!(
                text.contains("1 passed"),
                "the child did not run the test:
{text}"
            );
            assert!(
                text.contains("the machine adapter crashed:"),
                "the console line is missing:
{text}"
            );
            return;
        }

        let mut rig = Rig::new(MediaSettings::default());
        let audio: AudioQueue = Arc::new(Mutex::new(VecDeque::new()));
        let frames: FrameBuffer = Arc::new(Mutex::new(None));
        let debug: DebugSnapshotHandle = Arc::new(Mutex::new(DebugSnapshot::default()));
        let (_input_tx, input_rx) = mpsc::channel();
        let (_command_tx, command_rx) = mpsc::channel();
        let (_mouse_tx, mouse_rx) = mpsc::channel();
        let inputs = TickInputs {
            input_rx: &input_rx,
            held_over: &RefCell::default(),
            command_rx: &command_rx,
            mouse_rx: &mouse_rx,
        };
        let step_tick = |rig: &mut Rig| {
            tick(
                &mut rig.machine,
                &inputs,
                &audio,
                &frames,
                &debug,
                &mut rig.control,
                #[cfg(feature = "debug")]
                &mut None,
            );
        };

        step_tick(&mut rig);
        assert!(rig.said().is_empty(), "a healthy machine says nothing");
        assert_eq!(rig.machine.crash_message(), None);

        // The adapter panics while handling this key event.
        rig.machine
            .key_event_name(test_adapter_impl::CRASH_KEY, true);
        let error = rig
            .machine
            .crash_message()
            .expect("the adapter has crashed");
        assert!(
            error.contains("panic in") || error.contains("crashed earlier"),
            "{error}"
        );

        // The next tick reports it (it must not panic on the clock query) ...
        step_tick(&mut rig);
        let said = rig.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("The machine crashed"), "{said:?}");
        // ... only once, and the machine stays where it was.
        let held = machine::Machine::pc(&rig.machine);
        step_tick(&mut rig);
        step_tick(&mut rig);
        assert!(rig.said().is_empty(), "reported once");
        assert_eq!(machine::Machine::pc(&rig.machine), held);
    }
}
