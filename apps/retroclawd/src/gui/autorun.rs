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
    /// short follow-up delay, `RUN` + Enter.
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
