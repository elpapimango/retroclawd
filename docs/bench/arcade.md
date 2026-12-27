# Arcade speed (tools/bench, `rcbench arcade`)

Headless, release profile (`cargo build --release -p rcbench`: opt-level 3 as the workspace's release profile sets it),
board crates called directly: every frame is emulated, drawn and copied out, and its sound drained. No window, no host
pacing, no audio device.

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, 3.3 GHz base), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Branch | `arcade-cps1-video-speed` |
| SIMD | none of ours (scalar code; the compiler's default target features) |
| Input | `tools/bench/scripts/willow-play.txt` (coin, start, walking right with attacks and jumps) |
| Frames | 3600 (about 60 s of emulated time); ours: 12 runs, each frame's least time (`--frame-times`) |

## Capcom CPS1: Willow (2026-12-26)

| Program | Real-time factor | What it drew and played |
|---|---|---|
| `rcbench` (ours) | 18.5x; 0.91 ms a frame, worst 2.8 ms | every frame drawn and sound made |
| MAME 0.289 `-bench 60`, same input by a Lua script | 23.9x, median of 5 (19.0-24.0) | no window, no sound output |
| FBNeo core through `refharness` | 10.5x (one run) | per-frame hashing included; context only |

**Target missed: about 77% of MAME's speed.** Samples of the run by source file: video 28%, YM2151 11%, the two CPUs,
their bus and the sound mixing most of the rest. MAME keeps each tile layer decoded and redraws a tile only when its
map entry changes (its drawing costs about 0.05 ms a frame, estimated from `-frameskip 10`); ours looks up and decodes
every visible tile on every line. The CPU and sound side alone (about 0.65 ms a frame) is nearly all of MAME's frame
(0.70 ms), so passing it would need faster CPU or sound emulation too: issue #316.

The YM2151 keeps each operator's phase step until a register of its channel or the vibrato changes (1.00 to 0.91 ms;
same samples and saved state as before over 23 million samples of random register writes, and the same video and sound
in Willow, 1942 and four X68000 disks).

Before 2026-12-26's second pass the same run was 12.4x (1.35 ms): every sprite was looked at on all 224 lines and
every tile's map entry, bank and colours were looked up again on every line. Now the sprites are drawn once a frame and
a tile's entry is looked up once. Every frame of 3600-frame runs of Willow (also flipped and in its test menu), its
three clones and 1942 is byte-identical before and after.

Profiled without administrator rights with Visual Studio's `VSDiagnostics.exe` (`CpuUsageHigh.json`) on a
`--profile profiling` build of `rcbench`, read with `samply import`.

Peak heap: 15 MB (the counting allocator: the emulator's data, not the process working set).

## Capcom 1942, for comparison

24.8x (three runs, attract mode, 3600 frames).
