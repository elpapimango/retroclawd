# Arcade speed (tools/bench, `rcbench arcade`)

Headless, release profile (`cargo build --release -p rcbench`: opt-level 3 as the workspace's release profile sets it),
board crates called directly: every frame is emulated, drawn and copied out, and its sound drained. No window, no host
pacing, no audio device.

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, 3.3 GHz base), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Branch | `arcade-cps1-willow` |
| SIMD | none of ours (scalar code; the compiler's default target features) |
| Input | `tools/bench/scripts/willow-play.txt` (coin, start, walking right with attacks and jumps) |
| Frames | 3600 (about 60 s of emulated time), five runs |

## Capcom CPS1: Willow (2026-12-26)

| Program | Real-time factor, median of 5 (spread) | What it drew and played |
|---|---|---|
| `rcbench` (ours) | 12.0x (11.7-12.1); 1.40 ms a frame, worst 4.2 ms | every frame drawn and sound made |
| MAME 0.289 `-bench 60`, same input by a Lua script | 23.9x (19.0-24.0) | no window, no sound output |
| FBNeo core through `refharness` | 10.5x (one run) | per-frame hashing included; context only |

**Target missed: half MAME's speed.** Cause: with drawing switched off, our two cycle-stepped CPUs and the sound chips
alone took 0.89 ms a frame, more than MAME's whole frame (0.70 ms). The 68000 is `rc-m68k`'s bus-cycle engine and the
Z80 is stepped with the sound chips after every 68000 instruction. Drawing was profiled and made faster first (it was
1.0 ms of 1.9; a table decodes eight pixels at once and empty tile rows are skipped), and every picture comparison was
rerun afterwards. Faster CPU emulation is work on the cores in retroclawd-core, not on this board.

Peak heap: 15 MB (the counting allocator: the emulator's data, not the process working set).

## Capcom 1942, for comparison

24.8x (three runs, attract mode, 3600 frames).
