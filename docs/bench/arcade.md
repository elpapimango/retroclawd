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

## DoDonPachi, Air Gallet, Hotdog Storm, Thunder Heroes (2026-12-31)

Medians, range in brackets, of seven rounds by `bench_mame.py`: 60 s of the machine's time, MAME 0.289 `-bench` without window or sound
output, ours with every frame drawn and all sound made. All four play their scripts (`tools/bench/scripts/<game>-play.txt`). "First" is
the board as first written (five rounds).

| Game | First | Ours | MAME | Ours / MAME |
|---|---|---|---|---|
| `ddonpach` | 12.8x | 25.4x (23.0-25.8) | 22.6x (21.9-22.9) | 1.13 |
| `agallet` | 14.9x | 16.0x (15.8-16.2) | 12.2x (12.0-12.4) | 1.31 |
| `hotdogst` | 11.3x | 15.9x (15.8-16.0) | 15.6x (15.5-15.8) | 1.02 |
| `theroes` | 12.4x | 38.2x (37.5-38.5) | 21.4x (21.1-21.7) | 1.78 |

**Target met in all four**, in `hotdogst` only just. What did it, by profile:

- The 68000 waits for the vertical blank in a short loop: 86% of its clocks in `theroes`, 66% in `ddonpach`, 45% in `hotdogst`. Rounds that
  came out the same are left out (`cave-68000/src/wait.rs`). `agallet` waits by reading the interrupt causes, so its loop is run.
- The FM chip of `hotdogst`: a sample from 396 to 161 ns, to the bit the same (29.8 million samples compared). What the registers make of a
  frequency is kept, and an envelope at rest is not worked out again. The Neo Geo's YM2610 uses the same code.
- The layers: a line keeps the tiles of the line before, and the colours are worked out when the palette changes.

