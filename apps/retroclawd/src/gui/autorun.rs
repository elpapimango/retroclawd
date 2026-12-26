//! What `--run` types at the start of a session.

/// Startup auto-run profiles, triggered by `--run` in GUI mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoRunProfile {
    /// Send Ctrl+small Enter, then small Enter
    /// ("Press PLAY then any key").
    CpcTape,
    /// Type `RUN"DISC"` + Enter for a mounted disk.
    CpcDisk,
    /// Type `LOAD"*",8,1` + Enter for an attached `.d64`/`.d71`/`.d81`
    /// (serviced near-instantly by `c64::C64`'s own IEC-level fast loader
    /// trap regardless of which real disk geometry is attached -- see
    /// `TODO.md`'s "drives and baseline media" section), then, after a
    /// short follow-up delay and once the prompt is back, `RUN` + Enter.
    C64Load,
    /// Type `LOAD` + Enter for an attached `.tap` (serviced near-instantly by
    /// `c64::C64`'s fast tape trap: a bare `LOAD` takes the next program on
    /// the tape), then `RUN` + Enter like `C64Load`.
    C64Tape,
    /// Type bare `RUN` + Enter -- for a `.prg`/`.t64` program already
    /// poked directly into memory (no LOAD statement needed at all, since
    /// there's no real KERNAL LOAD/BASIC command involved for either
    /// format -- see `c64-adapter`'s own `finish_basic_program_
    /// load` doc comment for what already made this safe to `RUN`).
    C64Run,
    /// A VIC-20 `.prg`: the adapter loads it again at the prompt and links a BASIC program (option `run`); type `RUN` + Enter.
    Vic20Run,
    /// C128 mode with a `--true-drive` disk: type `RUN"*"` + Enter (BASIC 7
    /// loads the first program and runs it).
    C128Disk,
    /// C128 mode, a `.prg` BASIC program already injected at `$1C01`: type
    /// `RUN` + Enter.
    C128Run,
    /// C64 mode on the C128 with a `--true-drive` disk: `LOAD"*",8,1`, then
    /// (once the slow real-drive load is over and the prompt is back) `RUN`.
    C128C64Disk,
}

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::Duration;

use host::input::KeyCode;

use super::keys::KeyRouter;
use crate::emu_thread::DebugSnapshotHandle;

const AUTO_RUN_STARTUP_DELAY_MS: u64 = 1_000;
/// Time between two key events (a press or a release). The C64 and VIC-20 KERNALs scan the keyboard 60 times a second and
/// type correctly at 20 ms; the CPC's and the C128's ROMs lose the second of two equal keys at 30 ms and not at 40. The
/// values leave room for a host that draws a frame late.
const COMMODORE_KEY_EVENT_MS: u64 = 40;
const TYPED_KEY_EVENT_MS: u64 = 60;
/// The CPC tape sequence holds its keys by repeating the press (`CPC_TAPE_KEY_HOLD_REPEATS`), so its events set how long.
const CPC_TAPE_KEY_EVENT_MS: u64 = 140;
const CPC_TAPE_AUTORUN_READY_PC: u64 = 0x1A4F;
/// Real KERNAL "wait for a keypress" idle loop (`$E5CD: LDA $C6 / STA $CC
/// / STA $0292 / BEQ $E5CD`, confirmed by disassembling this project's
/// own C64 KERNAL (`kernal-901227-03`) this session, not
/// recalled -- `$C6` is the real keyboard-buffer count, NDX, the same
/// variable a real `POKE 198,...`/`PEEK(198)` BASIC one-liner reads/
/// writes) -- landing anywhere in this 4-instruction loop is this
/// project's own real, live-confirmed signal that KERNAL/BASIC have
/// finished cold-booting and are genuinely ready to accept typed input,
/// the same role `CPC_TAPE_AUTORUN_READY_PC` plays for CPC. A *range*,
/// not one exact address like the CPC case, since `DebugSnapshotRes`
/// only publishes whatever PC the emu thread's own last-completed step
/// happened to land on -- requiring one specific instruction out of the
/// loop's own 4 would need up to 4x as many snapshots to land on it by
/// chance. Real bug this fixed, found live rather than guessed: an
/// earlier version had no readiness wait for either C64 profile at all
/// (same "just wait `AUTO_RUN_STARTUP_DELAY_MS` and go" shape `CpcDisk`
/// already uses) -- a live GUI run under this sandbox's own software
/// (llvmpipe) rendering showed the primary `LOAD"*",8,1` sequence's
/// keystrokes never reaching the screen at all (confirmed via the
/// debugger's own `/api/memory-bytes` endpoint dumping screen RAM),
/// while the *later*, `C64_LOAD_AUTORUN_FOLLOWUP_DELAY_MS`-delayed `RUN`
/// follow-up worked correctly -- i.e., real GPU/shader-compile startup
/// cost (this project's own audio setup code independently documents
/// this same real, multi-second-capable window) can genuinely outlast a
/// flat 1s startup delay, silently swallowing early keystrokes sent
/// before BASIC's own input loop is actually polling `$C6` yet.
const C64_READY_PC_RANGE: std::ops::RangeInclusive<u64> = 0xE5CD..=0xE5D4;
/// The C128 editor's "wait for a key" loop (`$C25E-$C262`, where a booted
/// machine sits at its `READY.` prompt -- sampled over thousands of steps at
/// the prompt on the real ROMs, not disassembled) -- the C128-mode counterpart
/// of `C64_READY_PC_RANGE`.
const C128_READY_PC_RANGE: std::ops::RangeInclusive<u64> = 0xC25E..=0xC262;
/// The VIC-20 KERNAL's "wait for a key" loop (`$E5E8-$E5EF`, the same code as the C64's at another address; both KERNALs).
const VIC20_READY_PC_RANGE: std::ops::RangeInclusive<u64> = 0xE5E8..=0xE5EF;
/// Minimum wait before a C64-mode C128 disk load is checked for completion
/// (the real drive protocol is slow: the load itself takes many seconds).
const C128_C64_LOAD_FOLLOWUP_DELAY_MS: u64 = 3_000;
const CPC_TAPE_AUTORUN_WAIT_TIMEOUT_MS: u64 = 20_000;
const CPC_TAPE_AUTORUN_WAIT_LOG_MS: u64 = 1_000;
const CPC_TAPE_AUTORUN_FOLLOWUP_DELAY_MS: u64 = 15_000;
const CPC_TAPE_KEY_HOLD_REPEATS: usize = 4;
/// How long after `LOAD` + Enter the prompt is looked for again: only enough for the KERNAL to have left its idle loop. `RUN`
/// is typed when it is back there, however long the load takes.
const C64_LOAD_AUTORUN_FOLLOWUP_DELAY_MS: u64 = 300;

