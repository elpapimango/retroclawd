# Atari 2600, 5200, 7800 and Lynx speed (tools/bench, `rcbench a2600|a5200|a7800|lynx`)

Headless, release profile, the machine crate called directly: no window, no pacing, no audio device; a frame is one
frame's worth of the machine's clock, plus rendering and draining the audio. 3000 frames, input
`tools/bench/scripts/walk-right.txt`, five runs on 2026-12-25. AMD Ryzen 9 5900HX, Windows 11 Pro 10.0.26300, no vector
code on these paths.

| Machine | Title | fps median (min-max) | Real time | Mean frame | Worst frame of five | Peak heap | Reference, one run |
|---|---|---|---|---|---|---|---|
| 2600 | Demon Attack (Rev 1) | 872 (870-882) | 14.6x | 1.15 ms | 2.48 ms | 389 KB | Stella 29x |
| 5200 | Centipede | 190 (188-190) | 3.2x | 5.26 ms | 13.23 ms | 438 KB | a5200 45x |
| 7800 | Ms. Pac-Man 320 (aftermarket) | 863 (856-864) | 14.4x | 1.16 ms | 2.96 ms | 474 KB | ProSystem 27x |
| Lynx | California Games (beta) | 997 (921-1005) | 13.3x | 1.00 ms | 2.35 ms | 332 KB | Gearlynx 11x |

The reference times include the harness's per-frame hashing. Targets (real time, worst frame under 16 ms): met by all
four; no frame of any run went over 16 ms. The 5200 runs the 8-bit computers' cycle-accurate machine, which is why it
is the slowest and has the least margin.
