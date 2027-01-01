# libretro core implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (the owner prefers inline work, no subagents).

**Goal:** `retroclawd_libretro.dll`, one libretro core with every machine `rcd` has, built by `tools/build_all.sh`.

**Architecture:** the launch, key, pad and auto-run logic moves from `apps/retroclawd` to `crates/host`; the new crate
`apps/retroclawd-libretro` (cdylib) translates the libretro API to `host`.

**Tech Stack:** Rust 2024, hand-written libretro FFI (only the calls used), Python (ctypes) for the check script.

**Spec:** `docs/superpowers/specs/2027-01-01-libretro-core-design.md`

## Global Constraints

- No `debug` feature, no network, no window, graphics or audio library in the core's dependency tree.
- The machine set is chosen by the same cargo features as `rcd`.
- No panic may unwind into the frontend; no allocation handed out that the frontend must free.
- `rcd` and `rcdd` behave as before; the Bevy front end still compiles.

## Review Focus

1. A save state taken after the machine grew (more disks, more RAM): refused, not truncated. (Task 3)
2. Loading a second game in the same process: no option, firmware or input left from the first. (Task 3)
3. A missing firmware file: a message that names it, and `retro_load_game` returns false. (Task 3)
4. A write to a disk: a copy in the save folder, the game's file untouched, and the copy used next time. (Task 3)
5. A path with spaces or non-ASCII characters. (Task 5)

## Tasks

### Task 1: shared modules to `crates/host`

- [ ] `host::controls::{fold, key_names, hotkeys, keys, pads, pad_layouts, autorun}` from `apps/retroclawd/src/gui/`, items `pub`,
      optional host feature `bevy` for the `Resource` derives; `gui/mod.rs` re-exports them under the old names.
- [ ] `host::launch`: `resolve_program_load`, `program_goes_to_adapter`, `region_name`, `build_machine_from_rom_blobs`,
      `promote_gx4000_cpr_media`, `cpc_disk_run_file`, `prefer_pal`, `game_option`.
- [ ] Host features `dialogs` (`rfd`) and `network` (`reqwest`), on in the app, off in the core.
- [ ] `cargo test -p retroclawd-host --features all-machines,debug`, `cargo test -p retroclawd`, clippy.

### Task 2: offline firmware

- [ ] `host::firmware::fill_local(machine, region, declared, values, dirs, cache) -> Result<Vec<String>, String>`: fills ROM options from files under
      `dirs` by SHA-1, reading only files whose size the registry knows. Tests: a file under any name is found; a wrong hash is not; a missing
      required file is named.

### Task 3: the core (`apps/retroclawd-libretro`)

- [ ] `ffi.rs` (types and constants), `env.rs` (callbacks), `detect.rs` (file to machine), `options.rs` (profile to core options),
      `session.rs` (a running machine: load, frame, state, disks, saves), `input.rs`, `lib.rs` (the exported functions).
- [ ] Unit tests next to each, and one that drives the exported functions with a small frontend written in Rust.

### Task 4: build

- [ ] `tools/build_all.sh` builds it with the same features; `--only libretro`; copies `retroclawd_libretro.{dll,so,dylib}` and `.info`.

### Task 5: compare with `rcd`

- [ ] `tools/libretro_check.py`: every machine, picture equal to `rcd`'s, state round trip, machines run in parallel.

### Task 6: RetroArch

- [ ] A selection in the installed RetroArch, with its own log checked.

### Task 7: documents

- [ ] `apps/retroclawd-libretro/README.md`, `CLAUDE.md`, `README.md`; commit.