/// How a `Timer` ends: once, or over and over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TimerMode {
    Once,
    Repeating,
}

/// A countdown the sequence's delays use (the shape of Bevy's `Timer`, which this module no longer depends on).
struct Timer {
    elapsed: Duration,
    duration: Duration,
    mode: TimerMode,
    just_finished: bool,
}

impl Timer {
    fn new(duration: Duration, mode: TimerMode) -> Self {
        Timer {
            elapsed: Duration::ZERO,
            duration,
            mode,
            just_finished: false,
        }
    }

    fn tick(&mut self, dt: Duration) {
        let was_finished = self.is_finished();
        self.elapsed += dt;
        self.just_finished = false;
        match self.mode {
            TimerMode::Once => self.just_finished = !was_finished && self.is_finished(),
            TimerMode::Repeating => {
                if self.elapsed >= self.duration {
                    self.just_finished = true;
                    self.elapsed -= self.duration.min(self.elapsed);
                }
            }
        }
    }

    fn is_finished(&self) -> bool {
        self.mode == TimerMode::Once && self.elapsed >= self.duration || self.just_finished
    }

    fn just_finished(&self) -> bool {
        self.just_finished
    }

    fn reset(&mut self) {
        self.elapsed = Duration::ZERO;
        self.just_finished = false;
    }
}

/// One key event in a scripted `AutoRunState` sequence -- either a real
/// host key (resolved through the same keymap real keyboard input uses,
/// `key_name_for`) or a stable machine-side key name sent as-is. The
/// latter exists for a key with no natural host `KeyCode`/default keymap
/// binding at all -- the C64's own dedicated `Asterisk` key (no modern
/// keyboard has one) is the reason this variant exists; every CPC action
/// below still goes through `Host`, unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoRunKey {
    Host(KeyCode),
    Named(&'static str),
}

/// One-shot scripted keyboard sequence sent into the same input channel as
/// real key presses.
#[cfg_attr(feature = "frontend-bevy", derive(bevy::prelude::Resource))]
pub(crate) struct AutoRunState {
    profile: AutoRunProfile,
    startup_delay: Timer,
    key_repeat: Timer,
    actions: VecDeque<(AutoRunKey, bool)>,
    followup_delay: Option<Timer>,
    followup_actions: VecDeque<(AutoRunKey, bool)>,
    sent_events: usize,
    started: bool,
    waiting_log: Timer,
    waiting_timeout: Timer,
    done: bool,
}
fn key_event_ms(profile: AutoRunProfile) -> u64 {
    match profile {
        AutoRunProfile::CpcTape => CPC_TAPE_KEY_EVENT_MS,
        AutoRunProfile::C64Load
        | AutoRunProfile::C64Tape
        | AutoRunProfile::C64Run
        | AutoRunProfile::C128C64Disk
        | AutoRunProfile::Vic20Run => COMMODORE_KEY_EVENT_MS,
        AutoRunProfile::CpcDisk | AutoRunProfile::C128Disk | AutoRunProfile::C128Run => {
            TYPED_KEY_EVENT_MS
        }
    }
}

