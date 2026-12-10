# NES and SNES speed (tools/bench, `rcbench`)

Headless, release profile (`cargo build --release -p rcbench`: opt-level 3 as the workspace's release profile sets it),
machine crates called directly with no window, no host pacing and no audio device; the audio the machine produces is drained
every frame. Frame time is the wall time of one `run_frame` (plus draining the audio), measured with `Instant`.
Real time = one frame at the machine's own rate (60.0988 Hz for both NTSC machines).

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, 3.3 GHz base), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Commit | `5563c1b` (branch `nes-snes`) |
| Build | `cargo build --release -p rcbench`, rustc from the workspace toolchain, default release profile |
| Input script | `tools/bench/scripts/walk-right.txt` (Start on frame 120, then Right with jumps); the test ROMs ignore it |
| Frames | 3000 each (about 50 s of emulated time) |
| Peak memory | the counting allocator's peak **heap** in bytes (the emulator's data), not the process working set |

## Results

| Workload | Frames | fps | Real-time factor | Mean frame | Worst frame | Peak heap |
|---|---|---|---|---|---|---|
| NES: Super Mario Bros. (World) | 3000 | 477.6 | 7.95x | 2.094 ms | 3.690 ms | 279 KB |
| NES: blargg instr_test-v5 03-immediate | 3000 | 521.6 | 8.68x | 1.917 ms | 3.449 ms | 278 KB |
| NES: blargg ppu_vbl_nmi 10-even_odd_timing | 3000 | 521.5 | 8.68x | 1.918 ms | 3.318 ms | 278 KB |
| SNES: Super Mario World (USA) | 3000 | 297.5 | 4.95x | 3.362 ms | 6.025 ms | 2.1 MB |
| SNES: PeterLemon CPUADC | 3000 | 343.5 | 5.71x | 2.912 ms | 5.496 ms | 633 KB |

Targets (at least 1.0x real time, worst frame under 16 ms): **met by both machines**, with the worst frame 2.7x
(NES) and 2.7x (SNES) under the budget.

## The reference cores, for context only

Same media and script, through the libretro harness (`refharness`), which also hashes every video and audio frame, so these
times are not the cores' own speed:

| Reference | Workload | Seconds for 3000 frames | Real-time factor |
|---|---|---|---|
| Mesen 0.9.9 | Super Mario Bros. | 4.856 | 10.28x |
| bsnes 115 | Super Mario World | 5.995 | 8.33x |

## Notes

- The "longest-running test ROMs" in the workload are the ROMs that run longest on screen without ending: the blargg tests
  keep their result screen up forever, so they are measured for a fixed 3000 frames like the games.
- The whole-program numbers (`rcd --headless`) include the host's per-frame work (scaling, screenshot at exit) and are
  not what this table measures.
- Reproduce: `target/release/rcbench nes ROM --frames 3000 --input tools/bench/scripts/walk-right.txt`
  (add `--oracle $RC_LIBRETRO_CORES/mesen_libretro.dll --system-dir $RC_FIRMWARE_DIR` for the reference run).
