# Dumps and write log (#183) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans, inline (no subagents). Checkboxes track progress.

**Goal:** the same memory, register and write-log dumps for every machine.
**Architecture:** the host formats what adapters already answer; the write log is a small shared crate that each machine fills
from its write path under the `debug` feature.
**Spec:** `docs/superpowers/specs/2026-12-22-debug-dumps-design.md`

## Global Constraints
`rcd` has no logging code. Nothing new in ZRCP. One PR, committed task by task.

## Review Focus
- A range past the end of a memory area: an error naming the area's size, not a wrap or a crash.
- An unknown space, CPU or chip name: an error listing the valid names.
- A long run with `--log-writes`: bounded memory (written out every frame).
- A save state or run-ahead clone: the log is not part of the state.
- A machine with two CPUs: both appear in `--dump-registers`.

### Task 1: host dumps and options
**Files:** create `crates/host/src/dump.rs`; modify `crates/host/src/lib.rs`, `adapter_bridge.rs` (`pub fn debug(&self,
DebugCommand) -> Result<DebugResponse, String>`), `scripted.rs` (`Action::Dump(String)`), `apps/retroclawd/src/lib.rs`.
**Produces:** `dump::Request::parse(&str) -> Result<Request, String>` (`Memory { space: Option<String>, start: u64, len: u32 }`,
`Registers`, `List`); `dump::run(&HostedMachine, &Request) -> Result<String, String>`.
- [ ] Tests: `parses_space_hex_and_decimal` (`vram@$10:16`, `0x4000:0x20`, `100:8`); `rejects_bad_text`; against the test
  adapter, `lists_and_dumps`.
- [ ] Implement; `--dump-memory` becomes repeatable; add `--dump-registers`, `--dump-list`. Test, commit.

### Task 2: chip state and memory areas
**Files:** every adapter (`GetChipSnapshots`, `GetAddressSpaces`, `ReadMemory`, and `GetRegisters`/`OnCpu` where
missing). The other machines follow the same pattern: C64/C128 `vic`, `sid`, `cia1`, `cia2`; VIC-20 `vic`, `via1`,
`via2`; CPC `crtc`, `gate-array`, `psg`, `ppi`; Spectrum `ula`, `ay`; ZX81 `ula`; Atari 8-bit `antic`, `gtia`, `pokey`,
`pia`; ST `shifter`, `mfp`, `ym`; Amiga `custom`, `cia-a`, `cia-b`. Chips: PCE `vdc`, `vce`, `psg`, `timer`; NES `ppu`, `apu`, `mapper`; SNES `ppu`, `dma`, `dsp`; Mega Drive `vdp`,
`psg`, `ym2612`; SMS `vdp`, `psg`, `mapper`; Neo Geo `lspc`, `ym2610`.
- [ ] A test per adapter, `chip_snapshots_name_every_chip`: the ids above, each with at least one field. Commit per family.

### Task 3: write log
**Files:** create `shared/crates/write-log`; modify `shared/crates/adapter-api/src/protocol.rs`
(`DebugCommand::SetWriteLog { chips: Vec<String> }`, `TakeWriteLog`, `WriteLogChips`;
`DebugResponse::WriteLog(Vec<WriteRecord>)`, `Names(Vec<String>)`), each machine crate and adapter, the host and app
(`--log-writes`, `--log-writes-file`).
**Produces:** `WriteLog { fn enable(&mut self, mask: u64); fn push(&mut self, chip: u8, frame: u32, line: u16, cycle:
Option<u32>, addr: u32, value: u32); fn take(&mut self) -> Vec<Entry> }`.
- [ ] Sega first (SMS), end to end, with a test `a_vdp_write_is_logged_with_its_line`; then one commit per family:
  Sega, Nintendo, Commodore, Amstrad, Sinclair, Atari, Amiga, NEC, SNK. Each with the same kind of test.

### Task 4: debuggers, coverage and docs
**Files:** `crates/host/src/debuggers/{ui,gdb}.rs`, `docs/debugging-dumps.md`, `apps/retroclawd/tests/` coverage test.
- [ ] `GET /api/dump`, `monitor dump`; test that every machine lists at least one space and one chip; docs; `cargo test
  --workspace --features debug`, clippy with and without; open the PR.