impl AutoRunState {
    pub(crate) fn new(profile: AutoRunProfile) -> Self {
        let (followup_delay, followup_actions) = match profile {
            AutoRunProfile::CpcTape => (
                Some(Timer::new(
                    Duration::from_millis(CPC_TAPE_AUTORUN_FOLLOWUP_DELAY_MS),
                    TimerMode::Once,
                )),
                cpc_tape_followup_actions(),
            ),
            AutoRunProfile::CpcDisk
            | AutoRunProfile::C64Run
            | AutoRunProfile::Vic20Run
            | AutoRunProfile::C128Disk
            | AutoRunProfile::C128Run => (None, VecDeque::new()),
            AutoRunProfile::C128C64Disk => (
                Some(Timer::new(
                    Duration::from_millis(C128_C64_LOAD_FOLLOWUP_DELAY_MS),
                    TimerMode::Once,
                )),
                c64_run_followup_actions(),
            ),
            AutoRunProfile::C64Load | AutoRunProfile::C64Tape => (
                Some(Timer::new(
                    Duration::from_millis(C64_LOAD_AUTORUN_FOLLOWUP_DELAY_MS),
                    TimerMode::Once,
                )),
                c64_run_followup_actions(),
            ),
        };

        Self {
            profile,
            startup_delay: Timer::new(
                Duration::from_millis(AUTO_RUN_STARTUP_DELAY_MS),
                TimerMode::Once,
            ),
            key_repeat: Timer::new(
                Duration::from_millis(key_event_ms(profile)),
                TimerMode::Repeating,
            ),
            actions: auto_run_actions(profile),
            followup_delay,
            followup_actions,
            sent_events: 0,
            started: false,
            waiting_log: Timer::new(
                Duration::from_millis(CPC_TAPE_AUTORUN_WAIT_LOG_MS),
                TimerMode::Repeating,
            ),
            waiting_timeout: Timer::new(
                Duration::from_millis(CPC_TAPE_AUTORUN_WAIT_TIMEOUT_MS),
                TimerMode::Once,
            ),
            done: false,
        }
    }
}

impl AutoRunState {
    /// For a CPC disk: type `RUN"NAME` for the file the disk's catalogue names (`cpc_run_file`) instead of the fixed `RUN"DISC"`,
    /// which only fits disks that have a file called DISC. A name that cannot be typed leaves the default.
    pub(crate) fn with_file(mut self, file: Option<&str>) -> Self {
        if self.profile == AutoRunProfile::CpcDisk
            && let Some(actions) = file.and_then(cpc_run_actions)
        {
            self.actions = actions;
        }
        self
    }
}

/// The file a CPC disk should `RUN`, among `names` (the user-0 catalogue, `NAME.EXT`): DISC, else the first BASIC program, else the
/// first binary, else a file without an extension, else the first file.
pub(crate) fn cpc_run_file(names: &[String]) -> Option<String> {
    let ext = |n: &str| {
        n.rsplit_once('.')
            .map_or("", |(_, e)| e)
            .to_ascii_uppercase()
    };
    let stem = |n: &str| {
        n.rsplit_once('.')
            .map_or(n, |(s, _)| s)
            .to_ascii_uppercase()
    };
    names
        .iter()
        .find(|n| stem(n) == "DISC" && matches!(ext(n).as_str(), "" | "BAS" | "BIN"))
        .or_else(|| names.iter().find(|n| ext(n) == "BAS"))
        .or_else(|| names.iter().find(|n| ext(n) == "BIN"))
        .or_else(|| names.iter().find(|n| ext(n).is_empty()))
        .or_else(|| names.first())
        .cloned()
}

/// `RUN"NAME` + Enter as key events; `None` when the name has a character the sequence cannot type.
fn cpc_run_actions(name: &str) -> Option<VecDeque<(AutoRunKey, bool)>> {
    use KeyCode::*;
    let mut actions = VecDeque::new();
    push_key(&mut actions, KeyR);
    push_key(&mut actions, KeyU);
    push_key(&mut actions, KeyN);
    push_quote(&mut actions);
    for c in name.chars() {
        let key = match c.to_ascii_uppercase() {
            'A' => KeyA,
            'B' => KeyB,
            'C' => KeyC,
            'D' => KeyD,
            'E' => KeyE,
            'F' => KeyF,
            'G' => KeyG,
            'H' => KeyH,
            'I' => KeyI,
            'J' => KeyJ,
            'K' => KeyK,
            'L' => KeyL,
            'M' => KeyM,
            'N' => KeyN,
            'O' => KeyO,
            'P' => KeyP,
            'Q' => KeyQ,
            'R' => KeyR,
            'S' => KeyS,
            'T' => KeyT,
            'U' => KeyU,
            'V' => KeyV,
            'W' => KeyW,
            'X' => KeyX,
            'Y' => KeyY,
            'Z' => KeyZ,
            '0' => Digit0,
            '1' => Digit1,
            '2' => Digit2,
            '3' => Digit3,
            '4' => Digit4,
            '5' => Digit5,
            '6' => Digit6,
            '7' => Digit7,
            '8' => Digit8,
            '9' => Digit9,
            '.' => Period,
            _ => return None,
        };
        push_key(&mut actions, key);
    }
    push_key(&mut actions, Enter);
    Some(actions)
}

fn current_pc(snapshot: Option<&DebugSnapshotHandle>) -> Option<u64> {
    let snapshot = snapshot?;
    let guard = snapshot.lock().ok()?;
    Some(guard.pc)
}

