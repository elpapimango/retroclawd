//! The vocabulary the debugger modules share with the application: the
//! commands they may issue, the state snapshot they read and the descriptions
//! `--list-adapters` prints. Plain Rust types, passed in-process; nothing here
//! crosses a library boundary.

use adapter_api::{
    BitmapExplorerDefaults, BitmapPaletteColor, DisassemblyLine, PortHitInfo, PortWatchSpec,
    RegisterField,
};
use machine::Addr;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebuggerRunMode {
    Running,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerBreakpoint {
    pub address: Addr,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerWatch {
    pub expr: String,
    pub display: String,
    pub value: Option<u64>,
    pub is_true: Option<bool>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerHistoryEntry {
    pub before_pc: Addr,
    pub after_pc: Addr,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerStateSnapshot {
    pub mode: DebuggerRunMode,
    pub halted: bool,
    pub pc: Addr,
    /// Width in bits of the primary CPU address space.
    pub addr_bits: u8,
    pub registers: Vec<RegisterField>,
    pub memory_addr: Addr,
    pub memory: Vec<u8>,
    pub breakpoints: Vec<DebuggerBreakpoint>,
    pub last_break: Option<Addr>,
    pub watches: Vec<DebuggerWatch>,
    pub history: Vec<DebuggerHistoryEntry>,
    pub reverse_depth: usize,
    pub last_event: Option<String>,
    pub disassembly: Vec<DisassemblyLine>,
    pub following_pc: bool,
    #[serde(default)]
    pub bitmap_palette: Vec<BitmapPaletteColor>,
    #[serde(default)]
    pub bitmap_defaults: Option<BitmapExplorerDefaults>,
    /// Port (`IN`/`OUT`) breakpoints currently set.
    #[serde(default)]
    pub port_breakpoints: Vec<PortWatchSpec>,
    /// The `IN`/`OUT` that stopped the machine, while it stays stopped by it
    /// (cleared on resume and on the next step), like `last_break`.
    #[serde(default)]
    pub last_port_hit: Option<PortHitInfo>,
    /// The memory change that stopped it, the same way.
    #[serde(default)]
    pub last_memory_hit: Option<MemoryHit>,
    /// `file:line` of the source line at the PC, when `--source-info` knows it.
    #[serde(default)]
    pub source_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerInstanceInfo {
    pub instance_id: String,
    pub machine_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebuggerHostCommand {
    Pause,
    Resume,
    StepInstruction,
    StepOverInstruction,
    /// Step to the next source line (see `--source-info`).
    StepLine {
        over: bool,
    },
    BackstepInstruction,
    /// Go back to the latest earlier point where a breakpoint would have stopped the machine.
    ReverseContinue,
    /// Run until the current subroutine returns.
    StepOut,
    /// Run to the end of the current frame.
    FrameStep,
    /// Run until the program counter reaches `address`.
    RunToAddress {
        address: Addr,
    },
    ResetMachine,
    KeyEvent {
        key: String,
        pressed: bool,
    },
    SetPc {
        address: Addr,
    },
    SetRegister {
        name: String,
        value: u64,
    },
    SetBreakpoint {
        address: Addr,
        condition: Option<String>,
    },
    SetBreakpointCondition {
        address: Addr,
        condition: Option<String>,
    },
    ClearBreakpoint {
        address: Addr,
    },
    ClearAllBreakpoints,
    AddWatch {
        expr: String,
    },
    RemoveWatch {
        index: usize,
    },
    ClearWatches,
    SetMemoryWindow {
        address: Addr,
        len: u32,
    },
    SetDisassemblyWindow {
        address: Addr,
    },
    FollowPc,
    SetDisassemblyLineCount {
        count: u16,
    },
    ReadMemory {
        address: Addr,
        len: u32,
    },
    /// `registers`, `list` or `[SPACE@]START:LEN`, answered as `Text`.
    Dump {
        what: String,
    },
    Poke {
        address: Addr,
        bytes: Vec<u8>,
    },
    PokeBank {
        bank: u8,
        address: Addr,
        bytes: Vec<u8>,
    },
    Assemble {
        addr: Addr,
        text: String,
    },
    LoadState {
        bytes: Vec<u8>,
    },
    LoadSnapshot {
        extension: String,
        bytes: Vec<u8>,
    },
    SaveState,
    SaveSnapshot {
        extension: String,
    },
    GetTimingCounters,
    ResetTimingPartial,
    /// Whatever the machine's generic `chip_id: "overlay"` `ChipSnapshot`
    /// currently carries, formatted as host-chosen text (`key=value` pairs)
    /// -- not CPC-specific despite the historical name this replaced
    /// (`GetCpcIoSnapshot`); any machine adapter that populates its
    /// `"overlay"` chip answers it, ZX81 included (empty text back).
    GetOverlaySnapshot,
    /// Debugger-initiated `OUT (port),value` (ZRCP `write-port`); see
    /// `MachineCommand::WriteIo`.
    WritePort {
        port: u16,
        value: u8,
    },
    /// Adds (or replaces, keyed by `port`+`mask`) a port breakpoint that
    /// pauses the machine after an `IN`/`OUT` matching it. With neither
    /// direction set it removes the breakpoint instead.
    SetPortBreakpoint {
        port: u16,
        mask: u16,
        on_read: bool,
        on_write: bool,
    },
    ClearPortBreakpoints,
    /// Stop after the instruction that changes or reads a byte of the range (`DebuggerCommand::SetMemoryWatch`).
    SetMemoryWatch {
        address: Addr,
        len: u32,
        kind: WatchKind,
        on: bool,
    },
    /// Answered with `Cpus`.
    ListCpus,
    /// A debug command the machine answers itself, for one of its CPUs; answered with `Machine`.
    Machine {
        command: adapter_api::DebugCommand,
    },
    /// Run frames, then pause.
    RunFrames {
        frames: u32,
    },
    /// Answered with `Text`: see `DebuggerCommand::Wait`.
    Wait {
        until_stopped: bool,
    },
    /// A scripted action, answered with `Text`.
    Do {
        action: crate::scripted::Action,
    },
    Layers {
        change: Option<String>,
    },
    LogWrites {
        chips: Vec<String>,
        path: Option<String>,
    },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebuggerHostRequest {
    ListInstances,
    GetState {
        instance_id: String,
    },
    Command {
        instance_id: String,
        command: DebuggerHostCommand,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebuggerHostResponse {
    /// A request the machine refused, in its own words.
    Failed(String),
    Ack,
    Instances(Vec<DebuggerInstanceInfo>),
    State(Box<DebuggerStateSnapshot>),
    Bytes(Vec<u8>),
    Text(String),
    AssembledBytes(Vec<u8>),
    Cpus(Vec<adapter_api::CpuInfo>),
    Machine(adapter_api::DebugResponse),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerOptionInfo {
    pub key: String,
    pub value_hint: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebuggerInfo {
    pub selector: String,
    pub display_name: String,
    pub summary: String,
    pub options: Vec<DebuggerOptionInfo>,
}

/// What a memory watch stops at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WatchKind {
    Write,
    Read,
    Access,
}

/// What tripped a memory watch: the first byte of the watched range that was changed, or was read (`old` and `new` are
/// then what it holds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryHit {
    pub address: Addr,
    pub old: u8,
    pub new: u8,
    /// The kind of the watch, not of the access.
    pub kind: WatchKind,
    pub read: bool,
}
