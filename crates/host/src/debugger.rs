//! Shared vocabulary the emu thread (`emu_thread.rs`) and the debugger
//! runtime threads speak -- owned by neither, same reasoning as
//! `any_machine.rs` being a shared type both `main.rs` and `gui/mod.rs` import.
//! `gui/mod.rs` import. Mirrors two patterns `emu_thread.rs` already
//! established: `AudioQueue`/`FrameBuffer`/`DebugSnapshotHandle`'s
//! `Arc<Mutex<T>>` one-way-published-state handoff, and `input_tx`'s
//! one-way `mpsc` command channel.

use machine::Addr;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::input::KeyCode;
use adapter_api::{
    BitmapExplorerDefaults, BitmapPaletteColor, ChipSnapshot, CpuFamily, PortHitInfo, PortWatchSpec,
};

use crate::adapter_bridge::HostedMachine;
use crate::debug_timeline::{Event, Timeline};
/// One-way commands from debugger runtime threads into the emu thread,
/// drained with `try_recv()` at the top of every `emu_thread::tick` call
/// before stepping -- mirrors `EmuThreadHandle::input_tx`'s existing shape
/// exactly. Every variant is small and owned (no borrows) so it can cross
/// threads freely.
#[derive(Debug)]
pub enum DebuggerCommand {
    Pause,
    Resume,
    ResetMachine,
    KeyEvent {
        key: String,
        pressed: bool,
    },
    /// Execute exactly one instruction, then return to `Paused`. Silently
    /// ignored by `DebuggerLink::drain_commands` if the machine isn't
    /// currently paused -- stepping only makes sense from a stopped state.
    StepInstruction,
    /// Execute one instruction with step-over semantics: if the current
    /// instruction is a call-like control transfer (`CALL`/`RST`), keep
    /// running until the post-instruction fallthrough address is reached (or
    /// another breakpoint fires first).
    StepOverInstruction,
    /// Step to the next source line (`--source-info`): into calls, or over them when `over`.
    StepLine {
        over: bool,
    },
    /// Run until the current subroutine returns: the first return instruction that runs at call depth 0 (calls made on the
    /// way are counted, so their returns do not stop it). A breakpoint or a port hit stops it earlier.
    StepOut,
    /// Run to the end of the frame the machine is in (the next time it reports a frame end), then pause again.
    FrameStep,
    /// Run until the program counter reaches `addr` ("run to cursor"), then pause again. A breakpoint stops it earlier.
    RunToAddress {
        addr: Addr,
    },
    /// Restore the previous debugger-captured machine state (one instruction
    /// of reverse-stepping history).
    BackstepInstruction,
    /// Go back to the latest earlier point where a breakpoint would have stopped the machine.
    ReverseContinue,
    SetPc(Addr),
    SetRegister {
        name: String,
        value: u64,
    },
    SetBreakpoint {
        addr: Addr,
    },
    SetBreakpointCondition {
        addr: Addr,
        condition: Option<String>,
    },
    ClearBreakpoint(Addr),
    /// Removes every breakpoint at once -- the "Clear breakpoints" toolbar
    /// button, same idea as `ClearBreakpoint` but for the whole set.
    ClearAllBreakpoints,
    /// Adds one watch expression (if not empty and under the configured cap).
    AddWatch(String),
    RemoveWatch(usize),
    ClearWatches,
    /// All bytes land atomically within one `drain_commands` pass -- an
    /// assembled instruction is 1-4 bytes, and poking them one command at a
    /// time would risk the emu thread ticking between two single-byte
    /// pokes, leaving memory briefly holding half an instruction.
    Poke {
        addr: Addr,
        bytes: Vec<u8>,
    },
    /// Reply channel carries the real success/failure of the write (unlike
    /// `Poke`, which is fire-and-forget) -- `write_memory_space` delegates
    /// entirely to the machine adapter's own `MachineCommand::WriteMemory`
    /// handler to decide whether the requested bank/space is supported, so
    /// this needs a way to report a genuine rejection back to the caller
    /// rather than silently ack-ing a write that never actually landed.
    PokeBank {
        bank: u8,
        addr: Addr,
        bytes: Vec<u8>,
        reply: Sender<Result<(), String>>,
    },
    /// Reuses `Machine::load_state` (the existing save-state mechanism) --
    /// these bytes are exactly what that method already expects, no new
    /// format.
    LoadState(Vec<u8>),
    /// Reuses the hosted machine's snapshot loader -- `extension` is the
    /// lowercase, no-dot extension it already expects (e.g. "z80", "sna", "p", "p81").
    LoadSnapshot {
        extension: String,
        bytes: Vec<u8>,
    },
    /// Changes which memory range `DebuggerState.memory` covers going
    /// forward -- see that field's own doc comment for why this exists.
    SetMemoryWindow {
        addr: Addr,
        len: u32,
    },
    /// Scrolls the disassembly panel to start at `addr` instead of
    /// following `pc` -- lets the UI browse code away from where execution
    /// currently is (e.g. to set a breakpoint further down) without losing
    /// track of the real PC, same "independent scroll window" idea as
    /// `SetMemoryWindow`. Cleared by `FollowPc` ("Back to PC" button).
    SetDisassemblyWindow(Addr),
    /// Resumes following `pc` for the disassembly panel -- undoes
    /// `SetDisassemblyWindow`.
    FollowPc,
    /// How many lines `publish` disassembles per tick, replacing the fixed
    /// default -- the browser measures how many rows actually fit in the
    /// disassembly panel's current height and sends that, so a taller
    /// window shows more code instead of leaving blank space below a
    /// fixed-size list. Clamped server-side (see `MAX_DISASSEMBLY_LINES`).
    SetDisassemblyLineCount(u16),
    ResetTimingPartial,
    GetTimingCounters(Sender<DebuggerTimingCounters>),
    /// Whatever the machine adapter's generic `chip_id: "overlay"` snapshot
    /// currently carries, verbatim -- no fixed field-name expectations, see
    /// `HostedMachine::overlay_diagnostic_snapshot`'s own doc comment. Not
    /// CPC-specific despite feeding ZRCP's `get-paging-state` command and
    /// `--debug`'s diagnostic log -- any machine's `"overlay"` chip answers
    /// it (mirrors `adapter_api::DebuggerHostCommand::GetOverlaySnapshot`,
    /// renamed from `GetCpcIoSnapshot` alongside this).
    GetOverlaySnapshot(Sender<Option<ChipSnapshot>>),
    /// One-shot reply channel: the debugger's HTTP route handler waits briefly
    /// (bounded by a timeout on its own side) for `Machine::save_state`'s
    /// bytes back. The only genuine request/response pair in this module.
    SaveState(Sender<Vec<u8>>),
    /// Same one-shot-reply shape as `SaveState`: reads `len` raw bytes
    /// starting at `addr` (wrapping past `0xFFFF`) straight off
    /// `Machine::read_memory`, no interpretation. Backs the Bitmap Explorer
    /// tab -- unlike `SetMemoryWindow`'s small, continuously-republished hex
    /// page, this is a one-shot pull of a caller-chosen (and potentially
    /// much larger, e.g. a whole sprite sheet) span, decoded into pixels on
    /// the browser side, not here.
    ReadMemory {
        addr: Addr,
        len: u32,
        reply: Sender<Vec<u8>>,
    },
    /// A dump by `crate::dump::Request`'s words (`registers`, `list`, `[SPACE@]START:LEN`), answered as text.
    Dump {
        what: String,
        reply: Sender<Result<String, String>>,
    },
    /// Same shape as `SaveState`, for hosted-machine snapshot saving.
    SaveSnapshot(String, Sender<Result<Vec<u8>, String>>),
    /// Assemble one Z80 instruction and poke bytes into memory. Text is the
    /// instruction mnemonic (e.g. "LD A,5"). Reply channel sends assembled
    /// bytes on success or error message on failure.
    Assemble {
        addr: Addr,
        text: String,
        reply: Sender<Result<Vec<u8>, String>>,
    },
    /// `OUT (port),value` on the machine's I/O bus (ZRCP `write-port`).
    /// Replies with an error for a machine that has no I/O-port space.
    WritePort {
        port: u16,
        value: u8,
        reply: Sender<Result<(), String>>,
    },
    /// Adds/replaces (keyed by `port`+`mask`) a port breakpoint, or removes it
    /// when neither direction is set. Replies with an error for a machine
    /// that has no I/O-port space.
    SetPortBreakpoint {
        port: u16,
        mask: u16,
        on_read: bool,
        on_write: bool,
        reply: Sender<Result<(), String>>,
    },
    ClearPortBreakpoints {
        reply: Sender<Result<(), String>>,
    },
    /// Stop after the instruction that changes or reads a byte of `addr..addr + len` in the primary CPU's memory (`on`), or
    /// no longer. A change is seen by comparing the bytes after every instruction: a write of the value that is already
    /// there does not stop. A read is what the CPU's bus reports (`adapter_api::reads`), without the instruction's own bytes.
    SetMemoryWatch {
        addr: Addr,
        len: u32,
        kind: WatchKind,
        on: bool,
        reply: Sender<Result<(), String>>,
    },
    /// The machine's CPUs, the primary one first; empty for a machine that lists none.
    ListCpus(Sender<Vec<adapter_api::CpuInfo>>),
    /// A debug command for the machine as it is (one CPU's registers or memory). Not for commands that run it.
    Machine {
        command: adapter_api::DebugCommand,
        reply: Sender<Result<adapter_api::DebugResponse, String>>,
    },
    /// Run this many frames, then pause (a breakpoint or a port hit ends the run early).
    RunFrames(u32),
    /// Answered once the state shows everything sent before it: at once after the next publish, or with `until_stopped`
    /// only when the machine is paused with nothing left to do. The answer says why it stopped, and where.
    Wait {
        until_stopped: bool,
        reply: Sender<String>,
    },
    /// A scripted action (`--at`), performed by whoever drives the link (it needs the host's media state).
    Do {
        action: crate::scripted::Action,
        reply: Sender<Result<String, String>>,
    },
    /// Hide or show layers of the picture (`HostedMachine::change_layers`), if a change is given; answers with a line for each layer.
    Layers {
        change: Option<String>,
        reply: Sender<Result<String, String>>,
    },
    /// Write the machine's register writes to `path` (`--log-writes`); `None` stops.
    LogWrites {
        chips: Vec<String>,
        path: Option<String>,
        reply: Sender<Result<(), String>>,
    },
    /// End the program.
    Quit,
}