/// Whether this profile needs to wait for a real, confirmed "ready for
/// input" signal at all before typing -- `CpcDisk` doesn't (its own
/// `RUN"DISC"` idiom just fires after the flat startup delay, same as it
/// always has); every other profile here landed on a genuine correctness
/// gap without one (see `C64_READY_PC_RANGE`'s own doc comment for how
/// this was found for the C64 profiles specifically).
fn auto_run_needs_readiness_wait(profile: AutoRunProfile) -> bool {
    !matches!(profile, AutoRunProfile::CpcDisk)
}

fn auto_run_ready(profile: AutoRunProfile, snapshot: Option<&DebugSnapshotHandle>) -> bool {
    match profile {
        AutoRunProfile::CpcTape => current_pc(snapshot) == Some(CPC_TAPE_AUTORUN_READY_PC),
        AutoRunProfile::C64Load
        | AutoRunProfile::C64Tape
        | AutoRunProfile::C64Run
        | AutoRunProfile::C128C64Disk => {
            current_pc(snapshot).is_some_and(|pc| C64_READY_PC_RANGE.contains(&pc))
        }
        AutoRunProfile::C128Disk | AutoRunProfile::C128Run => {
            current_pc(snapshot).is_some_and(|pc| C128_READY_PC_RANGE.contains(&pc))
        }
        AutoRunProfile::Vic20Run => {
            current_pc(snapshot).is_some_and(|pc| VIC20_READY_PC_RANGE.contains(&pc))
        }
        AutoRunProfile::CpcDisk => true,
    }
}

fn auto_run_ready_target_desc(profile: AutoRunProfile) -> String {
    match profile {
        AutoRunProfile::CpcTape => format!("0x{CPC_TAPE_AUTORUN_READY_PC:04X}"),
        AutoRunProfile::C64Load
        | AutoRunProfile::C64Tape
        | AutoRunProfile::C64Run
        | AutoRunProfile::C128C64Disk => format!(
            "0x{:04X}..=0x{:04X}",
            C64_READY_PC_RANGE.start(),
            C64_READY_PC_RANGE.end()
        ),
        AutoRunProfile::C128Disk | AutoRunProfile::C128Run => format!(
            "0x{:04X}..=0x{:04X}",
            C128_READY_PC_RANGE.start(),
            C128_READY_PC_RANGE.end()
        ),
        AutoRunProfile::Vic20Run => format!(
            "0x{:04X}..=0x{:04X}",
            VIC20_READY_PC_RANGE.start(),
            VIC20_READY_PC_RANGE.end()
        ),
        AutoRunProfile::CpcDisk => String::new(),
    }
}

fn push_key(actions: &mut VecDeque<(AutoRunKey, bool)>, key: KeyCode) {
    actions.push_back((AutoRunKey::Host(key), true));
    actions.push_back((AutoRunKey::Host(key), false));
}

fn push_held_key(actions: &mut VecDeque<(AutoRunKey, bool)>, key: KeyCode, hold_repeats: usize) {
    actions.push_back((AutoRunKey::Host(key), true));
    for _ in 0..hold_repeats {
        actions.push_back((AutoRunKey::Host(key), true));
    }
    actions.push_back((AutoRunKey::Host(key), false));
}

fn push_quote(actions: &mut VecDeque<(AutoRunKey, bool)>) {
    // Both CPC's and the C64's own real keyboards produce `"` via Shift+2.
    actions.push_back((AutoRunKey::Host(KeyCode::ShiftLeft), true));
    actions.push_back((AutoRunKey::Host(KeyCode::Digit2), true));
    actions.push_back((AutoRunKey::Host(KeyCode::Digit2), false));
    actions.push_back((AutoRunKey::Host(KeyCode::ShiftLeft), false));
}

/// A stable machine-side key name with no natural host key/default
/// keymap binding at all -- see `AutoRunKey::Named`'s own doc comment.
fn push_named_key(actions: &mut VecDeque<(AutoRunKey, bool)>, name: &'static str) {
    actions.push_back((AutoRunKey::Named(name), true));
    actions.push_back((AutoRunKey::Named(name), false));
}

