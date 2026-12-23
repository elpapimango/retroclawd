# rcdd control pipe Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (inline; the owner prefers no subagents).

**Goal:** `rcdd <machine> --debugger debug-pipe` is driven by `rcdd ctl`, with a window or headless.

**Architecture:** `debuggers/pipe.rs` turns text lines into the `HostApi` requests the other debuggers use. The debugger link
gains "run N frames", "wait until stopped", "do a scripted action" and "log writes"; a headless session loop drives the same
link without the emulation thread.

**Tech Stack:** std (Unix socket, Windows client side), `interprocess` for the Windows server only.

**Spec:** `docs/superpowers/specs/2026-12-23-debug-pipe-design.md`

## Global Constraints

- Feature `debug-pipe`, part of `debug`. Players (`rcd`, `rcda`, `rcdc`, `rcdh`) contain none of it.
- Request: one line, tab-separated. Answer: `OK` or `ERROR<TAB>message`, data lines, a line `.`; a data line starting with `.` gets one more.
- Owner only: pipe rejects remote clients and has an owner-only DACL; socket mode `0600`.

- Every machine `rcdd` lists is driven through the pipe before the PR; a command one machine cannot do answers `ERROR`.

## Review Focus

- A bad or unknown command, wrong argument count: `ERROR`, the session goes on.
- A command that needs a stopped machine while it runs (`STEP`): says so, does not hang.
- A client that disconnects in the middle of `RUN`: the next client is served.
- `QUIT` while the machine runs ends the program.
- A second `rcdd`: takes `rcdd_1`.

### Task 1: protocol and transport

**Files:** Create `crates/host/src/debuggers/pipe.rs`, `crates/host/src/debuggers/pipe_io.rs`; modify `debuggers/mod.rs`, both `Cargo.toml`, `apps/retroclawd/src/lib.rs` (`ctl`).

**Produces:** `pipe_io::{Listener::bind(name: Option<&str>) -> (Listener, String path), Listener::accept() -> impl Read+Write, connect(name) -> impl Read+Write}`;
`pipe::handle(host: &HostBridge, line: &str) -> Reply { ok, message, data, quit }`; `pipe::ctl(args: &[String]) -> ExitCode`.

- [ ] Tests: unknown command and bad number answer `ERROR`; framing escapes a leading `.`; a listener round trip over a real pipe.
- [ ] Implement, run `cargo test -p retroclawd-host --features all-machines,debug pipe`, commit.

### Task 2: the new debugger commands

**Files:** `crates/host/src/{debugger.rs,scripted.rs,emu_thread.rs,adapter_bridge.rs}`, `debuggers/{api.rs,host.rs}`.

**Produces:** `DebuggerCommand::{RunFrames(u32), Wait(Sender<String>), Do{action, reply}, LogWrites{chips, path: Option<String>, reply}, Quit}`;
`DebuggerLink::{execute_pending(&mut self, &mut HostedMachine) -> bool, frame_done(), take_actions(), answer_waiters(), quit_requested()}`;
`scripted::perform(&mut HostControl, &Action, &mut HostedMachine) -> Result<Option<String>, String>` (used by `Runner` too).

- [ ] Tests with the test machine: `RunFrames(3)` pauses after three frames; a breakpoint ends it early; `Wait` answers only when stopped.
- [ ] Implement; `tick` uses `execute_pending`, `frame_done`, performs actions with its own `control`, answers after `publish`. Test, commit.

### Task 3: headless session

**Files:** Create `crates/host/src/debug_session.rs`; modify `apps/retroclawd/src/lib.rs` (headless branch).

**Produces:** `debug_session::run(machine, link, control) ` which starts paused and returns after `QUIT`.

- [ ] Test: run, break, step, read and quit through a real pipe with the test machine.
- [ ] `--headless` with `debug-pipe` and no `--frames` runs the session; with `--frames` it is refused. Test, commit.

### Task 4: docs, live run, PR

- [ ] `docs/debugging-dumps.md` (commands), README `--debugger` list, `CLAUDE.md` debugger row.
- [ ] Clippy both ways, tests, `tools/pipe_check.sh` over every listed machine headless, and one session with a window; push, PR "Closes #221".