`hotdogst` now spends about a third of its time on sound (half of the FM's is the sine), a quarter on the layers and a third on the 68000.

## The Irem M72 family (2026-12-29)

Medians, range in brackets, of five rounds by `bench_mame.py`: 60 s of the machine's time, MAME 0.289 `-bench` without window or
sound output, ours with every frame drawn and all sound made. `rtype` and `hharry` play their scripts, the others run their
attract mode. The ranges are wide because the laptop's clock moved during the run.

| Game | Ours | MAME | Ours / MAME |
|---|---|---|---|
| `rtype` | 19.3x (16.2-22.8) | 15.7x (14.5-16.2) | 1.23 |
| `nspirit` | 15.0x (11.3-16.4) | 11.9x (8.9-12.0) | 1.27 |
| `imgfight` | 15.0x (12.7-15.9) | 10.3x (10.1-11.8) | 1.45 |
| `dbreed` | 19.0x (13.9-19.7) | 13.2x (10.7-13.6) | 1.44 |
| `rtype2` | 22.5x (18.9-22.8) | 15.4x (12.8-15.9) | 1.46 |
| `hharry` | 20.3x (20.2-20.8) | 13.3x (13.0-13.4) | 1.53 |
| `airduel` | 22.1x (21.5-23.4) | 19.8x (16.7-20.6) | 1.11 |
| `ltswords` | 18.7x (18.4-19.0) | 16.1x (15.8-16.5) | 1.16 |

**Target met in all eight.** Before the picture was drawn eight dots at a time `airduel` was at 0.86 (one run). A profile of it now:
the V30 leads, then the picture (about 19%), the YM2151 (about 13%, much of it the FM channels) and the Z80. The games with an 8751
are the slowest, since that runs its program all the time.

## The rest of the CPS1 library (2026-12-29, issue #286)

Medians, range in brackets, by `bench_mame.py`: 60 s of the machine's time, MAME 0.289 `-bench` without window or sound output,
ours with every frame drawn and all sound made. The five older games play their scripts (five rounds, with the build before in
turns); the new ones have no play script and run their attract mode (three rounds).

| Game | Before | Ours | MAME | Ours / MAME |
|---|---|---|---|---|
| `willow` | 28.6x (23.3-29.5) | 28.5x (24.8-28.7) | 25.5x (24.6-25.6) | 1.12 |
| `1941` | 25.5x (24.7-26.8) | 25.8x (23.7-26.8) | 25.2x (24.8-26.0) | 1.02 |
| `ffight` | 28.5x (26.4-29.1) | 27.5x (26.2-28.0) | 26.4x (25.3-26.6) | 1.04 |
| `sf2` | 25.6x (23.1-26.3) | 24.9x (24.7-26.2) | 24.5x (23.7-25.0) | 1.02 |
| `sf2hf` | 23.1x (22.6-23.3) | 22.6x (21.1-23.1) | 22.7x (20.9-23.1) | 1.00 |

| Game | Ours | MAME | Ours / MAME |
|---|---|---|---|
| `forgottn` | 27.2x (27.0-27.3) | 27.0x (25.6-27.0) | 1.01 |
| `ghouls` | 31.5x (30.9-31.8) | 30.0x (29.9-30.3) | 1.05 |
| `strider` | 28.0x (26.4-28.1) | 27.1x (25.5-28.3) | 1.03 |
| `dynwar` | 32.4x (31.9-32.6) | 31.7x (30.1-31.8) | 1.02 |
| `unsquad` | 32.6x (31.2-33.0) | 31.3x (29.9-32.0) | 1.04 |
| `mercs` | 30.3x (28.0-31.2) | 29.8x (28.3-31.1) | 1.02 |
| `mtwins` | 30.6x (28.7-31.3) | 31.4x (30.1-31.4) | 0.98 |
| `msword` | 29.4x (29.4-29.6) | 28.7x (27.4-29.0) | 1.03 |
| `cawing` | 28.1x (27.7-28.4) | 28.8x (28.8-29.1) | 0.98 |
| `nemo` | 24.9x (23.9-25.2) | 25.2x (24.6-25.5) | 0.99 |
| `3wonders` | 27.9x (27.0-28.4) | 28.1x (26.9-28.4) | 0.99 |
| `kod` | 24.4x (24.0-24.7) | 24.1x (23.9-24.3) | 1.01 |
| `captcomm` | 27.9x (27.5-28.5) | 27.0x (26.5-27.4) | 1.03 |
| `knights` | 29.5x (29.3-30.2) | 28.6x (27.9-30.5) | 1.03 |
| `varth` | 24.1x (23.5-24.2) | 24.7x (24.0-25.5) | 0.98 |
| `cworld2j` | 24.4x (23.6-24.4) | 23.6x (23.2-24.0) | 1.03 |
| `qad` | 28.2x (27.5-28.6) | 25.2x (24.5-25.6) | 1.12 |
| `qtono2j` | 26.7x (25.6-27.0) | 25.0x (23.9-25.1) | 1.07 |
| `pokonyan` | 26.8x (26.6-28.1) | 25.5x (25.2-25.8) | 1.05 |
| `gulunpa` | 26.4x (26.2-26.6) | 24.3x (23.7-24.8) | 1.09 |
| `pnickj` | 27.9x (27.5-28.8) | 27.3x (27.2-27.6) | 1.02 |
| `megaman` | 23.6x (21.4-24.5) | 24.6x (24.1-25.2) | 0.96 |
| `mpumpkin` | 27.5x (26.5-28.2) | 24.9x (22.1-25.1) | 1.11 |
| `wof` | 33.2x (31.3-34.4) | 22.5x (21.6-22.8) | 1.48 |
| `dino` | 31.0x (30.9-31.0) | 20.7x (20.5-21.1) | 1.49 |
| `punisher` | 34.5x (32.9-36.0) | 22.3x (21.7-22.8) | 1.54 |
| `slammast` | 25.0x (20.2-27.0) | 20.1x (20.0-20.7) | 1.24 |
| `mbombrd` | 25.2x (24.8-25.4) | 19.6x (19.4-19.6) | 1.28 |
| `ganbare` | 24.4x (24.0-25.8) | 21.0x (19.9-22.6) | 1.16 |
| `pang3` | 27.5x (26.7-27.7) | 26.5x (25.3-27.6) | 1.04 |
| `sfzch` | 23.2x (22.9-23.3) | 22.1x (21.1-22.5) | 1.05 |
| `wofch` | 30.4x (29.7-31.0) | 22.0x (21.2-22.3) | 1.38 |

**Target met in most games, missed in 6 of the 32 new ones** (`mtwins` 0.98, `cawing` 0.98, `nemo` 0.99, `3wonders` 0.99, `varth` 0.98, `megaman` 0.96): 1-4%, about what one program
moves from run to run. The five older games are within 4% of the build before, their ranges overlapping. A profile of `mercs` and `mtwins` shows no single cause: the
68000 and its bus lead, then the picture's packing and turning, the YM2151 and the mix. The boards with QSound are the fastest
against MAME.

The Z80's waits that make a call are now left out too: `mercs` gained about 12% and `willow` 4% (two runs of each); pictures and sound of 3600 frames of
eight games are byte-identical with and without it. `mtwins` and `varth` have a sound driver that works all the time, so nothing
can be left out there.

## Capcom CPS1 against MAME (2026-12-28, issue #316)

3600 frames of each play script, five rounds of the build before, the new one and MAME in turns; medians, range in brackets.
MAME 0.289 `-bench 60` with the same input: no window, no sound output. Ours: every frame drawn and copied out, all sound made.
Repeat it with `machines/arcade/scenarios/bench_mame.py`, on a quiet computer: another program running moved the results by
more than the differences below.

| Game | Before | Ours | MAME | Ours / MAME |
|---|---|---|---|---|
| `willow` | 24.5x (24.1-25.8) | 27.4x (27.1-28.5) | 23.2x (22.7-24.6) | 1.18 |
| `1941` | 23.2x (22.5-23.7) | 26.0x (25.9-26.2) | 25.5x (25.1-25.7) | 1.02 |
| `ffight` | 26.2x (24.1-26.4) | 27.8x (26.6-28.2) | 26.3x (25.9-27.0) | 1.06 |
| `sf2` | 24.4x (24.0-24.6) | 26.8x (24.8-27.0) | 25.2x (25.2-25.4) | 1.06 |
| `sf2hf` | 21.9x (21.7-22.4) | 24.2x (22.9-24.5) | 23.2x (23.2-23.5) | 1.04 |

**Target met: faster than MAME in every game**, narrowly on `1941` (2%). What changed, after profiling:

- the picture's bytes are packed four pixels at a time and a vertical picture is turned in strips of 8 columns, with no
  second buffer (`1941` gained the most);
- sprites are merged 16 pixels at a time, empty stretches passed over; colours are looked up without a check;
- the 68000's reads try ROM and work RAM first, the ROM one pointer nearer;
- the YM2151 looks up its tables once a sample; the OKI's slope is worked out only where there is one; the rounds of the Z80's
  wait that fit are counted once.

Working out the mix less often in the rounds left out was tried too and gained nothing.

Pictures, sound (every sample's bits) and saved state are the same as the build before: old and new run side by side for 3600
frames of the five games, `19xx` and `sfa2` (CPS2 shares the video code), and the YM2151 over 400 000 random register
writes. The sections below are from before this change.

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

## Capcom CPS2 (2026-12-27, issue #287)

3600 frames of each game's play script (`tools/bench/scripts/<game>-play.txt`: coin, start, play from frame 900), five rounds
with ours and MAME in turns; medians, range in brackets. MAME 0.289 `-bench 60` with the same input by a Lua script: no
window and no sound output. Ours: every frame drawn and copied out, every sample made and drained. Branch `arcade-287-cps2`.

| Game | Ours | ms a frame | MAME | Ours / MAME | Peak heap |
|---|---|---|---|---|---|
| `19xx` | 21.7x (20.5-22.0) | 0.77 | 18.9x (18.1-19.2) | 1.15 | 126 MB |
| `gigawing` | 23.5x (22.4-24.1) | 0.71 | 19.0x (18.2-19.1) | 1.24 | 139 MB |
| `sfa2` | 26.4x (25.9-26.5) | 0.64 | 20.0x (18.2-20.3) | 1.32 | 144 MB |
| `sfa3` | 25.5x (25.0-25.8) | 0.66 | 19.5x (18.8-20.1) | 1.31 | 234 MB |
| `1944` | 24.8x (21.3-25.2) | 0.68 | 20.5x (20.0-20.7) | 1.21 | 154 MB |
| `avsp` | 20.7x (19.8-20.8) | 0.81 | 17.7x (17.0-17.9) | 1.17 | 98 MB |

**Target met: 15-32% faster than MAME in every game.** Slowest frame: 3-4 ms, the first one. FBNeo was not timed.

Two changes after profiling gave 9-18% (three rounds of old and new in turns): the rounds of the Z80's waiting loop that
change nothing are left out (a test compares with running each one), and stretches of a line without sprites are passed over
16 pixels at a time. 2400 frames of all six games with their sound are byte-identical before and after.

The tile, sprite and 68000 interrupt code CPS1 now shares with CPS2 left its speed as it was (four games, three rounds, within
the noise of about 5%).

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