fn auto_run_actions(profile: AutoRunProfile) -> VecDeque<(AutoRunKey, bool)> {
    use KeyCode::*;

    let mut actions = VecDeque::new();
    match profile {
        AutoRunProfile::CpcTape => {
            // Match ZEsarUX's CPC tape autoload helper: Ctrl+small Enter,
            // then one extra small Enter for "Press PLAY then any key".
            actions.push_back((AutoRunKey::Host(ControlLeft), true));
            push_held_key(&mut actions, NumpadEnter, CPC_TAPE_KEY_HOLD_REPEATS);
            actions.push_back((AutoRunKey::Host(ControlLeft), false));
            push_held_key(&mut actions, NumpadEnter, CPC_TAPE_KEY_HOLD_REPEATS);
        }
        AutoRunProfile::CpcDisk => {
            // RUN"DISC"
            push_key(&mut actions, KeyR);
            push_key(&mut actions, KeyU);
            push_key(&mut actions, KeyN);
            push_quote(&mut actions);
            push_key(&mut actions, KeyD);
            push_key(&mut actions, KeyI);
            push_key(&mut actions, KeyS);
            push_key(&mut actions, KeyC);
            push_quote(&mut actions);
            push_key(&mut actions, Enter);
        }
        AutoRunProfile::C128Disk => {
            // RUN"*"
            push_key(&mut actions, KeyR);
            push_key(&mut actions, KeyU);
            push_key(&mut actions, KeyN);
            push_quote(&mut actions);
            push_named_key(&mut actions, "Asterisk");
            push_quote(&mut actions);
            push_key(&mut actions, Enter);
        }
        AutoRunProfile::C128Run => {
            push_key(&mut actions, KeyR);
            push_key(&mut actions, KeyU);
            push_key(&mut actions, KeyN);
            push_key(&mut actions, Enter);
        }
        AutoRunProfile::C64Load | AutoRunProfile::C128C64Disk => {
            // LOAD"*",8,1 -- the real, universally-relied-upon CBM DOS
            // "load the first program on the disk" idiom, serviced by
            // `C64::try_fast_kernal_load_trap`. `RUN` itself is a
            // follow-up phase (`c64_run_followup_actions`), since C64
            // BASIC's LOAD never auto-runs the way CPC's `RUN"DISC"` does.
            push_key(&mut actions, KeyL);
            push_key(&mut actions, KeyO);
            push_key(&mut actions, KeyA);
            push_key(&mut actions, KeyD);
            push_quote(&mut actions);
            // The C64's own dedicated Asterisk key -- no natural host
            // KeyCode/default keymap binding exists for it.
            push_named_key(&mut actions, "Asterisk");
            push_quote(&mut actions);
            push_key(&mut actions, Comma);
            push_key(&mut actions, Digit8);
            push_key(&mut actions, Comma);
            push_key(&mut actions, Digit1);
            push_key(&mut actions, Enter);
        }
        AutoRunProfile::C64Tape => {
            // A bare LOAD: device 1 (tape), no file name -- the trap loads
            // the next program on the tape.
            push_key(&mut actions, KeyL);
            push_key(&mut actions, KeyO);
            push_key(&mut actions, KeyA);
            push_key(&mut actions, KeyD);
            push_key(&mut actions, Enter);
        }
        AutoRunProfile::C64Run | AutoRunProfile::Vic20Run => {
            push_key(&mut actions, KeyR);
            push_key(&mut actions, KeyU);
            push_key(&mut actions, KeyN);
            push_key(&mut actions, Enter);
        }
    }

    actions
}
fn cpc_tape_followup_actions() -> VecDeque<(AutoRunKey, bool)> {
    let mut actions = VecDeque::new();
    // Some CPC tape loaders prompt for another "any key" after an
    // extended black-screen load phase. Keep this as the same small Enter
    // key shape as the initial prompt handling.
    push_held_key(
        &mut actions,
        KeyCode::NumpadEnter,
        CPC_TAPE_KEY_HOLD_REPEATS,
    );
    actions
}

/// `RUN` + Enter, typed once `C64Load`'s own `LOAD"*",8,1` has had time to
/// complete -- see `C64_LOAD_AUTORUN_FOLLOWUP_DELAY_MS`'s own doc comment.
fn c64_run_followup_actions() -> VecDeque<(AutoRunKey, bool)> {
    use KeyCode::*;
    let mut actions = VecDeque::new();
    push_key(&mut actions, KeyR);
    push_key(&mut actions, KeyU);
    push_key(&mut actions, KeyN);
    push_key(&mut actions, Enter);
    actions
}

fn advance_auto_run(
    state: &mut AutoRunState,
    input_tx: &Sender<(String, bool)>,
    router: &KeyRouter,
) -> bool {
    if let Some((key, pressed)) = state.actions.pop_front() {
        state.sent_events += 1;
        let names = match key {
            AutoRunKey::Host(code) => router.plain_names(code),
            AutoRunKey::Named(name) => vec![name.to_string()],
        };
        tracing::info!(
            profile = ?state.profile,
            event = state.sent_events,
            key = ?key,
            pressed,
            remaining = state.actions.len(),
            "auto-run: key event"
        );
        for name in names {
            if let Err(e) = input_tx.send((name, pressed)) {
                tracing::warn!(key = ?key, pressed, error = %e, "auto-run key delivery failed");
                state.done = true;
                break;
            }
        }
        true
    } else {
        false
    }
}

