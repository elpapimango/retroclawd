# Master System and Game Gear speed (tools/bench, `rcbench sms|gg`)

Headless, release profile (`cargo build --release -p rcbench`), machine crate called directly: no window, no host pacing, no audio device; the audio
the machine produces is drained every frame. Frame time is the wall time of one `run_frame` plus draining the audio. Real time = one frame at the
machine's own rate (59.9227 Hz NTSC).

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, 3.3 GHz base), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Commit | branch `master-system` (2026-12-11, the commit that adds this file) |
| Build | `cargo build --release -p rcbench`, workspace release profile |
| Input script | `tools/bench/scripts/walk-right.txt` (Start on frame 120, then Right with jumps) |
| Frames | 3000 each (about 50 s of emulated time) |
| Peak memory | the counting allocator's peak heap (the emulator's data) |

## Results

| Workload | Frames | fps | Real-time factor | Mean frame | Worst frame | Peak heap |
|---|---|---|---|---|---|---|
| SMS: Alex Kidd in Miracle World (run 1) | 3000 | 1887.8 | 31.50x | 0.530 ms | 0.837 ms | 410 KB |
| SMS: Alex Kidd in Miracle World (run 2) | 3000 | 1888.2 | 31.51x | 0.530 ms | 1.406 ms | 410 KB |
| SMS: Alex Kidd in Miracle World (run 3) | 3000 | 1888.8 | 31.52x | 0.529 ms | 0.798 ms | 410 KB |
| SMS: Sonic the Hedgehog 2 | 3000 | 1824.2 | 30.44x | 0.548 ms | 0.900 ms | 803 KB |
| SMS: Alien Syndrome | 3000 | 1903.6 | 31.77x | 0.525 ms | 0.993 ms | 541 KB |
| GG: Ax Battler | 3000 | 1875.1 | 31.29x | 0.533 ms | 0.860 ms | 541 KB |

Targets (every machine at least 60 fps, real time 1.0x, worst frame under 16 ms): **met**, with the worst frame 11x under the budget (1.406 ms, one
outlier of three runs; the others stay under 1 ms).

## Through the program (`rcd --headless`, `tools/speed_test.py`, 2026-12-12)

The numbers above are the machine crate alone and drain the audio every frame. Through `rcd sega-master-system --headless` (nothing drains the audio there) the
first measurement was **63 fps**: the sound buffer trimmed its oldest sample on every new sample once it held three seconds, moving about 1 MB each time
(15 ms a frame). Fixed the same day (the buffer is trimmed in blocks; test `an_undrained_buffer_stays_bounded_and_cheap`): **1846 fps** Master System and
**1724 fps** Game Gear through the program, fastest of 3 runs of 600 frames. The lesson: measure through the program, not only the crate.

## The reference, for context only

Genesis Plus GX 1.7.4 on the same Alex Kidd run: 3208 fps (53.5x), including the harness's per-frame hashing, so it is about 1.7x faster than
this machine. No target is set against it.
