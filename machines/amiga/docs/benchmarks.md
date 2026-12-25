# Amiga 500 benchmarks (2026-12-06)

`target/release/examples/amiga-probe` (release build, one thread, Windows 11), PAL, Kickstart 1.3, 3000 frames = 60 s of machine time, `EXECMODE=accurate|fast`.
"Idle" is the insert-disk screen; "Arkanoid" is RomM 9045 booted from DF0 (loader, title screen, attract mode).

| Mode | Scene | Time | Real-time multiple | ms / frame |
|---|---|---|---|---|
| accurate | idle | 39.0 s | 1.54x | 13.0 |
| accurate | Arkanoid | 40.4 s | 1.49x | 13.5 |
| fast | idle | 38.3 s | 1.57x | 12.8 |
| fast | Arkanoid | 40.0 s | 1.50x | 13.3 |

Fast mode (fact Z1) saves little because a frame is dominated by the 227 x 313 colour clocks of chip work (the Copper, bitplane DMA, the pixel pipeline, Paula's mixer
and the disks' tick), not by blits or disk transfers. The idle-pixel path in Denise (nothing shifting and nothing waiting: four background pixels without the plane loop) took
the idle screen from 14.9 to 13.0 ms a frame. At 1.5x the machine keeps 50 frames a second with a third to spare; a slower host would not. Where the time goes has not
been profiled (no profiler on this host): the next candidates are the per-colour-clock audio mixer (an f32 filter chain every clock), the two sprite samples a clock and
the raster write. Not done: `docs/questions.md` lists it.

## A1200 with 68EC020 timing (2026-12-07)

Same host, Kickstart 3.1, `accurate`; "before" is `master` at 9ad54bc (flat 4 clocks an access).

| Run | before | after |
|---|---|---|
| probe example, 900 frames from power-on | 14.4-15.0 s | 16.8-17.0 s (`fast`: 15.2 s) |
| 600 frames at the insert-disk screen, `Amiga::step` only | 5.0 s (120 frames/s) | 5.85 s (102 frames/s) |

About 17 % slower, over the 10 % the design allowed: cached code now runs at its real speed, so a frame holds 37 % more instructions.
`accurate` stays the default (it already was, with exact blit and disk timing, which `fast` drops); `--execution-mode fast` gives most of the time back.

## A500 chip bus contention (2026-12-23, #126)

`amiga-probe`, 3000 frames at the insert-disk screen, Kickstart 1.3, `accurate`, same host, three runs each.

| Build | Time |
|---|---|
| before (no wait states) | 13.4 s |
| processor waits for a free slot | 14.0-14.1 s |
| and the blitter takes its cycles one by one | 14.3-14.5 s |

## CD32 (2026-12-24, #131)

128 frames a second in `accurate`, 148 in `fast`, on a game; and a slowdown of the older models found and removed: `docs/bench/amiga-cd32.md`.

Drawing in runs of pixels (2026-12-25, #273): CD32 190 / 227 frames a second, the A500 about 20 % and the A1200 12-17 % less time a frame; same file.