impl AutoRunState {
    /// One step of the sequence: `dt` is the time since the last call. Types into `input_tx` through `router`'s keymap.
    pub(crate) fn step(
        &mut self,
        dt: Duration,
        snapshot: Option<&DebugSnapshotHandle>,
        input_tx: &Sender<(String, bool)>,
        router: &KeyRouter,
    ) {
        if self.done {
            return;
        }

        if !self.started {
            self.startup_delay.tick(dt);
            if !self.startup_delay.is_finished() {
                return;
            }

            if auto_run_needs_readiness_wait(self.profile)
                && !auto_run_ready(self.profile, snapshot)
            {
                self.waiting_log.tick(dt);
                self.waiting_timeout.tick(dt);
                let observed_pc = current_pc(snapshot);
                let target = auto_run_ready_target_desc(self.profile);
                if self.waiting_log.just_finished() {
                    tracing::info!(
                        profile = ?self.profile,
                        target_pc = %target,
                        observed_pc = observed_pc.map(|pc| format!("0x{pc:04X}")),
                        timeout_ms = CPC_TAPE_AUTORUN_WAIT_TIMEOUT_MS,
                        "auto-run: waiting for machine ready state"
                    );
                }
                if !self.waiting_timeout.is_finished() {
                    return;
                }
                tracing::warn!(
                    profile = ?self.profile,
                    target_pc = %target,
                    observed_pc = observed_pc.map(|pc| format!("0x{pc:04X}")),
                    timeout_ms = CPC_TAPE_AUTORUN_WAIT_TIMEOUT_MS,
                    "auto-run: ready-state wait timed out; starting sequence anyway"
                );
            }

            self.started = true;
            tracing::info!(
                profile = ?self.profile,
                startup_delay_ms = AUTO_RUN_STARTUP_DELAY_MS,
                key_event_ms = key_event_ms(self.profile),
                events = self.actions.len(),
                trigger_pc = current_pc(snapshot).map(|pc| format!("0x{pc:04X}")),
                "auto-run: starting"
            );
            advance_auto_run(self, input_tx, router);
            self.key_repeat.reset();
            return;
        }

        if !self.actions.is_empty() {
            self.key_repeat.tick(dt);
            if self.key_repeat.just_finished() {
                let _ = advance_auto_run(self, input_tx, router);
            }
            return;
        }

        let mut followup_ready = false;
        if let Some(delay) = self.followup_delay.as_mut() {
            delay.tick(dt);
            followup_ready = delay.is_finished();
        }
        // A load takes as long as it takes: only type `RUN` once the prompt is back.
        if followup_ready
            && matches!(
                self.profile,
                AutoRunProfile::C64Load | AutoRunProfile::C64Tape | AutoRunProfile::C128C64Disk
            )
            && !auto_run_ready(self.profile, snapshot)
        {
            return;
        }

        if followup_ready {
            self.followup_delay = None;
            self.actions = std::mem::take(&mut self.followup_actions);
            tracing::info!(
                profile = ?self.profile,
                followup_delay_ms = CPC_TAPE_AUTORUN_FOLLOWUP_DELAY_MS,
                events = self.actions.len(),
                "auto-run: starting delayed follow-up key phase"
            );
            if self.actions.is_empty() {
                self.done = true;
                tracing::info!(events = self.sent_events, "auto-run: sequence complete");
                return;
            }
            let _ = advance_auto_run(self, input_tx, router);
            self.key_repeat.reset();
            return;
        }

        if self.followup_delay.is_some() {
            return;
        }

        self.done = true;
        tracing::info!(events = self.sent_events, "auto-run: sequence complete");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cpc_disk_runs_the_file_its_catalogue_names() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            cpc_run_file(&names(&["ACTIONF.1", "ACTIONF.2", "ACTIONF.BAS"])).as_deref(),
            Some("ACTIONF.BAS")
        );
        assert_eq!(
            cpc_run_file(&names(&["GAME.BIN", "DISC", "X.BAS"])).as_deref(),
            Some("DISC")
        );
        assert_eq!(
            cpc_run_file(&names(&["A.DAT", "LOADER", "B.BIN"])).as_deref(),
            Some("B.BIN")
        );
        assert_eq!(
            cpc_run_file(&names(&["A.DAT", "LOADER"])).as_deref(),
            Some("LOADER")
        );
        assert_eq!(cpc_run_file(&names(&["A.DAT"])).as_deref(), Some("A.DAT"));
        assert_eq!(cpc_run_file(&[]), None);
    }

    #[test]
    fn typing_a_file_name_replaces_run_disc_and_an_untypable_name_keeps_it() {
        let state = AutoRunState::new(AutoRunProfile::CpcDisk).with_file(Some("ACTIONF.BAS"));
        // R U N " (4 events a key, the quote 4) + 11 characters + Enter
        assert_eq!(state.actions.len(), 3 * 2 + 4 + 11 * 2 + 2);
        let default = AutoRunState::new(AutoRunProfile::CpcDisk);
        let odd = AutoRunState::new(AutoRunProfile::CpcDisk).with_file(Some("A B.BAS"));
        assert_eq!(odd.actions, default.actions);
        // only a CPC disk is changed
        let tape = AutoRunState::new(AutoRunProfile::CpcTape);
        assert_eq!(
            AutoRunState::new(AutoRunProfile::CpcTape)
                .with_file(Some("X"))
                .actions,
            tape.actions
        );
    }

    #[test]
    fn a_once_timer_finishes_once_and_a_repeating_one_keeps_going() {
        let ms = Duration::from_millis;
        let mut once = Timer::new(ms(100), TimerMode::Once);
        once.tick(ms(60));
        assert!(!once.is_finished() && !once.just_finished());
        once.tick(ms(60));
        assert!(once.is_finished() && once.just_finished());
        once.tick(ms(60));
        assert!(once.is_finished() && !once.just_finished());

        let mut repeating = Timer::new(ms(140), TimerMode::Repeating);
        let mut fired = 0;
        for _ in 0..30 {
            repeating.tick(ms(16));
            fired += u32::from(repeating.just_finished());
        }
        // 480 ms of 16 ms ticks at a 140 ms period: 3 firings
        assert_eq!(fired, 3);
    }

    /// `LOAD"*",8,1` used to take four seconds to type.
    #[test]
    fn a_c64_disk_is_loaded_and_run_without_a_long_wait() {
        let load = AutoRunState::new(AutoRunProfile::C64Load);
        let typing =
            (load.actions.len() + load.followup_actions.len()) as u64 * COMMODORE_KEY_EVENT_MS;
        assert!(typing + C64_LOAD_AUTORUN_FOLLOWUP_DELAY_MS < 2_000);
        assert_eq!(load.key_repeat.duration, Duration::from_millis(40));
        let tape = AutoRunState::new(AutoRunProfile::CpcTape);
        assert_eq!(tape.key_repeat.duration, Duration::from_millis(140));
    }

    fn host(key: KeyCode) -> AutoRunKey {
        AutoRunKey::Host(key)
    }

    fn c64_profiles_need_a_readiness_wait_but_cpc_disk_does_not() {
        assert!(auto_run_needs_readiness_wait(AutoRunProfile::C64Load));
        assert!(auto_run_needs_readiness_wait(AutoRunProfile::C64Run));
        assert!(auto_run_needs_readiness_wait(AutoRunProfile::CpcTape));
        assert!(
            !auto_run_needs_readiness_wait(AutoRunProfile::CpcDisk),
            "CpcDisk's own RUN\"DISC\" idiom never waited for a ready signal before this fix"
        );
    }

    fn auto_run_ready_target_desc_names_the_real_c64_idle_loop_range() {
        let desc = auto_run_ready_target_desc(AutoRunProfile::C64Load);
        assert!(desc.contains("E5CD"), "got: {desc}");
        assert!(desc.contains("E5D4"), "got: {desc}");
    }

    fn auto_run_ready_with_no_snapshot_is_never_ready() {
        assert!(!auto_run_ready(AutoRunProfile::C64Load, None));
        assert!(!auto_run_ready(AutoRunProfile::C64Run, None));
        assert!(!auto_run_ready(AutoRunProfile::CpcTape, None));
    }
    /// Merged (every check kept): `c64_profiles_need_a_readiness_wait_but_cpc_disk_does_not`, `auto_run_ready_target_desc_names_the_real_c64_idle_loop_range`, `auto_run_ready_with_no_snapshot_is_never_ready`.
    #[test]
    fn auto_run_readiness() {
        c64_profiles_need_a_readiness_wait_but_cpc_disk_does_not();
        auto_run_ready_target_desc_names_the_real_c64_idle_loop_range();
        auto_run_ready_with_no_snapshot_is_never_ready();
    }

    fn cpc_tape_sequence_sends_ctrl_small_enter_then_small_enter() {
        let actions: Vec<_> = auto_run_actions(AutoRunProfile::CpcTape)
            .into_iter()
            .collect();

        let mut cursor = 0usize;
        assert_eq!(actions[cursor], (host(KeyCode::ControlLeft), true));
        cursor += 1;

        for _ in 0..=CPC_TAPE_KEY_HOLD_REPEATS {
            assert_eq!(actions[cursor], (host(KeyCode::NumpadEnter), true));
            cursor += 1;
        }
        assert_eq!(actions[cursor], (host(KeyCode::NumpadEnter), false));
        cursor += 1;

        assert_eq!(actions[cursor], (host(KeyCode::ControlLeft), false));
        cursor += 1;

        for _ in 0..=CPC_TAPE_KEY_HOLD_REPEATS {
            assert_eq!(actions[cursor], (host(KeyCode::NumpadEnter), true));
            cursor += 1;
        }
        assert_eq!(actions[cursor], (host(KeyCode::NumpadEnter), false));
        cursor += 1;

        assert_eq!(cursor, actions.len());
        assert!(
            !actions.iter().any(|(key, _)| *key == host(KeyCode::Enter)),
            "CPC tape autorun must use the small Enter key (NumpadEnter), not Return"
        );
    }

    fn cpc_disk_sequence_keeps_single_enter_after_run_disc() {
        let actions: Vec<_> = auto_run_actions(AutoRunProfile::CpcDisk)
            .into_iter()
            .collect();
        let enter_presses = actions
            .iter()
            .filter(|(key, pressed)| *pressed && *key == host(KeyCode::Enter))
            .count();

        assert_eq!(enter_presses, 1);
    }

    fn cpc_tape_followup_actions_keep_using_small_enter() {
        let actions: Vec<_> = cpc_tape_followup_actions().into_iter().collect();
        let enter_presses = actions
            .iter()
            .filter(|(key, pressed)| *pressed && *key == host(KeyCode::Enter))
            .count();
        let numpad_enter_presses = actions
            .iter()
            .filter(|(key, pressed)| *pressed && *key == host(KeyCode::NumpadEnter))
            .count();

        assert_eq!(enter_presses, 0, "follow-up must not use Return");
        assert!(
            numpad_enter_presses > 0,
            "follow-up must send small Enter as the any-key action"
        );
    }

    fn c64_load_sequence_types_load_star_8_1_using_the_named_asterisk_key() {
        let actions: Vec<_> = auto_run_actions(AutoRunProfile::C64Load)
            .into_iter()
            .collect();

        assert!(
            actions
                .iter()
                .any(|(key, pressed)| *pressed && *key == AutoRunKey::Named("Asterisk")),
            "must type the C64's own dedicated Asterisk key for the '*' wildcard"
        );
        let enter_presses = actions
            .iter()
            .filter(|(key, pressed)| *pressed && *key == host(KeyCode::Enter))
            .count();
        assert_eq!(
            enter_presses, 1,
            "LOAD\"*\",8,1 is one statement, one Enter"
        );
    }

    fn c128_profiles_type_run_star_or_run_and_wait_for_their_own_idle_loop() {
        let keys = |profile| {
            auto_run_actions(profile)
                .into_iter()
                .filter(|(_, pressed)| *pressed)
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        let disk = keys(AutoRunProfile::C128Disk);
        assert!(disk.contains(&AutoRunKey::Named("Asterisk")));
        assert_eq!(
            disk.iter().filter(|k| **k == host(KeyCode::Enter)).count(),
            1
        );
        assert_eq!(
            keys(AutoRunProfile::C128Run),
            [KeyCode::KeyR, KeyCode::KeyU, KeyCode::KeyN, KeyCode::Enter].map(host)
        );
        assert!(auto_run_needs_readiness_wait(AutoRunProfile::C128Disk));
        // C128 mode idles in the editor, C64 mode in the KERNAL.
        assert_ne!(
            auto_run_ready_target_desc(AutoRunProfile::C128Run),
            auto_run_ready_target_desc(AutoRunProfile::C128C64Disk)
        );
        // The C64-mode disk types LOAD first and RUN only as the follow-up.
        assert!(
            AutoRunState::new(AutoRunProfile::C128C64Disk)
                .followup_delay
                .is_some()
        );
    }

    fn c64_run_sequence_and_load_followup_both_type_bare_run() {
        for actions in [
            auto_run_actions(AutoRunProfile::C64Run)
                .into_iter()
                .collect::<Vec<_>>(),
            c64_run_followup_actions().into_iter().collect::<Vec<_>>(),
        ] {
            assert_eq!(
                actions
                    .iter()
                    .filter(|(key, pressed)| *pressed && *key == host(KeyCode::Enter))
                    .count(),
                1
            );
            assert!(
                !actions
                    .iter()
                    .any(|(key, _)| *key == AutoRunKey::Named("Asterisk")),
                "a bare RUN must never type the wildcard key"
            );
        }
    }

    fn c64_load_profile_enables_a_short_delayed_followup_run_and_c64_run_does_not() {
        let load_state = AutoRunState::new(AutoRunProfile::C64Load);
        assert!(load_state.followup_delay.is_some());
        assert!(!load_state.followup_actions.is_empty());

        let run_state = AutoRunState::new(AutoRunProfile::C64Run);
        assert!(run_state.followup_delay.is_none());
        assert!(run_state.followup_actions.is_empty());
    }
    /// Merged (every check kept): `c64_load_sequence_types_load_star_8_1_using_the_named_asterisk_key`, `c128_profiles_type_run_star_or_run_and_wait_for_their_own_idle_loop`, `c64_run_sequence_and_load_followup_both_type_bare_run`, `c64_load_profile_enables_a_short_delayed_followup_run_and_c64_run_does_not`.
    #[test]
    fn c64_c128_auto_run_sequences() {
        c64_load_sequence_types_load_star_8_1_using_the_named_asterisk_key();
        c128_profiles_type_run_star_or_run_and_wait_for_their_own_idle_loop();
        c64_run_sequence_and_load_followup_both_type_bare_run();
        c64_load_profile_enables_a_short_delayed_followup_run_and_c64_run_does_not();
    }

    fn cpc_tape_profile_enables_delayed_followup_phase() {
        let state = AutoRunState::new(AutoRunProfile::CpcTape);
        assert!(state.followup_delay.is_some());
        assert!(
            !state.followup_actions.is_empty(),
            "CPC tape profile should queue delayed follow-up keys"
        );

        let disk_state = AutoRunState::new(AutoRunProfile::CpcDisk);
        assert!(disk_state.followup_delay.is_none());
        assert!(disk_state.followup_actions.is_empty());
    }
    /// Merged (every check kept): `cpc_tape_sequence_sends_ctrl_small_enter_then_small_enter`, `cpc_disk_sequence_keeps_single_enter_after_run_disc`, `cpc_tape_followup_actions_keep_using_small_enter`, `cpc_tape_profile_enables_delayed_followup_phase`.
    #[test]
    fn cpc_auto_run_sequences() {
        cpc_tape_sequence_sends_ctrl_small_enter_then_small_enter();
        cpc_disk_sequence_keeps_single_enter_after_run_disc();
        cpc_tape_followup_actions_keep_using_small_enter();
        cpc_tape_profile_enables_delayed_followup_phase();
    }
}