pub use crate::debuggers::api::{MemoryHit, WatchKind};

/// The most bytes all memory watches cover: every one is read after every instruction.
const MAX_WATCHED_BYTES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebuggerTimingCounters {
    pub total_cycles: u64,
    pub partial_cycles: u64,
}

pub type DebuggerCommandSender = Sender<DebuggerCommand>;

/// Run/pause state, mirrored into `DebuggerState.mode` for the HTTP poller.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    Running,
    Paused,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct BreakpointDetail {
    pub addr: Addr,
    pub condition: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct WatchValue {
    pub expr: String,
    pub display: String,
    pub value: Option<u64>,
    pub is_true: Option<bool>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct InstructionHistoryEntry {
    pub before_pc: Addr,
    pub after_pc: Addr,
    pub text: String,
}

/// Outbound state the HTTP server thread polls to build its JSON response --
/// exactly the same `Arc<Mutex<T>>`-refreshed-once-per-tick shape as
/// `emu_thread::DebugSnapshotHandle`, just carrying more fields. Refreshed
/// every tick regardless of run state, so a paused/stepped/poked view
/// updates immediately without needing a real step to happen first.
///
/// `memory`/`memory_addr` deliberately never cover the full 64KB address
/// space -- only whatever range `DebuggerCommand::SetMemoryWindow` last
/// requested (a small window, e.g. a hex-grid page) -- so a debugger that
/// isn't scrolled anywhere near where the emulator is stepping doesn't pay
/// for a full-address-space copy every tick.
pub struct DebuggerState {
    pub mode: RunMode,
    pub registers: Vec<(&'static str, u64)>,
    pub halted: bool,
    pub pc: Addr,
    /// Width in bits of the primary CPU address space (16 for every 8-bit machine);
    /// the browser wraps and pads addresses to it.
    pub addr_bits: u8,
    pub memory_addr: Addr,
    pub memory: Vec<u8>,
    pub breakpoints: Vec<Addr>,
    pub breakpoint_details: Vec<BreakpointDetail>,
    pub last_break: Option<Addr>,
    pub watches: Vec<WatchValue>,
    pub history: Vec<InstructionHistoryEntry>,
    pub reverse_depth: usize,
    pub last_event: Option<String>,
    /// Disassembly of a fixed number of instructions starting at `pc` --
    /// computed here (not in debugger web routes) since only the emu thread has
    /// `Machine::read_memory` access.
    /// (addr, raw bytes, mnemonic text) per line.
    pub disassembly: Vec<(Addr, Vec<u8>, String)>,
    /// Whether the disassembly panel is currently following `pc` (`true`,
    /// the default) or parked at an address the UI scrolled to via
    /// `SetDisassemblyWindow` (`false`) -- lets the UI grey out/show its
    /// own "Back to PC" affordance correctly.
    pub bitmap_palette: Vec<BitmapPaletteColor>,
    pub bitmap_defaults: Option<BitmapExplorerDefaults>,
    pub following_pc: bool,
    pub port_breakpoints: Vec<PortWatchSpec>,
    pub last_port_hit: Option<PortHitInfo>,
    /// The memory change that stopped the machine, the same way.
    pub last_memory_hit: Option<MemoryHit>,
    /// `file:line` of the source line at the PC (`--source-info`).
    pub source_line: Option<String>,
}

impl DebuggerState {
    fn initial() -> Self {
        Self {
            mode: RunMode::Running,
            registers: Vec::new(),
            halted: false,
            pc: 0,
            addr_bits: 16,
            memory_addr: 0,
            memory: Vec::new(),
            breakpoints: Vec::new(),
            breakpoint_details: Vec::new(),
            last_break: None,
            watches: Vec::new(),
            history: Vec::new(),
            reverse_depth: 0,
            last_event: None,
            disassembly: Vec::new(),
            following_pc: true,
            bitmap_palette: Vec::new(),
            bitmap_defaults: None,
            port_breakpoints: Vec::new(),
            last_port_hit: None,
            last_memory_hit: None,
            source_line: None,
        }
    }
}

pub type DebuggerStateHandle = Arc<Mutex<DebuggerState>>;

/// Default line count before the browser has measured and requested a real
/// value via `SetDisassemblyLineCount` -- enough to fill a typical panel
/// without needless per-tick work before that first measurement lands.
const DEFAULT_DISASSEMBLY_LINES: u16 = 24;

/// Upper bound on `SetDisassemblyLineCount` -- each line costs a few memory
/// reads plus a disassemble call inside the machine adapter, so an
/// unbounded value from a misbehaving/malicious client could turn every
/// tick's publish into unbounded work; no real window needs more than this
/// many disassembly rows at once.
const MAX_DISASSEMBLY_LINES: u16 = 200;

const MAX_WATCHES: usize = 32;
const MAX_WATCH_EXPR_LEN: usize = 128;
const MAX_HISTORY_ENTRIES: usize = 512;
const MAX_PUBLISHED_HISTORY_ENTRIES: usize = 64;
const STEP_OVER_MAX_INSTRUCTIONS: usize = 200_000;
/// Limits of the longer paused-mode runs: step out, frame step and run to cursor.
const RUN_MAX_INSTRUCTIONS: usize = 5_000_000;
/// The most instructions (or step-overs) one source-line step runs before it gives up.
const STEP_LINE_MAX_STEPS: usize = 100_000;

/// Everything `emu_thread::tick` needs to support the debugger, bundled as
/// one `Option` (in `emu_thread.rs`) so the entire feature collapses to a
/// single `None` branch when no debugger was requested -- no separate
/// "is enabled" flag to keep in sync with whether the channel/state exist.
pub struct DebuggerLink {
    commands: Receiver<DebuggerCommand>,
    state: DebuggerStateHandle,
    // Emu-thread-local, never shared/locked -- only this thread ever reads
    // or writes these, unlike `state` above.
    mode: RunMode,
    breakpoints: BTreeMap<Addr, Option<String>>,
    memory_window: (Addr, u32),
    /// Address width of the primary space, asked of the machine on the first `publish`
    /// (0 = not asked yet).
    addr_bits: u8,
    pending_step: bool,
    pending_step_over: bool,
    pending_step_line: Option<bool>,
    pending_backstep: bool,
    pending_reverse_continue: bool,
    pending_step_out: bool,
    pending_frame_step: bool,
    pending_run_to: Option<Addr>,
    /// `None` = disassembly follows `pc` every tick (the default). `Some`
    /// = parked at that address by `SetDisassemblyWindow`, until `FollowPc`
    /// clears it back to `None`.
    disassembly_addr: Option<Addr>,
    /// How many lines `publish` disassembles -- see `SetDisassemblyLineCount`.
    disassembly_lines: u16,
    /// Reverse debugging: checkpoints and the log of what reached the machine (see `debug_timeline`).
    timeline: Timeline,
    /// Human-readable executed instruction log.
    history: VecDeque<InstructionHistoryEntry>,
    watches: Vec<String>,
    /// Port (`IN`/`OUT`) breakpoints, mirrored into the machine's own watch
    /// list whenever they change.
    port_breakpoints: Vec<PortWatchSpec>,
    /// A port breakpoint hit taken during a debugger-driven step, waiting to
    /// be reported.
    port_hit: Option<PortHitInfo>,
    /// The hit that is currently the reason for being stopped (published).
    last_port_hit: Option<PortHitInfo>,
    /// Watched memory: where, and the bytes as they were after the last instruction.
    memory_watches: Vec<MemoryWatch>,
    /// Where the instruction being run started, noted while reads are watched.
    read_from: Option<Addr>,
    memory_hit: Option<MemoryHit>,
    last_memory_hit: Option<MemoryHit>,
    last_break: Option<Addr>,
    last_event: Option<String>,
    total_cycles: u64,
    partial_cycles: u64,
    /// Frames `RunFrames` still has to run.
    frames_left: Option<u32>,
    /// Frames run while running freely.
    frames: u64,
    waiters: Vec<(bool, Sender<String>)>,
    actions: VecDeque<PendingAction>,
    quit: Arc<std::sync::atomic::AtomicBool>,
}

/// A `Do` command waiting for its performer.
pub type PendingAction = (crate::scripted::Action, Sender<Result<String, String>>);

impl DebuggerLink {
    pub fn new(commands: Receiver<DebuggerCommand>, state: DebuggerStateHandle) -> Self {
        Self {
            commands,
            state,
            mode: RunMode::Running,
            breakpoints: BTreeMap::new(),
            memory_window: (0, 0),
            addr_bits: 0,
            pending_step: false,
            pending_step_over: false,
            pending_step_line: None,
            pending_backstep: false,
            pending_reverse_continue: false,
            pending_step_out: false,
            pending_frame_step: false,
            pending_run_to: None,
            disassembly_addr: None,
            disassembly_lines: DEFAULT_DISASSEMBLY_LINES,
            timeline: Timeline::new(),
            history: VecDeque::new(),
            watches: Vec::new(),
            port_breakpoints: Vec::new(),
            port_hit: None,
            last_port_hit: None,
            memory_watches: Vec::new(),
            read_from: None,
            memory_hit: None,
            last_memory_hit: None,
            last_break: None,
            last_event: None,
            total_cycles: 0,
            partial_cycles: 0,
            frames_left: None,
            frames: 0,
            waiters: Vec::new(),
            actions: VecDeque::new(),
            quit: Arc::default(),
        }
    }

    /// Starts stopped (a headless session: the machine moves only when told to).
    pub fn start_paused(&mut self) {
        self.mode = RunMode::Paused;
        self.last_event = Some("paused".to_string());
    }

    /// Set once a debugger has asked to end the program.
    pub fn quit_flag(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.quit.clone()
    }

    pub fn take_action(&mut self) -> Option<PendingAction> {
        self.actions.pop_front()
    }

    /// Runs the one paused-mode request that is waiting (a step, a run to somewhere, a step back), if any.
    pub fn execute_pending(&mut self, m: &mut HostedMachine) -> bool {
        // why the machine stops, unless what runs next says otherwise
        if self.has_pending() {
            self.last_event = Some("stepped".to_string());
        }
        if self.take_pending_backstep() {
            self.execute_backstep_instruction(m);
        } else if self.take_pending_reverse_continue() {
            self.execute_reverse_continue(m);
        } else if self.take_pending_step_out() {
            self.execute_step_out(m);
        } else if self.take_pending_frame_step() {
            self.execute_frame_step(m);
        } else if let Some(target) = self.take_pending_run_to() {
            self.execute_run_to(m, target);
        } else if let Some(over) = self.take_pending_step_line() {
            self.execute_step_line(m, over);
        } else if self.take_pending_step_over() {
            self.execute_step_over_instruction(m);
        } else if self.take_pending_step() {
            self.execute_step_instruction(m);
        } else {
            return false;
        }
        true
    }

    /// Called after every frame run freely.
    pub fn frame_done(&mut self) {
        if self.mode != RunMode::Running {
            return;
        }
        self.frames += 1;
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 {
                self.frames_left = None;
                self.mode = RunMode::Paused;
                self.last_event = Some("frames run".to_string());
            }
        }
    }

    fn has_pending(&self) -> bool {
        self.pending_step
            || self.pending_step_over
            || self.pending_step_line.is_some()
            || self.pending_backstep
            || self.pending_reverse_continue
            || self.pending_step_out
            || self.pending_frame_step
            || self.pending_run_to.is_some()
    }

    /// Answers the `Wait`s that are due; call after `publish`.
    pub fn answer_waiters(&mut self, machine: &HostedMachine) {
        if self.waiters.is_empty() {
            return;
        }
        let stopped = self.mode == RunMode::Paused && !self.has_pending();
        if stopped {
            self.frames_left = None;
        }
        let pc = machine.pc();
        let why = match (&self.last_port_hit, &self.last_memory_hit) {
            (Some(hit), _) => format_port_hit(hit),
            (None, Some(hit)) => format_memory_hit(hit),
            _ if self.last_break == Some(pc) => "breakpoint".to_string(),
            _ => self.last_event.clone().unwrap_or_default(),
        };
        let line = format!(
            "{}\t{why}\tpc=0x{pc:04X}\tframe={}",
            if self.mode == RunMode::Paused {
                "paused"
            } else {
                "running"
            },
            self.frames
        );
        self.waiters.retain(|(until_stopped, reply)| {
            if *until_stopped && !stopped {
                return true;
            }
            let _ = reply.send(line.clone());
            false
        });
    }

    /// `name<TAB>on|off` for each layer of the picture, after `change`.
    fn layers(machine: &mut HostedMachine, change: Option<&str>) -> Result<String, String> {
        if let Some(change) = change {
            machine.change_layers(change)?;
        }
        let state = |shown| if shown { "on" } else { "off" };
        Ok(machine
            .layers()?
            .iter()
            .map(|(name, shown)| format!("{name}\t{}", state(*shown)))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    fn log_writes(
        machine: &mut HostedMachine,
        chips: &[String],
        path: Option<String>,
    ) -> Result<(), String> {
        match path {
            None => machine.stop_write_log(),
            Some(path) => {
                // a wrong chip name leaves no file behind
                machine.debug(adapter_api::DebugCommand::SetWriteLog {
                    chips: chips.to_vec(),
                })?;
                let file = std::fs::File::create(&path)
                    .map_err(|e| format!("could not write {path}: {e}"))?;
                machine.start_write_log(chips, Box::new(file))
            }
        }
    }

    pub fn new_handle() -> DebuggerStateHandle {
        Arc::new(Mutex::new(DebuggerState::initial()))
    }

    pub fn is_paused(&self) -> bool {
        self.mode == RunMode::Paused
    }

    pub fn record_cycles(&mut self, cycles: u64) {
        self.total_cycles = self.total_cycles.saturating_add(cycles);
        self.partial_cycles = self.partial_cycles.saturating_add(cycles);
    }

    pub fn take_pending_step(&mut self) -> bool {
        let was_pending = self.pending_step;
        self.pending_step = false;
        was_pending
    }

    pub fn take_pending_step_over(&mut self) -> bool {
        let was_pending = self.pending_step_over;
        self.pending_step_over = false;
        was_pending
    }

    /// `Some(over)` when a source-line step is waiting.
    pub fn take_pending_step_line(&mut self) -> Option<bool> {
        self.pending_step_line.take()
    }

    pub fn take_pending_step_out(&mut self) -> bool {
        std::mem::take(&mut self.pending_step_out)
    }

    pub fn take_pending_frame_step(&mut self) -> bool {
        std::mem::take(&mut self.pending_frame_step)
    }

    pub fn take_pending_run_to(&mut self) -> Option<Addr> {
        self.pending_run_to.take()
    }

    pub fn take_pending_reverse_continue(&mut self) -> bool {
        std::mem::take(&mut self.pending_reverse_continue)
    }

    pub fn take_pending_backstep(&mut self) -> bool {
        let was_pending = self.pending_backstep;
        self.pending_backstep = false;
        was_pending
    }

    fn rebase_memory_watches(&mut self, machine: &HostedMachine) {
        for MemoryWatch { addr, bytes, .. } in &mut self.memory_watches {
            for (i, byte) in bytes.iter_mut().enumerate() {
                *byte = machine.read_memory(addr.wrapping_add(i as u64));
            }
        }
    }

    fn watches_reads(&self) -> bool {
        self.memory_watches
            .iter()
            .any(|w| w.kind != WatchKind::Write)
    }

    /// Before an instruction: from here on the reads are the program's.
    fn before_watched_step(&mut self, machine: &HostedMachine) {
        self.read_from = self.watches_reads().then(|| machine.pc());
        adapter_api::reads::take();
    }

    /// Compares the watched memory with what it was after the last instruction, and asks what the instruction read.
    fn check_memory_watches(&mut self, machine: &HostedMachine) {
        for watch in &mut self.memory_watches {
            let kind = watch.kind;
            if kind == WatchKind::Read {
                continue;
            }
            for (i, old) in watch.bytes.iter_mut().enumerate() {
                let address = watch.addr.wrapping_add(i as u64);
                let new = machine.read_memory(address);
                if new != *old {
                    self.memory_hit.get_or_insert(MemoryHit {
                        address,
                        old: *old,
                        new,
                        kind,
                        read: false,
                    });
                    *old = new;
                }
            }
        }
        let Some(from) = self.read_from.take() else {
            return;
        };
        let reads = adapter_api::reads::take();
        if reads.is_empty() || self.memory_hit.is_some() {
            return;
        }
        // an 8-bit CPU fetches its instructions like data, some with the byte behind a short one
        let own = disassemble_one(machine, from).1.max(1) as u64 + 1;
        let hit = reads
            .into_iter()
            .filter(|a| a.wrapping_sub(from) >= own)
            .find_map(|address| {
                let watch = self.memory_watches.iter().find(|w| {
                    w.kind != WatchKind::Write
                        && address.wrapping_sub(w.addr) < w.bytes.len() as u64
                })?;
                Some((address, watch.kind))
            });
        if let Some((address, kind)) = hit {
            let value = machine.read_memory(address);
            self.memory_hit = Some(MemoryHit {
                address,
                old: value,
                new: value,
                kind,
                read: true,
            });
        }
    }

    fn set_memory_watch(
        &mut self,
        machine: &HostedMachine,
        addr: Addr,
        len: u32,
        kind: WatchKind,
        on: bool,
    ) -> Result<(), String> {
        let len = len as usize;
        let same = |w: &MemoryWatch| w.addr == addr && w.bytes.len() == len && w.kind == kind;
        if !on {
            self.memory_watches.retain(|w| !same(w));
        } else if !self.memory_watches.iter().any(same) {
            let watched: usize = self.memory_watches.iter().map(|w| w.bytes.len()).sum();
            if len == 0 || watched.saturating_add(len) > MAX_WATCHED_BYTES {
                return Err(format!(
                    "at most {MAX_WATCHED_BYTES} bytes of memory can be watched"
                ));
            }
            self.memory_watches.push(MemoryWatch {
                addr,
                kind,
                bytes: vec![0; len],
            });
            self.rebase_memory_watches(machine);
        }
        let reads = self
            .memory_watches
            .iter()
            .filter(|w| w.kind != WatchKind::Write);
        adapter_api::reads::watch(reads.map(|w| (w.addr, w.bytes.len() as u32)).collect());
        Ok(())
    }

    /// Drains every pending command -- called once at the top of `tick`,
    /// mirroring the existing `input_rx.try_recv()` drain loop exactly.
    pub fn drain_commands(&mut self, machine: &mut HostedMachine) {
        let mut any = false;
        while let Ok(cmd) = self.commands.try_recv() {
            any = true;
            match cmd {
                DebuggerCommand::SetMemoryWatch {
                    addr,
                    len,
                    kind,
                    on,
                    reply,
                } => {
                    let _ = reply.send(self.set_memory_watch(machine, addr, len, kind, on));
                }
                DebuggerCommand::ListCpus(reply) => {
                    let _ = reply.send(machine.cpus());
                }
                DebuggerCommand::Machine { command, reply } => {
                    let _ = reply.send(machine.debug(command));
                }
                DebuggerCommand::RunFrames(frames) => {
                    self.frames_left = (frames > 0).then_some(frames);
                    self.mode = if frames > 0 {
                        RunMode::Running
                    } else {
                        RunMode::Paused
                    };
                    self.history.clear();
                    self.last_break = None;
                    self.last_port_hit = None;
                    self.last_memory_hit = None;
                    self.last_event = Some("running".to_string());
                }
                DebuggerCommand::Wait {
                    until_stopped,
                    reply,
                } => self.waiters.push((until_stopped, reply)),
                DebuggerCommand::Do { action, reply } => self.actions.push_back((action, reply)),
                DebuggerCommand::Layers { change, reply } => {
                    let _ = reply.send(Self::layers(machine, change.as_deref()));
                }
                DebuggerCommand::LogWrites { chips, path, reply } => {
                    let _ = reply.send(Self::log_writes(machine, &chips, path));
                }
                DebuggerCommand::Quit => {
                    self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
                    self.frames_left = None;
                    self.mode = RunMode::Paused;
                }
                DebuggerCommand::Pause => {
                    self.frames_left = None;
                    self.mode = RunMode::Paused;
                    self.last_event = Some("paused".to_string());
                }
                DebuggerCommand::Resume => {
                    self.frames_left = None;
                    self.mode = RunMode::Running;
                    self.history.clear();
                    self.last_break = None;
                    self.last_port_hit = None;
                    self.last_memory_hit = None;
                    self.last_event = Some("running".to_string());
                }
                DebuggerCommand::ResetMachine => {
                    machine.reset();
                    self.timeline.clear();
                    self.history.clear();
                    self.last_break = None;
                    self.last_event = Some("reset".to_string());
                }
                DebuggerCommand::KeyEvent { key, pressed } => match parse_debugger_keycode(&key) {
                    Some(code) => {
                        machine.key_event(code, pressed);
                        self.timeline.log(Event::Key {
                            name: format!("{code:?}"),
                            pressed,
                        });
                    }
                    None => {
                        self.last_event =
                            Some(format!("unknown key for debugger key event: {key}"));
                    }
                },
                DebuggerCommand::StepInstruction => {
                    if self.mode == RunMode::Paused {
                        self.pending_step = true;
                    }
                }
                DebuggerCommand::StepOverInstruction => {
                    if self.mode == RunMode::Paused {
                        self.pending_step_over = true;
                    }
                }
                DebuggerCommand::StepLine { over } => {
                    if self.mode == RunMode::Paused {
                        self.pending_step_line = Some(over);
                    }
                }
                DebuggerCommand::StepOut => {
                    if self.mode == RunMode::Paused {
                        self.pending_step_out = true;
                    }
                }
                DebuggerCommand::FrameStep => {
                    if self.mode == RunMode::Paused {
                        self.pending_frame_step = true;
                    }
                }
                DebuggerCommand::RunToAddress { addr } => {
                    if self.mode == RunMode::Paused {
                        self.pending_run_to = Some(addr);
                    }
                }
                DebuggerCommand::BackstepInstruction => {
                    if self.mode == RunMode::Paused {
                        self.pending_backstep = true;
                    }
                }
                DebuggerCommand::ReverseContinue => {
                    if self.mode == RunMode::Paused {
                        self.pending_reverse_continue = true;
                    }
                }
                DebuggerCommand::SetBreakpoint { addr } => {
                    self.breakpoints.insert(addr, None);
                }
                DebuggerCommand::SetBreakpointCondition { addr, condition } => {
                    self.breakpoints
                        .insert(addr, normalize_optional_text(condition));
                }
                DebuggerCommand::ClearBreakpoint(addr) => {
                    self.breakpoints.remove(&addr);
                }
                DebuggerCommand::ClearAllBreakpoints => {
                    self.breakpoints.clear();
                }
                DebuggerCommand::AddWatch(expr) => {
                    if self.watches.len() >= MAX_WATCHES {
                        self.last_event = Some(format!("watch limit reached ({MAX_WATCHES})"));
                        continue;
                    }
                    if let Some(expr) = normalize_watch_expression(expr) {
                        self.watches.push(expr);
                    }
                }
                DebuggerCommand::RemoveWatch(index) => {
                    if index < self.watches.len() {
                        self.watches.remove(index);
                    }
                }
                DebuggerCommand::ClearWatches => {
                    self.watches.clear();
                }
                DebuggerCommand::SetPc(addr) => {
                    machine.set_pc(addr);
                    self.timeline.log(Event::SetPc(addr));
                    self.last_break = None;
                }
                DebuggerCommand::SetRegister { name, value } => {
                    if let Err(err) = machine.set_register(&name, value) {
                        self.last_event = Some(format!("set-register failed for {name}: {err}"));
                    } else {
                        self.timeline.log(Event::SetRegister { name, value });
                        self.last_break = None;
                    }
                }
                DebuggerCommand::Poke { addr, bytes } => {
                    machine.load(addr, &bytes);
                    self.timeline.log(Event::Poke { addr, bytes });
                }
                DebuggerCommand::PokeBank {
                    bank,
                    addr,
                    bytes,
                    reply,
                } => {
                    // Not a logged event: a replay could not repeat it.
                    self.timeline.clear();
                    let result =
                        machine.write_memory_space(addr, &bytes, Some(format!("ram-bank:{bank}")));
                    if let Err(ref error) = result {
                        self.last_event = Some(format!("banked poke failed: {error}"));
                    }
                    let _ = reply.send(result);
                }
                DebuggerCommand::LoadState(bytes) => match machine.load_state(&bytes) {
                    Ok(()) => {
                        self.timeline.clear();
                        self.history.clear();
                        self.last_break = None;
                    }
                    Err(e) => {
                        self.last_event = Some(format!("load-state failed: {e}"));
                    }
                },
                DebuggerCommand::LoadSnapshot { extension, bytes } => {
                    match machine.apply_snapshot(&extension, &bytes) {
                        Ok(()) => {
                            self.timeline.clear();
                            self.history.clear();
                            self.last_break = None;
                        }
                        Err(e) => {
                            self.last_event = Some(format!("load-snapshot failed: {e}"));
                        }
                    }
                }
                DebuggerCommand::SetMemoryWindow { addr, len } => {
                    self.memory_window = (addr, len);
                }
                DebuggerCommand::SetDisassemblyWindow(addr) => {
                    self.disassembly_addr = Some(addr);
                }
                DebuggerCommand::FollowPc => {
                    self.disassembly_addr = None;
                }
                DebuggerCommand::SetDisassemblyLineCount(count) => {
                    self.disassembly_lines = count.clamp(1, MAX_DISASSEMBLY_LINES);
                }
                DebuggerCommand::ResetTimingPartial => {
                    self.partial_cycles = 0;
                }
                DebuggerCommand::GetTimingCounters(reply) => {
                    let _ = reply.send(DebuggerTimingCounters {
                        total_cycles: self.total_cycles,
                        partial_cycles: self.partial_cycles,
                    });
                }
                DebuggerCommand::GetOverlaySnapshot(reply) => {
                    let _ = reply.send(machine.overlay_diagnostic_snapshot());
                }
                DebuggerCommand::SaveState(reply) => {
                    let _ = reply.send(machine.save_state());
                }
                DebuggerCommand::ReadMemory { addr, len, reply } => {
                    let bytes = (0..len)
                        .map(|i| machine.read_memory(addr.wrapping_add(u64::from(i))))
                        .collect();
                    let _ = reply.send(bytes);
                }
                DebuggerCommand::Dump { what, reply } => {
                    let text = crate::dump::Request::parse(&what)
                        .and_then(|request| crate::dump::run(machine, &request));
                    let _ = reply.send(text);
                }
                DebuggerCommand::SaveSnapshot(extension, reply) => {
                    let _ = reply.send(machine.save_snapshot(&extension));
                }
                DebuggerCommand::WritePort { port, value, reply } => {
                    self.timeline.clear();
                    let _ = reply.send(machine.write_port(port, value));
                }
                DebuggerCommand::SetPortBreakpoint {
                    port,
                    mask,
                    on_read,
                    on_write,
                    reply,
                } => {
                    let mut updated = self.port_breakpoints.clone();
                    updated.retain(|w| !(w.port == port && w.mask == mask));
                    if on_read || on_write {
                        updated.push(PortWatchSpec {
                            port,
                            mask,
                            on_read,
                            on_write,
                        });
                    }
                    let _ = reply.send(self.apply_port_breakpoints(machine, updated));
                }
                DebuggerCommand::ClearPortBreakpoints { reply } => {
                    let _ = reply.send(self.apply_port_breakpoints(machine, Vec::new()));
                }
                DebuggerCommand::Assemble { addr, text, reply } => {
                    match assemble_with_symbols(
                        &machine.cpu_family(),
                        machine.machine_id(),
                        &text,
                        addr,
                    ) {
                        Ok(bytes) => {
                            machine.load(addr, &bytes);
                            self.timeline.log(Event::Poke {
                                addr,
                                bytes: bytes.clone(),
                            });
                            let _ = reply.send(Ok(bytes));
                        }
                        Err(e) => {
                            let _ = reply.send(Err(e));
                        }
                    }
                }
            }
        }
        if any {
            // whatever the commands did to memory (a poke, a loaded state) is not the program's doing
            self.rebase_memory_watches(machine);
        }
    }

    /// Handles debugger-controlled single-step execution from paused mode.
    pub fn execute_step_instruction(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        let outcome = self.step_once(machine);
        self.last_break = None;
        self.report_watch_hit();
        outcome.cycles
    }

    /// Handles debugger-controlled step-over execution from paused mode.
    pub fn execute_step_over_instruction(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        let mut total_cycles: u64 = 0;
        let outcome = self.step_once(machine);
        total_cycles = total_cycles.saturating_add(outcome.cycles);
        if self.report_watch_hit() {
            return total_cycles;
        }
        let fallthrough_pc = outcome.before_pc.wrapping_add(outcome.consumed as u64);
        if !is_step_over_candidate(&outcome.text) || outcome.after_pc == fallthrough_pc {
            self.last_break = None;
            return total_cycles;
        }

        for _ in 0..STEP_OVER_MAX_INSTRUCTIONS {
            if machine.pc() == fallthrough_pc {
                self.last_break = None;
                return total_cycles;
            }
            if let Some(hit) = self.breakpoint_hit_at_pc(machine) {
                self.last_break = Some(hit);
                return total_cycles;
            }
            let outcome = self.step_once(machine);
            total_cycles = total_cycles.saturating_add(outcome.cycles);
            if self.report_watch_hit() {
                return total_cycles;
            }
            if machine.pc() == fallthrough_pc {
                self.last_break = None;
                return total_cycles;
            }
        }

        self.last_event = Some(format!(
            "step-over limit ({STEP_OVER_MAX_INSTRUCTIONS}) reached before 0x{fallthrough_pc:04X}"
        ));
        total_cycles
    }

    /// Runs until the subroutine the program is in returns (see `DebuggerCommand::StepOut`).
    pub fn execute_step_out(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        let mut total: u64 = 0;
        let mut depth: i64 = 0;
        for _ in 0..RUN_MAX_INSTRUCTIONS {
            let outcome = self.step_once(machine);
            total = total.saturating_add(outcome.cycles);
            if self.report_watch_hit() {
                return total;
            }
            let fallthrough = outcome.before_pc.wrapping_add(outcome.consumed as u64);
            if is_step_over_candidate(&outcome.text) && outcome.after_pc != fallthrough {
                depth += 1;
            } else if is_return(&outcome.text) {
                depth -= 1;
                if depth < 0 {
                    self.last_break = None;
                    self.last_event = Some(format!("returned to 0x{:04X}", outcome.after_pc));
                    return total;
                }
            }
            if let Some(hit) = self.breakpoint_hit_at_pc(machine) {
                self.last_break = Some(hit);
                return total;
            }
        }
        self.last_event = Some(format!("step-out limit ({RUN_MAX_INSTRUCTIONS}) reached"));
        total
    }

    /// Runs to the end of the current frame (the machine's own frame-end report), then stays paused.
    pub fn execute_frame_step(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        let mut total: u64 = 0;
        let _ = machine.take_frame_end();
        for _ in 0..RUN_MAX_INSTRUCTIONS {
            let outcome = self.step_once(machine);
            total = total.saturating_add(outcome.cycles);
            if self.report_watch_hit() {
                return total;
            }
            if machine.take_frame_end() {
                self.last_break = None;
                self.last_event = Some("frame stepped".to_string());
                return total;
            }
            if let Some(hit) = self.breakpoint_hit_at_pc(machine) {
                self.last_break = Some(hit);
                return total;
            }
        }
        self.last_event = Some(format!("frame-step limit ({RUN_MAX_INSTRUCTIONS}) reached"));
        total
    }

    /// Runs until the program counter is `target` (run to cursor), then stays paused.
    pub fn execute_run_to(&mut self, machine: &mut HostedMachine, target: Addr) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        let mut total: u64 = 0;
        for _ in 0..RUN_MAX_INSTRUCTIONS {
            let outcome = self.step_once(machine);
            total = total.saturating_add(outcome.cycles);
            if self.report_watch_hit() {
                return total;
            }
            if machine.pc() == target {
                self.last_break = None;
                self.last_event = Some(format!("reached 0x{target:04X}"));
                return total;
            }
            if let Some(hit) = self.breakpoint_hit_at_pc(machine) {
                self.last_break = Some(hit);
                return total;
            }
        }
        self.last_event = Some(format!(
            "run-to limit ({RUN_MAX_INSTRUCTIONS}) reached before 0x{target:04X}"
        ));
        total
    }

    /// Steps until the source line changes (`--source-info`): with `over`, calls count as part of their line. Without debug
    /// information, or at an address it has no line for, it is one instruction. A breakpoint or a port hit stops it.
    pub fn execute_step_line(&mut self, machine: &mut HostedMachine, over: bool) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        crate::debug_source::locate(&|a| machine.read_memory(Addr::from(a)));
        let start_pc = machine.pc();
        let start = crate::debug_source::line_at(start_pc);
        let mut total: u64 = 0;
        for _ in 0..STEP_LINE_MAX_STEPS {
            total = total.saturating_add(if over {
                self.execute_step_over_instruction(machine)
            } else {
                self.execute_step_instruction(machine)
            });
            let Some(start) = &start else { break };
            if self.last_break.is_some()
                || self.last_port_hit.is_some()
                || self.last_memory_hit.is_some()
            {
                break;
            }
            let pc = machine.pc();
            match crate::debug_source::line_at(pc) {
                // moved to another line, or back to the start of this one (a loop)
                Some(now) if now != *start || pc == start_pc => break,
                Some(_) => {}
                // between lines (generated code, data): keep going to the next line
                None => {}
            }
        }
        if let Some((file, line)) = crate::debug_source::line_at(machine.pc()) {
            self.last_event = Some(format!("at {file}:{line}"));
        }
        total
    }

    /// Steps back one instruction: restores the newest checkpoint and replays to just before the last instruction.
    pub fn execute_backstep_instruction(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        match self.timeline.back(machine, 1) {
            Ok(()) => {
                let _ = self.history.pop_back();
                self.last_break = None;
                self.last_port_hit = None;
            }
            Err(e) => {
                self.last_event = Some(format!("backstep failed: {e}"));
            }
        }
        0
    }

    /// Reverse-continue: back to the latest earlier instruction at which a breakpoint (with its condition) would stop.
    pub fn execute_reverse_continue(&mut self, machine: &mut HostedMachine) -> u64 {
        if self.mode != RunMode::Paused {
            return 0;
        }
        if self.breakpoints.is_empty() {
            self.last_event = Some("reverse-continue needs a breakpoint".to_string());
            return 0;
        }
        let breakpoints = self.breakpoints.clone();
        let mut hit = |m: &HostedMachine| match breakpoints.get(&m.pc()) {
            None => false,
            Some(None) => true,
            Some(Some(condition)) => {
                evaluate_condition(m, &m.registers(), condition).unwrap_or(false)
            }
        };
        match self.timeline.back_until(machine, &mut hit) {
            Ok(()) => {
                self.history.clear();
                self.last_port_hit = None;
                let pc = machine.pc();
                self.last_break = Some(pc);
                self.last_event = Some(format!("went back to the breakpoint at 0x{pc:04X}"));
            }
            Err(e) => self.last_event = Some(format!("reverse-continue failed: {e}")),
        }
        0
    }

    /// What a frame run by the debugger starts with: the frame interrupt, logged so a replay repeats it.
    pub fn begin_frame(&mut self, machine: &mut HostedMachine) {
        machine::Machine::request_interrupt(machine);
        self.timeline.log(Event::Interrupt);
    }

    /// Called before every instruction the debugger lets the machine run while it is running free.
    pub fn before_running_step(&mut self, machine: &HostedMachine) {
        self.timeline.before_step(machine);
        self.before_watched_step(machine);
    }

    /// A key event the window delivered to the machine, logged for replay.
    pub fn note_key(&mut self, name: &str, pressed: bool) {
        self.timeline.log(Event::Key {
            name: name.to_string(),
            pressed,
        });
    }

    /// Something reached the machine that a replay cannot repeat (a mouse event, a hotkey command): the timeline ends.
    pub fn note_untracked_input(&mut self) {
        self.timeline.clear();
    }

    /// Running-mode post-instruction breakpoint check.
    pub fn on_post_step_running(&mut self, machine: &HostedMachine) -> bool {
        if self.mode != RunMode::Running {
            return false;
        }
        if !self.port_breakpoints.is_empty() {
            self.port_hit = machine.take_port_hit();
        }
        self.check_memory_watches(machine);
        if self.report_watch_hit() {
            self.mode = RunMode::Paused;
            return true;
        }
        if let Some(hit) = self.breakpoint_hit_at_pc(machine) {
            self.mode = RunMode::Paused;
            self.last_break = Some(hit);
            return true;
        }
        false
    }

    /// Refreshes the shared `DebuggerState` from `machine`'s current
    /// values -- called every tick regardless of run mode. The disassembly
    /// comes from the machine adapter (`HostedMachine::disassemble`), so any
    /// CPU an adapter can decode shows up correctly.
    pub fn publish(&mut self, machine: &HostedMachine) {
        if self.addr_bits == 0 {
            self.addr_bits = machine.address_bits();
        }
        if self.mode == RunMode::Paused {
            crate::debug_source::locate(&|a| machine.read_memory(Addr::from(a)));
        }
        let (addr, len) = self.memory_window;
        let memory = (0..len)
            .map(|i| machine.read_memory(addr.wrapping_add(u64::from(i))))
            .collect();

        let start = self.disassembly_addr.unwrap_or_else(|| machine.pc());
        let disassembly = disassembly_window(machine, start, self.disassembly_lines);

        let registers = machine.registers();
        let watches = self
            .watches
            .iter()
            .map(|expr| evaluate_watch(machine, &registers, expr))
            .collect();

        let breakpoints: Vec<Addr> = self.breakpoints.keys().copied().collect();
        let breakpoint_details = self
            .breakpoints
            .iter()
            .map(|(addr, condition)| BreakpointDetail {
                addr: *addr,
                condition: condition.clone(),
            })
            .collect();
        let history_skip = self
            .history
            .len()
            .saturating_sub(MAX_PUBLISHED_HISTORY_ENTRIES);
        let history = self.history.iter().skip(history_skip).cloned().collect();

        *self.state.lock().unwrap() = DebuggerState {
            mode: self.mode,
            registers,
            halted: machine.halted(),
            pc: machine.pc(),
            addr_bits: self.addr_bits,
            memory_addr: addr,
            memory,
            breakpoints,
            breakpoint_details,
            last_break: self.last_break,
            watches,
            history,
            reverse_depth: usize::try_from(self.timeline.depth()).unwrap_or(usize::MAX),
            last_event: self.last_event.clone(),
            disassembly,
            following_pc: self.disassembly_addr.is_none(),
            bitmap_palette: machine.metadata().bitmap_palette.clone(),
            bitmap_defaults: machine.metadata().bitmap_defaults,
            port_breakpoints: self.port_breakpoints.clone(),
            last_port_hit: self.last_port_hit,
            last_memory_hit: self.last_memory_hit,
            source_line: crate::debug_source::line_at(machine.pc())
                .map(|(file, line)| format!("{file}:{line}")),
        };
    }

    /// Installs `updated` as the port breakpoint list, in the machine first so
    /// a machine with no port space (the C64) refuses it and the host's own
    /// list stays truthful.
    fn apply_port_breakpoints(
        &mut self,
        machine: &HostedMachine,
        updated: Vec<PortWatchSpec>,
    ) -> Result<(), String> {
        // Nothing set and nothing to set: succeed without involving the
        // machine, so clearing on a machine with no port space isn't an error.
        if updated.is_empty() && self.port_breakpoints.is_empty() {
            return Ok(());
        }
        machine.set_port_watches(&updated)?;
        self.port_breakpoints = updated;
        self.port_hit = None;
        Ok(())
    }

    /// Turns a pending port or memory hit into the visible "why we stopped" event.
    /// Returns whether there was one.
    fn report_watch_hit(&mut self) -> bool {
        let memory = self.memory_hit.take();
        let Some(hit) = self.port_hit.take() else {
            let Some(hit) = memory else {
                return false;
            };
            self.last_event = Some(format_memory_hit(&hit));
            self.last_break = None;
            self.last_memory_hit = Some(hit);
            return true;
        };
        self.last_event = Some(format_port_hit(&hit));
        self.last_break = None;
        self.last_port_hit = Some(hit);
        true
    }

    fn step_once(&mut self, machine: &mut HostedMachine) -> StepOutcome {
        self.last_port_hit = None;
        self.last_memory_hit = None;
        self.timeline.before_step(machine);
        let before_pc = machine.pc();
        let (text, consumed) = disassemble_one(machine, before_pc);
        self.before_watched_step(machine);
        let cycles = machine.step() as u64;
        self.record_cycles(cycles);
        if !self.port_breakpoints.is_empty() {
            self.port_hit = machine.take_port_hit();
        }
        self.check_memory_watches(machine);
        let after_pc = machine.pc();
        self.push_history_entry(InstructionHistoryEntry {
            before_pc,
            after_pc,
            text: text.clone(),
        });
        StepOutcome {
            before_pc,
            after_pc,
            consumed,
            cycles,
            text,
        }
    }

    fn push_history_entry(&mut self, entry: InstructionHistoryEntry) {
        if self.history.len() == MAX_HISTORY_ENTRIES {
            let _ = self.history.pop_front();
        }
        self.history.push_back(entry);
    }

    fn breakpoint_hit_at_pc(&mut self, machine: &HostedMachine) -> Option<Addr> {
        let pc = machine.pc();
        let condition = self.breakpoints.get(&pc).cloned()?;
        let Some(condition) = condition else {
            return Some(pc);
        };
        let registers = machine.registers();
        match evaluate_condition(machine, &registers, &condition) {
            Ok(true) => Some(pc),
            Ok(false) => None,
            Err(e) => {
                self.last_event = Some(format!("invalid breakpoint condition at 0x{pc:04X}: {e}"));
                None
            }
        }
    }
}

/// `OUT (0x7F00),0x8D` / `IN (0xF400) -> 0xFF` -- how a port breakpoint hit is
/// reported to the debugger UIs.
pub fn format_port_hit(hit: &PortHitInfo) -> String {
    if hit.write {
        format!(
            "port breakpoint: OUT (0x{:04X}),0x{:02X}",
            hit.port, hit.value
        )
    } else {
        format!(
            "port breakpoint: IN (0x{:04X}) -> 0x{:02X}",
            hit.port, hit.value
        )
    }
}

/// One watched range and, for the kinds that look at changes, what it held after the last instruction.
struct MemoryWatch {
    addr: Addr,
    kind: WatchKind,
    bytes: Vec<u8>,
}

/// `memory watch: 0x6000 0x00 -> 0x2A`, `memory watch: 0x6000 read (0x2A)`.
pub fn format_memory_hit(hit: &MemoryHit) -> String {
    if hit.read {
        return format!(
            "memory watch: 0x{:04X} read (0x{:02X})",
            hit.address, hit.new
        );
    }
    format!(
        "memory watch: 0x{:04X} 0x{:02X} -> 0x{:02X}",
        hit.address, hit.old, hit.new
    )
}

struct StepOutcome {
    before_pc: Addr,
    after_pc: Addr,
    consumed: usize,
    cycles: u64,
    text: String,
}

/// `lines` disassembled instructions from `start`, decoded by the machine adapter (it knows which CPU
/// is running). If the adapter cannot answer, each byte shows as a `DB` line instead of leaving the
/// view empty.
fn disassembly_window(
    machine: &HostedMachine,
    start: Addr,
    lines: u16,
) -> Vec<(Addr, Vec<u8>, String)> {
    let family = machine.cpu_family();
    let symbols = crate::debug_symbols::table_for(machine.machine_id());
    match machine.disassemble(Some(start), lines) {
        Ok(decoded) if !decoded.is_empty() => decoded
            .into_iter()
            .map(|line| {
                let text = present_text(&family, line.address, &line.bytes, line.text);
                let text = symbols.annotate(&text);
                (line.address, line.bytes, text)
            })
            .collect(),
        _ => {
            let mut cursor = start;
            (0..lines)
                .map(|_| {
                    let byte = machine.read_memory(cursor);
                    let line = (cursor, vec![byte], format!("DB ${byte:02X}"));
                    cursor = cursor.wrapping_add(1);
                    line
                })
                .collect()
        }
    }
}

/// The adapter's text, with a Z80 `JR`/`DJNZ` shown as its absolute target (the 6502 disassembler
/// already does this for branches) so every CPU reads alike and a target can be named by a symbol.
fn present_text(family: &CpuFamily, address: Addr, bytes: &[u8], text: String) -> String {
    match family {
        CpuFamily::Z80 if bytes.len() == 2 => {
            z80::disassemble::disassemble_at(bytes, address as u16).0
        }
        _ => text,
    }
}

/// The text and length of the instruction at `addr`.
fn disassemble_one(machine: &HostedMachine, addr: Addr) -> (String, usize) {
    match disassembly_window(machine, addr, 1).into_iter().next() {
        Some((_, bytes, text)) => (text, bytes.len().max(1)),
        None => (String::from("DB $00"), 1),
    }
}

/// Assembles one instruction for the CPU that is running. The assemblers live with their CPU cores;
/// the host only picks one by the machine's reported CPU family.
/// `assemble_for` after names from the machine's symbol tables (built-ins and `--symbols` files) are replaced by their addresses:
/// `JSR CHROUT` on a C64, `CALL LD_BYTES` on a Spectrum.
fn assemble_with_symbols(
    family: &CpuFamily,
    machine_id: &str,
    text: &str,
    addr: Addr,
) -> Result<Vec<u8>, String> {
    let prefix = if *family == CpuFamily::Z80 { "0x" } else { "$" };
    let text = crate::debug_symbols::table_for(machine_id).substitute(text, prefix);
    assemble_for(family, &text, addr)
}

fn assemble_for(family: &CpuFamily, text: &str, addr: Addr) -> Result<Vec<u8>, String> {
    match family {
        CpuFamily::Z80 => z80::disassemble::assemble_one_at(text, addr as u16),
        CpuFamily::Mos6502 => mos6502::disassemble::assemble_one(text, addr as u16),
        CpuFamily::M68k => Err("no assembler for the 68000 CPU yet".to_string()),
        CpuFamily::Other(name) => Err(format!("no assembler for the {name} CPU")),
    }
}

fn is_step_over_candidate(text: &str) -> bool {
    let upper = text.trim_start().to_ascii_uppercase();
    // Z80 CALL/RST, 6502/68000 JSR, 68000/HuC6280 BSR, 65816 JSL, 68000 TRAP (a system call returns after it)
    ["CALL", "RST", "JSR", "BSR", "JSL", "TRAP"]
        .iter()
        .any(|m| upper.starts_with(m))
}

fn is_return(text: &str) -> bool {
    let upper = text.trim_start().to_ascii_uppercase();
    // Z80 RET/RETI/RETN, 6502/65816/SPC700 RTS/RTI/RTL/RET, 68000 RTS/RTR/RTE
    ["RET", "RTS", "RTI", "RTL", "RTR", "RTE"]
        .iter()
        .any(|m| upper.starts_with(m))
}

fn normalize_optional_text(value: Option<String>) -> Option<String> {
    value.and_then(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn normalize_watch_expression(expression: String) -> Option<String> {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut normalized = trimmed.to_string();
    if normalized.len() > MAX_WATCH_EXPR_LEN {
        normalized.truncate(MAX_WATCH_EXPR_LEN);
    }
    Some(normalized)
}

fn evaluate_watch(
    machine: &HostedMachine,
    registers: &[(&'static str, u64)],
    expr: &str,
) -> WatchValue {
    match split_condition(expr) {
        Some((lhs, op, rhs)) => match (
            evaluate_numeric(machine, registers, lhs),
            evaluate_numeric(machine, registers, rhs),
        ) {
            (Ok(a), Ok(b)) => {
                let is_true = apply_comparison(a, b, op);
                WatchValue {
                    expr: expr.to_string(),
                    display: format!("{is_true} ({a:#X} {op} {b:#X})"),
                    value: None,
                    is_true: Some(is_true),
                    error: None,
                }
            }
            (Err(e), _) | (_, Err(e)) => WatchValue {
                expr: expr.to_string(),
                display: format!("error: {e}"),
                value: None,
                is_true: None,
                error: Some(e),
            },
        },
        None => match evaluate_numeric(machine, registers, expr) {
            Ok(value) => WatchValue {
                expr: expr.to_string(),
                display: format!("{value:#X} ({value})"),
                value: Some(value),
                is_true: None,
                error: None,
            },
            Err(e) => WatchValue {
                expr: expr.to_string(),
                display: format!("error: {e}"),
                value: None,
                is_true: None,
                error: Some(e),
            },
        },
    }
}

fn evaluate_condition(
    machine: &HostedMachine,
    registers: &[(&'static str, u64)],
    expr: &str,
) -> Result<bool, String> {
    match split_condition(expr) {
        Some((lhs, op, rhs)) => {
            let a = evaluate_numeric(machine, registers, lhs)?;
            let b = evaluate_numeric(machine, registers, rhs)?;
            Ok(apply_comparison(a, b, op))
        }
        None => Ok(evaluate_numeric(machine, registers, expr)? != 0),
    }
}

fn evaluate_numeric(
    machine: &HostedMachine,
    registers: &[(&'static str, u64)],
    expr: &str,
) -> Result<u64, String> {
    let expr = expr.trim();
    if expr.is_empty() {
        return Err("empty expression".to_string());
    }
    if let Some(inner) = expr.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let addr = evaluate_numeric(machine, registers, inner)?;
        return Ok(machine.read_memory(addr) as u64);
    }
    if let Some(value) = parse_number(expr) {
        return Ok(value);
    }
    if expr.eq_ignore_ascii_case("pc") {
        return Ok(machine.pc());
    }
    if let Some((_, value)) = registers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(expr))
    {
        return Ok(*value);
    }
    Err(format!("unknown symbol `{expr}`"))
}

fn parse_number(token: &str) -> Option<u64> {
    if let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        return u64::from_str_radix(hex, 16).ok();
    }
    if let Some(hex) = token.strip_prefix('$') {
        return u64::from_str_radix(hex, 16).ok();
    }
    token.parse::<u64>().ok()
}

fn split_condition(expr: &str) -> Option<(&str, &'static str, &str)> {
    const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
    OPS.iter().find_map(|op| {
        expr.find(op).map(|idx| {
            let lhs = &expr[..idx];
            let rhs = &expr[idx + op.len()..];
            (lhs, *op, rhs)
        })
    })
}

fn apply_comparison(lhs: u64, rhs: u64, op: &str) -> bool {
    match op {
        "==" => lhs == rhs,
        "!=" => lhs != rhs,
        ">=" => lhs >= rhs,
        "<=" => lhs <= rhs,
        ">" => lhs > rhs,
        "<" => lhs < rhs,
        _ => false,
    }
}

fn parse_debugger_keycode(name: &str) -> Option<KeyCode> {
    let normalized = name.trim().to_ascii_uppercase();
    let key = normalized.strip_prefix("KEY").unwrap_or(&normalized);
    let digit = normalized.strip_prefix("DIGIT");
    if let Some(d) = digit {
        return match d {
            "0" => Some(KeyCode::Digit0),
            "1" => Some(KeyCode::Digit1),
            "2" => Some(KeyCode::Digit2),
            "3" => Some(KeyCode::Digit3),
            "4" => Some(KeyCode::Digit4),
            "5" => Some(KeyCode::Digit5),
            "6" => Some(KeyCode::Digit6),
            "7" => Some(KeyCode::Digit7),
            "8" => Some(KeyCode::Digit8),
            "9" => Some(KeyCode::Digit9),
            _ => None,
        };
    }
    match key {
        "A" => Some(KeyCode::KeyA),
        "B" => Some(KeyCode::KeyB),
        "C" => Some(KeyCode::KeyC),
        "D" => Some(KeyCode::KeyD),
        "E" => Some(KeyCode::KeyE),
        "F" => Some(KeyCode::KeyF),
        "G" => Some(KeyCode::KeyG),
        "H" => Some(KeyCode::KeyH),
        "I" => Some(KeyCode::KeyI),
        "J" => Some(KeyCode::KeyJ),
        "K" => Some(KeyCode::KeyK),
        "L" => Some(KeyCode::KeyL),
        "M" => Some(KeyCode::KeyM),
        "N" => Some(KeyCode::KeyN),
        "O" => Some(KeyCode::KeyO),
        "P" => Some(KeyCode::KeyP),
        "Q" => Some(KeyCode::KeyQ),
        "R" => Some(KeyCode::KeyR),
        "S" => Some(KeyCode::KeyS),
        "T" => Some(KeyCode::KeyT),
        "U" => Some(KeyCode::KeyU),
        "V" => Some(KeyCode::KeyV),
        "W" => Some(KeyCode::KeyW),
        "X" => Some(KeyCode::KeyX),
        "Y" => Some(KeyCode::KeyY),
        "Z" => Some(KeyCode::KeyZ),
        "SPACE" => Some(KeyCode::Space),
        "ENTER" | "RETURN" => Some(KeyCode::Enter),
        "TAB" => Some(KeyCode::Tab),
        "BACKSPACE" => Some(KeyCode::Backspace),
        "DELETE" | "DEL" => Some(KeyCode::Delete),
        "HOME" => Some(KeyCode::Home),
        "END" => Some(KeyCode::End),
        "ESC" | "ESCAPE" => Some(KeyCode::Escape),
        "PAGEUP" => Some(KeyCode::PageUp),
        "PAGEDOWN" => Some(KeyCode::PageDown),
        "SHIFT" | "SHIFTLEFT" => Some(KeyCode::ShiftLeft),
        "SHIFTRIGHT" => Some(KeyCode::ShiftRight),
        "CONTROL" | "CTRL" | "CONTROLLEFT" | "CTRLLEFT" => Some(KeyCode::ControlLeft),
        "CONTROLRIGHT" | "CTRLRIGHT" => Some(KeyCode::ControlRight),
        "ALT" | "ALTLEFT" => Some(KeyCode::AltLeft),
        "ALTRIGHT" => Some(KeyCode::AltRight),
        "METALEFT" | "WINKEYLEFT" => Some(KeyCode::SuperLeft),
        "METARIGHT" | "WINKEYRIGHT" => Some(KeyCode::SuperRight),
        "CAPSLOCK" => Some(KeyCode::CapsLock),
        "COMMA" => Some(KeyCode::Comma),
        "PERIOD" | "DOT" => Some(KeyCode::Period),
        "SEMICOLON" => Some(KeyCode::Semicolon),
        "QUOTE" | "APOSTROPHE" => Some(KeyCode::Quote),
        "MINUS" => Some(KeyCode::Minus),
        "EQUAL" | "EQUALS" => Some(KeyCode::Equal),
        "SLASH" => Some(KeyCode::Slash),
        "BACKSLASH" => Some(KeyCode::Backslash),
        "BRACKETLEFT" => Some(KeyCode::BracketLeft),
        "BRACKETRIGHT" => Some(KeyCode::BracketRight),
        "BACKQUOTE" | "GRAVE" => Some(KeyCode::Backquote),
        "F1" => Some(KeyCode::F1),
        "F2" => Some(KeyCode::F2),
        "F3" => Some(KeyCode::F3),
        "F4" => Some(KeyCode::F4),
        "F5" => Some(KeyCode::F5),
        "F6" => Some(KeyCode::F6),
        "F7" => Some(KeyCode::F7),
        "F8" => Some(KeyCode::F8),
        "F9" => Some(KeyCode::F9),
        "F10" => Some(KeyCode::F10),
        "F11" => Some(KeyCode::F11),
        "F12" => Some(KeyCode::F12),
        "ARROWUP" | "UP" => Some(KeyCode::ArrowUp),
        "ARROWDOWN" | "DOWN" => Some(KeyCode::ArrowDown),
        "ARROWLEFT" | "LEFT" => Some(KeyCode::ArrowLeft),
        "ARROWRIGHT" | "RIGHT" => Some(KeyCode::ArrowRight),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        assemble_for, assemble_with_symbols, disassemble_one, disassembly_window,
        is_step_over_candidate, parse_debugger_keycode, present_text,
    };
    use crate::input::KeyCode;
    use adapter_api::{CpuFamily, MachineCreateRequest};

    fn stub_machine() -> crate::adapter_bridge::HostedMachine {
        crate::adapter_bridge::create_hosted_machine(MachineCreateRequest {
            machine_id: "stub-machine".to_string(),
            region: Some("pal".to_string()),
            roms: Vec::new(),
            options: Vec::new(),
        })
        .expect("the bundled stub machine")
    }

    /// After a free run (nothing was single-stepped) the debugger can still step back, one instruction at a time and
    /// across a checkpoint boundary, and a pause-and-step forward then lands on the same state again.
    #[test]
    fn stepping_back_works_after_free_running() {
        let mut machine = stub_machine();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut dbg = super::DebuggerLink::new(rx, super::DebuggerLink::new_handle());
        dbg.begin_frame(&mut machine);
        for _ in 0..60_000 {
            dbg.before_running_step(&machine);
            machine.step();
        }
        let ran = machine.pc();
        tx.send(super::DebuggerCommand::Pause).unwrap();
        dbg.drain_commands(&mut machine);
        dbg.execute_backstep_instruction(&mut machine);
        assert_eq!(machine.pc(), ran - 1);
        for i in 2..=20_000u64 {
            tx.send(super::DebuggerCommand::BackstepInstruction)
                .unwrap();
            dbg.drain_commands(&mut machine);
            assert!(dbg.take_pending_backstep());
            dbg.execute_backstep_instruction(&mut machine);
            assert_eq!(machine.pc(), ran - i, "{i} instructions back");
        }
        dbg.execute_step_instruction(&mut machine);
        assert_eq!(machine.pc(), ran - 19_999);
    }

    #[test]
    fn a_memory_watch_stops_on_a_change_by_the_program_but_not_by_the_debugger() {
        let mut machine = stub_machine();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut dbg = super::DebuggerLink::new(rx, super::DebuggerLink::new_handle());
        let set = |dbg: &mut super::DebuggerLink, machine: &mut _, len, on| {
            let (reply, answer) = std::sync::mpsc::channel();
            let addr = 0x4000;
            tx.send(super::DebuggerCommand::SetMemoryWatch {
                addr,
                len,
                kind: super::WatchKind::Write,
                on,
                reply,
            })
            .unwrap();
            dbg.drain_commands(machine);
            answer.recv().unwrap()
        };
        assert!(set(&mut dbg, &mut machine, 0, true).is_err());
        assert!(set(&mut dbg, &mut machine, 257, true).is_err());
        set(&mut dbg, &mut machine, 2, true).unwrap();
        machine.load(0x4001, &[7]);
        // any command moves the starting point
        tx.send(super::DebuggerCommand::Pause).unwrap();
        dbg.drain_commands(&mut machine);
        dbg.check_memory_watches(&machine);
        assert!(!dbg.report_watch_hit());
        machine.load(0x4001, &[9]);
        machine.load(0x4002, &[9]);
        dbg.check_memory_watches(&machine);
        assert!(dbg.report_watch_hit());
        let hit = dbg.last_memory_hit.unwrap();
        assert_eq!((hit.address, hit.old, hit.new), (0x4001, 7, 9));
        set(&mut dbg, &mut machine, 2, false).unwrap();
        machine.load(0x4001, &[1]);
        dbg.check_memory_watches(&machine);
        assert!(!dbg.report_watch_hit());
    }

    #[test]
    fn a_read_watch_ignores_the_instruction_s_own_bytes() {
        use super::WatchKind::{Access, Read, Write};
        let mut machine = stub_machine();
        let (_tx, rx) = std::sync::mpsc::channel();
        let mut dbg = super::DebuggerLink::new(rx, super::DebuggerLink::new_handle());
        let pc = machine.pc();
        let step = |dbg: &mut super::DebuggerLink, machine: &_, reads: &[u64]| {
            // read before the instruction, by nobody the watch is about
            adapter_api::reads::note(0x4000, 1, 0xFFFF);
            dbg.before_watched_step(machine);
            for &a in reads {
                adapter_api::reads::note(a as u32, 1, 0xFFFF);
            }
            dbg.check_memory_watches(machine);
            dbg.report_watch_hit().then(|| dbg.last_memory_hit.unwrap())
        };
        dbg.set_memory_watch(&machine, 0x4000, 2, Read, true)
            .unwrap();
        dbg.set_memory_watch(&machine, pc, 1, Read, true).unwrap();
        assert!(step(&mut dbg, &machine, &[pc, 0x3FFF, 0x4002]).is_none());
        let hit = step(&mut dbg, &machine, &[pc, 0x4001]).unwrap();
        assert_eq!((hit.address, hit.kind, hit.read), (0x4001, Read, true));
        // a read watch does not see a change, an access watch does
        machine.load(0x4001, &[9]);
        assert!(step(&mut dbg, &machine, &[]).is_none());
        dbg.set_memory_watch(&machine, 0x4000, 2, Read, false)
            .unwrap();
        dbg.set_memory_watch(&machine, 0x4000, 2, Access, true)
            .unwrap();
        machine.load(0x4001, &[8]);
        let hit = step(&mut dbg, &machine, &[]).unwrap();
        assert_eq!((hit.new, hit.kind, hit.read), (8, Access, false));
        assert!(step(&mut dbg, &machine, &[0x4000]).unwrap().read);
        dbg.set_memory_watch(&machine, 0x4000, 2, Access, false)
            .unwrap();
        dbg.set_memory_watch(&machine, 0x4000, 2, Write, true)
            .unwrap();
        assert!(step(&mut dbg, &machine, &[0x4000]).is_none());
    }

    /// Reverse-continue goes back to where a breakpoint would have stopped the machine, and says so when there is none.
    #[test]
    fn reverse_continue_goes_back_to_the_breakpoint() {
        let mut machine = stub_machine();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut dbg = super::DebuggerLink::new(rx, super::DebuggerLink::new_handle());
        let start = machine.pc();
        dbg.begin_frame(&mut machine);
        for _ in 0..10_000 {
            dbg.before_running_step(&machine);
            machine.step();
        }
        tx.send(super::DebuggerCommand::Pause).unwrap();
        tx.send(super::DebuggerCommand::ReverseContinue).unwrap();
        dbg.drain_commands(&mut machine);
        assert!(dbg.take_pending_reverse_continue());
        dbg.execute_reverse_continue(&mut machine);
        assert!(
            dbg.last_event
                .as_deref()
                .unwrap()
                .contains("needs a breakpoint")
        );
        tx.send(super::DebuggerCommand::SetBreakpoint {
            addr: start + 4_000,
        })
        .unwrap();
        dbg.drain_commands(&mut machine);
        dbg.execute_reverse_continue(&mut machine);
        assert_eq!(machine.pc(), start + 4_000);
        assert_eq!(dbg.last_break, Some(start + 4_000));
        // a second one finds nothing earlier and leaves the machine alone
        dbg.execute_reverse_continue(&mut machine);
        assert_eq!(machine.pc(), start + 4_000);
        assert!(dbg.last_event.as_deref().unwrap().contains("failed"));
    }

    /// A Z80 relative jump is shown (and assembled) as its absolute target; other text is untouched.
    #[test]
    fn z80_relative_jumps_show_their_absolute_target() {
        let z80 = CpuFamily::Z80;
        assert_eq!(
            present_text(&z80, 0x8000, &[0x20, 0xFE], "JR NZ,0xFE".into()),
            "JR NZ,0x8000"
        );
        assert_eq!(
            present_text(&z80, 0x8000, &[0x3E, 0x05], "LD A,0x05".into()),
            "LD A,0x05"
        );
        assert_eq!(
            present_text(
                &CpuFamily::Mos6502,
                0xC000,
                &[0xD0, 0xFE],
                "BNE $C000".into()
            ),
            "BNE $C000"
        );
        assert_eq!(
            assemble_for(&z80, "JR NZ,0x8000", 0x8000).unwrap(),
            [0x20, 0xFE]
        );
    }

    /// The view shows what the machine adapter decodes, not a host-side `DB` placeholder.
    #[test]
    fn the_disassembly_window_comes_from_the_adapter() {
        let machine = stub_machine();
        let window = disassembly_window(&machine, 0x4000, 3);
        let shown: Vec<(u64, &str)> = window.iter().map(|(a, _, t)| (*a, t.as_str())).collect();
        // The stub machine decodes every byte as a one-byte NOP.
        assert_eq!(shown, [(0x4000, "NOP"), (0x4001, "NOP"), (0x4002, "NOP")]);
        assert_eq!(disassemble_one(&machine, 0x4000), ("NOP".to_string(), 1));
    }

    #[test]
    fn the_assembler_follows_the_cpu_family() {
        assert_eq!(
            assemble_for(&CpuFamily::Z80, "LD A,5", 0).unwrap(),
            vec![0x3E, 0x05]
        );
        assert_eq!(
            assemble_for(&CpuFamily::Mos6502, "LDA #$05", 0xC000).unwrap(),
            vec![0xA9, 0x05]
        );
        // A 6502 branch needs the address it is assembled at.
        assert_eq!(
            assemble_for(&CpuFamily::Mos6502, "BNE $C000", 0xC000).unwrap(),
            vec![0xD0, 0xFE]
        );
        assert!(assemble_for(&CpuFamily::Other("68000".into()), "NOP", 0).is_err());
    }

    #[test]
    fn symbol_names_assemble_as_their_addresses() {
        // The built-in tables: the C64 KERNAL's CHROUT is $FFD2, the Spectrum ROM's LD_BYTES is $0556.
        assert_eq!(
            assemble_with_symbols(&CpuFamily::Mos6502, "commodore-c64", "JSR CHROUT", 0xC000)
                .unwrap(),
            assemble_for(&CpuFamily::Mos6502, "JSR $FFD2", 0xC000).unwrap()
        );
        assert_eq!(
            assemble_with_symbols(
                &CpuFamily::Z80,
                "sinclair-zx-spectrum",
                "CALL LD_BYTES",
                0x8000
            )
            .unwrap(),
            assemble_for(&CpuFamily::Z80, "CALL 0x0556", 0x8000).unwrap()
        );
        // Constant offsets and the 6502's low/high byte selectors fold into the operand.
        assert_eq!(
            assemble_with_symbols(&CpuFamily::Mos6502, "commodore-c64", "JMP CHROUT+1", 0xC000)
                .unwrap(),
            assemble_for(&CpuFamily::Mos6502, "JMP $FFD3", 0xC000).unwrap()
        );
        assert_eq!(
            assemble_with_symbols(&CpuFamily::Mos6502, "commodore-c64", "LDA #>CHROUT", 0xC000)
                .unwrap(),
            assemble_for(&CpuFamily::Mos6502, "LDA #$FF", 0xC000).unwrap()
        );
        assert_eq!(
            assemble_with_symbols(
                &CpuFamily::Z80,
                "sinclair-zx-spectrum",
                "CALL LD_BYTES+3",
                0x8000
            )
            .unwrap(),
            assemble_for(&CpuFamily::Z80, "CALL 0x0559", 0x8000).unwrap()
        );
        // A name the machine does not have is still the assembler's error.
        assert!(
            assemble_with_symbols(&CpuFamily::Mos6502, "commodore-c64", "JSR NOWHERE", 0).is_err()
        );
        assert_eq!(stub_machine().cpu_family(), CpuFamily::Z80);
    }

    #[test]
    fn step_out_recognises_the_returns_of_every_cpu() {
        for text in [
            "RET", "RET NZ", "RETI", "RETN", "RTS", "RTI", "RTL", "RTE", "rts",
        ] {
            assert!(super::is_return(text), "{text}");
        }
        for text in [
            "JSR $1234",
            "CALL $0000",
            "LDA #$00",
            "BRA $10",
            "JMP ($FFFC)",
        ] {
            assert!(!super::is_return(text), "{text}");
        }
    }

    #[test]
    fn step_over_applies_to_calls_on_both_cpus() {
        for text in [
            "CALL 0x1234",
            "call nz,0x10",
            "RST 0x38",
            "JSR $FFD2",
            "jsr $c000",
            "bsr.s $20E",
            "BSR.W $1000",
            "jsl $808000",
            "trap #1",
        ] {
            assert!(is_step_over_candidate(text), "{text}");
        }
        for text in [
            "JP 0x1234",
            "JMP $C000",
            "RTS",
            "LDA #$01",
            "NOP",
            "bra.s $206",
            "BSET #1,d0",
        ] {
            assert!(!is_step_over_candidate(text), "{text}");
        }
    }

    #[test]
    fn parse_debugger_keycode_accepts_supported_spellings() {
        assert_eq!(parse_debugger_keycode("KeyA"), Some(KeyCode::KeyA));
        assert_eq!(parse_debugger_keycode("A"), Some(KeyCode::KeyA));
        assert_eq!(parse_debugger_keycode("Digit3"), Some(KeyCode::Digit3));
        assert_eq!(parse_debugger_keycode("space"), Some(KeyCode::Space));
        assert_eq!(parse_debugger_keycode("Return"), Some(KeyCode::Enter));
        assert_eq!(
            parse_debugger_keycode("ControlLeft"),
            Some(KeyCode::ControlLeft)
        );
        assert_eq!(parse_debugger_keycode("F11"), Some(KeyCode::F11));
        assert_eq!(
            parse_debugger_keycode("Backslash"),
            Some(KeyCode::Backslash)
        );
        assert_eq!(parse_debugger_keycode("left"), Some(KeyCode::ArrowLeft));
        assert_eq!(parse_debugger_keycode("ArrowUp"), Some(KeyCode::ArrowUp));
    }

    #[test]
    fn parse_debugger_keycode_rejects_unknown_keys() {
        assert_eq!(parse_debugger_keycode("MouseLeft"), None);
        assert_eq!(parse_debugger_keycode("GamepadStart"), None);
    }
}
