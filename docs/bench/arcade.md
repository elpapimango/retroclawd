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

## The Z80's waiting loop on CPS1 (2026-12-28, issue #334)

The sound drivers poll the YM2151's status for a timer, in a loop that changes nothing (9 to 113 clocks a round). The rounds
until a timer runs out are left out, and the Z80 is brought up to the 68000 every 16 lines, not every line. 3600 frames of
each play script, four runs of old and new in turns; mean of each frame's least time (`--frame-times`).

| Game | Before, ms a frame | After | Change |
|---|---|---|---|
| `willow` | 0.660 | 0.648 | -1.9% |
| `1941` | 0.750 | 0.693 | -7.5% |
| `ffight` | 0.705 | 0.648 | -8.2% |
| `sf2` | 0.740 | 0.726 | -1.9% |
| `sf2hf` | 0.836 | 0.822 | -1.7% |

Less than on CPS2 (9-18%): the sound chips still take every step of a round left out, as the mix is summed in those steps
and would round differently otherwise. With a stretch of one line nothing was gained (under 1%); 16 lines without
leaving out rounds gave about 3% on `1941`, `sf2` and `willow`, and leaving them out adds to that only on `1941`. MAME was not
timed again. Pictures, sound and saved state of all 3600 frames of the five games are byte-identical to the build before.

## Tile layers kept drawn (2026-12-27, issue #330)

A tile is drawn again only when its map entry changes. 3600 frames of each game's play script, five rounds with old,
new and MAME in turns on a quiet computer; medians of the mean frame time (MAME 0.289 `-bench 60`, same input).

| Game | Before, ms a frame | After | Change | Real time before | After | MAME |
|---|---|---|---|---|---|---|
| `sf2` | 0.857 | 0.718 | -16% | 19.6x | 23.4x | 25.3x |
| `sf2hf` | 0.953 | 0.776 | -19% | 17.6x | 21.6x | 23.2x |
| `willow` | 0.796 | 0.629 | -21% | 21.1x | 26.7x | 26.8x |
| `1941` | 0.896 | 0.715 | -20% | 18.7x | 23.5x | 26.9x |
| `ffight` | 0.862 | 0.675 | -22% | 19.5x | 24.8x | 27.6x |

**Target still missed, but close:** 87-99% of MAME's speed. Runs of one program were within about 6% of each other, and no old
run was as fast as any new one. Cost: 11 MB more heap (`sf2` 36 to 47 MB); the first frame, which draws every visible tile,
takes 4-5 ms instead of about 3.

Pictures: ten frames of each game's play, with the screen normal and flipped, equal MAME's (100 frames, no pixel
differs), and all 3600 frames with their sound are byte-identical to the build before. The sections below are from before
this change.

## Capcom CPS1: Willow (2026-12-26)

| Program | Real-time factor, median of 5 (2026-12-27) | What it drew and played |
|---|---|---|
| `rcbench` (ours) | 20.9x; 0.80 ms a frame | every frame drawn and sound made |
| `rcbench` built with PGO (experiment, not what ships) | 23.9x; 0.70 ms a frame | the same |
| MAME 0.289 `-bench 60`, same input by a Lua script | 27.2x (26.9-27.3) | no window, no sound output |
| FBNeo core through `refharness` (2026-12-26) | 10.5x (one run) | per-frame hashing included; context only |

**Target missed: about 77% of MAME's speed**, 88% with PGO. MAME keeps each tile layer decoded and redraws a tile only
when its map entry changes; ours draws every visible tile on every line (about 0.15 ms a frame). The 68000 and its bus
are the largest single cost (about 0.3 ms): issue #316.

PGO: `RUSTFLAGS=-Cprofile-generate=DIR` build, runs of Willow (attract mode and a play script other than the measured
one) and of 1942, `llvm-profdata merge`, then a `-Cprofile-use` build. The profile covers the arcade boards only; no
release build uses it, and its pictures and sound have not been compared.

The graphics are decoded into pens once at load (8 MB more memory), and the Z80 and sound chips are brought up to the
68000 before a new sound command and once a scan line, not after every 68000 instruction. Both leave every frame and
the sound of the 3600-frame runs byte-identical.

The YM2151 keeps each operator's phase step until a register of its channel or the vibrato changes (1.00 to 0.91 ms;
same samples and saved state as before over 23 million samples of random register writes, and the same video and sound
in Willow, 1942 and four X68000 disks).

Before 2026-12-26's second pass the same run was 12.4x (1.35 ms): every sprite was looked at on all 224 lines and
every tile's map entry, bank and colours were looked up again on every line. Now the sprites are drawn once a frame and
a tile's entry is looked up once. Every frame of 3600-frame runs of Willow (also flipped and in its test menu), its
three clones and 1942 is byte-identical before and after.

Profiled without administrator rights with Visual Studio's `VSDiagnostics.exe` (`CpuUsageHigh.json`) on a
`--profile profiling` build of `rcbench`, read with `samply import`.

## 1941 (2026-12-27)

`tools/bench/scripts/1941-play.txt`, 3600 frames: boot, warning screen, then about 30 s of play and the continue screen;
MAME `-bench 60` with the same input by a Lua script, five runs of each in turns.

| Program | Real-time factor |
|---|---|
| `rcbench` (ours) | 18.5x; 0.91 ms a frame, worst 4-5 ms (the first frame) |
| MAME 0.289 `-bench 60` (no window, no sound output) | 26.4x |

**Target missed: about 70% of MAME's speed.** By profile: the 68000 and its bus 35%, the three tile layers about 18%, the
sound side 26%, turning the picture for the upright monitor about 5%. MAME keeps its tile layers decoded (issue #316).

## Final Fight (2026-12-27)

`tools/bench/scripts/ffight-play.txt`, 3600 frames: boot, attract, then about 35 s of play from frame 1400; MAME the same
way as above, five runs of each in turns.

| Program | Real-time factor |
|---|---|
| `rcbench` (ours) | 18.8x; 0.89 ms a frame |
| MAME 0.289 `-bench 60` (no window, no sound output) | 27.6x |

**Target missed: about 68% of MAME's speed**, for the same causes as on 1941.

Peak heap: 23 MB (the counting allocator: the emulator's data, not the process working set).

## Street Fighter II (2026-12-27)

`tools/bench/scripts/sf2-play.txt`, 3600 frames: boot, attract, then about 35 s of a fight from frame 1400; five runs of
each program in turns, medians.

| Program | `sf2` (68000 at 10 MHz) | `sf2hf` (12 MHz) |
|---|---|---|
| `rcbench` (ours) | 14.4x; 1.16 ms a frame | 13.9x; 1.21 ms |
| MAME 0.289 `-bench 60` (no window, no sound output) | 19.9x | 20.0x |

**Target missed: about 70% of MAME's speed**, as on the other CPS1 games (issue #316). Peak heap: 36 MB.

With `rc-m68k` 0.4.5 (specialised 68000 handlers, the same day; old and new in turns, fastest of 15 runs): `sf2` 0.876 to
0.821 ms a frame, `sf2hf` 0.980 to 0.912 ms. `rcd` grows from 20.0 to 22.8 MB. MAME was not timed again.

## Capcom 1942, for comparison

24.8x (three runs, attract mode, 3600 frames).
