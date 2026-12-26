# Amiga CD32 speed (`rcbench cd32`)

Headless, the machine crate called directly: no window, no host pacing, no audio device; the audio is drained every frame. Real time = 49.92 frames a
second (PAL).

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, AVX2), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Date and build | 2026-12-24, branch `amiga-cd32-bench`, `cargo build --release -p rcbench`, rustc 1.100.0 |
| Workload | Dangerous Streets (RomM 9903, CHD), 1500 frames from power-on, `tools/bench/scripts/cd32-dangerous-streets.txt` |
| Other load | 24-30 % of the computer during every run: it was **not idle** (other builds and programs) |

## First results, five runs of each mode, taken in turns

| | `accurate` median (range) | `fast` median (range) |
|---|---|---|
| Frames a second | 128.3 (124.3-129.1), 2.57x real time | 147.6 (142.6-149.1), 2.96x |
| Mean frame | 7.79 ms (7.75-8.05) | 6.78 ms (6.71-7.02) |
| Worst frame as measured | 27.1 ms (22.8-34.1) | 21.6 ms (16.2-26.1) |
| Frames over 16 ms | 24 (7-51) | 6 (1-11) |
| **Worst frame, each frame's least time of the five runs** | **12.1 ms** (frame 1064), none over 16 | **8.7 ms** (frame 937), none over 16 |

Peak heap 7.0 MB.

Targets: real-time speed and at least 60 frames a second: **met**. Worst frame under 16 ms: **met by the machine's own work** (12.1 ms), **not shown by a
single run**: each run had some longer frames, at another place each time, which is the other load and not the emulation. The work of a frame is the
same in every run, so its least time over the runs (`rcbench --frame-times`) is its cost. Repeated on a quiet computer below.

The heaviest part is the game's scene at frames 1100-1300, 11.4 ms a frame against 3.7 for a black screen. It is the picture and not the processor: the
black frames 901-1000 run the most instructions (65 000 a frame), the scene 48 000.

Through the program (`tools/speed_test.py --only amiga`, best of 3 runs, 600 frames): `amiga-cd32` 158 accurate / 163 fast, `amiga-1200` 113 / 100,
`amiga-500` 212 / 218, `amiga-500plus` 223 / 221.

The reference, for context only: PUAE takes 9.9-10.2 s for the same disc and number of frames (about 150 a second, without the button script and with the
comparison script's reading of its memory each frame); ours takes 11.7 s.

## Repeated on a quiet computer (issue 268)

2026-12-24, 22:02-22:05 CT, master `a8a04137`, the same computer and workload, rustc 1.100.0. A run counts only if the rest of the computer used less than 8 % of the
processor before and during it: the ten runs that count had 3.7-7.7 %. Three more runs were left out for that reason alone (8.8-11.6 %; worst frames 16.3 and 15.8 ms
`accurate`, 13.3 ms `fast`). This is a desktop with its usual programs open, not an empty computer.

| | `accurate` median (range) | `fast` median (range) |
|---|---|---|
| Frames a second | 154.5 (152.5-155.5), 3.1x real time | 177.0 (176.4-177.9), 3.5x |
| Mean frame | 6.47 ms (6.43-6.56) | 5.65 ms (5.62-5.67) |
| Worst frame as measured | 15.5 ms (13.7-20.7) | 12.7 ms (10.5-14.2) |
| Frames over 16 ms | 0 (0-5) | 0 in every run |
| Worst frame, each frame's least time of the five runs | 10.3 ms (frame 1141) | 7.4 ms (frame 1013) |

**Worst frame under 16 ms in every single run: met in `fast`; not met in `accurate`**, where two of the five runs went over (19.1 ms with 3 frames over, 20.7 ms with 5).
No frame was over in more than one run.

### A second set, to be sure

22:20-22:22 CT the same evening, same build, the computer left alone: all ten runs counted, with 4.0-5.2 % other load.

| | `accurate` median (range) | `fast` median (range) |
|---|---|---|
| Frames a second | 156.4 (155.4-157.0) | 180.0 (178.7-180.3) |
| Mean frame | 6.39 ms (6.37-6.44) | 5.56 ms (5.55-5.60) |
| Worst frame as measured | 12.9 ms (11.0-18.0) | 10.8 ms (8.6-12.4) |
| Frames over 16 ms | 0 (0-1) | 0 in every run |
| Worst frame, each frame's least time of the five runs | 10.1 ms (frame 1191) | 7.4 ms (frame 939) |

The same verdict: `fast` met; `accurate` not met in two of five runs (18.0 and 16.9 ms, one frame each: 1101 and 1381, neither of them long in the first set).
Both sets together: `accurate` over in 4 of 10 runs, 10 frames of 15 000; `fast` in none of 10.

### The cause of the long frames

It is not the frame's own work. Measured with a temporary build that also read the thread's processor cycles and, after each frame, timed a fixed calculation that uses no
memory (three more runs, `accurate`):

- The long frames were almost all processor time (frame 815: 16.1 ms elapsed, 16.1 on the processor, 8.9 at its least), so the thread was mostly not kept waiting: the same work ran
  slower. One was a wait (frame 669: 17.0 ms elapsed, 11.1 on the processor).
- The fixed calculation next to them slowed much less (at most about 35 %, against about two times).
- Provoked on purpose, frames 551-850: with a second program on the other hardware thread of the same core the emulation took 2.19x as long (mean 18.8 ms, 200 of 300
  frames over 16) and the fixed calculation 1.02x; with that program on another core both took 1.0x.

So two hardware threads sharing one core, with its caches, are enough to give what was seen, and this is the likely cause of the long frames in the quiet runs. Which program shared the
core at those moments was not recorded. The machine leaves 16 - 10.3 = 5.7 ms for such moments, less than a doubling needs; a less costly picture (the game's scene is the heaviest
part, above) is what would help. The target stays as it is.

## A cheaper picture (issue 273)

2026-12-25, branch `amiga-273-cheaper-picture`, the same computer and workload; a run counts under the rule of issue 268 (less than 8 % other load).

The profile of the heavy scene (samply, 4 kHz, the last 1.9 s of 1300 frames) gave Denise about 28 % and the decoding of the processor's addresses about 18 %. Changed, with the same
output:

- Denise works out a run of pixels, up to where the next group arrives or a plane's data ends, and takes four pixels at a time from it for all planes.
- Sprites are looked at only near the beam's position, and an ordinary palette pixel goes straight from its index to the packed colour.
- A longword in memory is one access on the 68EC020 machines, not two decoded words; Akiko's window is a comparison, not a second decode.
- Small ones: masks for the divisions in the bitplane fetch, the sprite slot from the position, the sound output without modulation, the display window once a lores pixel.

Old and new build in turns, five runs each, least time a frame (some other load): frames 1100-1300 10.23 -> 6.80 ms (-34 %), a black screen 3.26 -> 2.45, all of the 1300 frames 6.35 -> 4.49.

Ten quiet runs of each mode, all with the finished code (4.9-7.7 % other load; two more runs were left out for their load, the `accurate` one with a frame of 20.3 ms):

| | `accurate` median (range) | `fast` median (range) |
|---|---|---|
| Frames a second | 189.6 (181.2-195.4), 3.8x real time | 227.2 (216.9-232.9), 4.6x |
| Mean frame | 5.27 ms (5.12-5.52) | 4.40 ms (4.29-4.61) |
| Worst frame as measured | 14.7 ms (14.0-25.9) | 9.6 ms (9.1-10.1) |
| Runs with a frame over 16 ms | 2 of 10 (25.9 ms, one frame; 21.7 ms, two) | 0 of 10 |
| Worst frame, each frame's least time of the ten runs | 7.2 ms (frame 655) | 5.0 ms (frame 307) |

The goal for the heaviest frame, about 7.3 ms at its least, is met. **Worst frame under 16 ms in every single run: met in `fast`; still not in `accurate`**, but rarer: a set of ten runs just before
the last small change had none over in `accurate` (worst 15.5 ms) and one in `fast` (16.7 ms), so 2 of 20 runs and 3 frames of 30 000, against 4 of 10 and 10 of 15 000 before. The usual
worst frame, near 15 ms, is twice the frame's own cost, as when the core is shared. The frames that are still over took three times their cost or more, which sharing the core
does not explain; issue 276, below, found the cause. The target stays as it is.

The other Amigas gained as well (260 frames from power-on, six runs in turns, before the last small change): `amiga-500` -19 to -20 %, `amiga-500plus` -21 %, `amiga-1200` -12 to -17 %
(time a frame).

Pictures, sound and the machine's state did not change: 237 cases (86 probe disks on the A500 and the A1200, 57 of them on the A500 Plus, one in `fast` on the A500 and
the A1200, three CD32 games in both modes) give
the same hash of every frame's picture and sound and of the saved state at the end as the code before.

## Why a rare frame takes three times its cost (issue 276)

2026-12-25, branch `amiga-276-long-frames`, the same computer, `accurate` unless said. **Two things at once: the processor core is shared, and Windows makes the thread wait.** The first cannot be
avoided by the emulator and makes a frame at most about 2.5 times as long; everything above that is waiting, which a higher thread priority nearly ends.

Measured with a temporary program (not in the repository) that took the processor's time stamp and core number every 512 instructions, and between frames the thread's processor cycles,
each hardware thread's idle cycles, page faults, interrupts and every process's cycles. The work is the same in every run, so each slice is compared with its own least time. 13 runs of 1500
frames, 9-19 % other load:

- 52 frames took more than 2.2 times their least. Their time on the processor was never more than 2.47 times it; the rest was waiting. The longest: 31.9 ms for a frame of 6.7 ms = 16.0 ms on the
  processor (2.4 times, in 91 % of the slices) and 15.9 ms of waiting.
- The time on the processor follows how busy the core's other hardware thread is (frames that stayed on one hardware thread):

| Other hardware thread busy | Frames | Median | 95 % below |
|---|---|---|---|
| 0-20 % | 13 814 | 1.03 x | 1.17 x |
| 20-40 % | 741 | 1.21 x | 1.41 x |
| 40-60 % | 506 | 1.37 x | 1.63 x |
| 60-80 % | 436 | 1.58 x | 1.87 x |
| 80-100 % | 1368 | 1.84 x | 2.16 x |

- No page faults in any of the longest frames, and the time was lost over the whole frame and not in one place of the work: it is not an allocation or the disc image.
- No single program is behind the waiting: in the 17 frames that waited over 2 ms it was mostly Windows Explorer, but others ran too.

Provoked on purpose (the emulation pinned to one hardware thread, endless loops at normal priority beside it, frames 551-850):

| | Median slowdown | Largest | Frames that waited over 1 ms | Frames over 16 ms |
|---|---|---|---|---|
| Core shared | 1.97 x | 2.1 x | 0 of 300 | 0 |
| Another program on the same hardware thread | 2.14 x | 8.7 x | 150 | 150 |
| Both | 4.18 x | 6.9 x | 218 | 218 |
| Both, thread priority +2 | 2.00 x | 2.3 x | 0 | 1 |
| Both, in a second set: +1 / +2 | 1.58 / 1.58 x | 2.3 / 2.3 x | 5 / 4 | 8 / 2 |

(The second set's own base was slower, 8.7 ms a frame against 6.6, so its ratios are lower.)

**Change:** the player's emulation thread runs one step above the normal priority (`host::priority`, Windows only, every machine). It is the smallest step and did nearly as much as two. The machine's
code did not change. `rcbench` keeps the normal priority, so its figures stay comparable; `--raised-priority` measures as the player runs.

What it gives without provoking, by the temporary program, normal and +2 in turns under 9-19 % other load: frames that waited over 1 ms 37 in 7 runs against 15 in 6 runs; over 4 ms 3 against 0; the longest
31.9 ms against 19.8 ms.

### Ten quiet runs of each mode

2026-12-25, 10:18-10:22 PM Central, the `rcbench` of PR 277 (the Amiga code on `master` has not changed since). The four variants in turns, ten runs each, 2.0-6.4 % other load; all 40 runs
count, none was left out:

| Median (range) | `accurate` normal | `accurate` raised | `fast` normal | `fast` raised |
|---|---|---|---|---|
| Frames a second | 224.5 (223.9-225.6) | 224.4 (219.6-226.2) | 274.7 (273.3-275.7) | 273.3 (270.9-275.2) |
| Mean frame | 4.45 ms (4.43-4.47) | 4.46 ms (4.42-4.55) | 3.64 ms (3.63-3.66) | 3.66 ms (3.63-3.69) |
| Worst frame as measured | 12.6 ms (7.3-17.3) | 9.2 ms (8.0-13.9) | 6.4 ms (5.7-8.1) | 6.4 ms (5.2-9.6) |
| Runs with a frame over 16 ms | 1 of 10 (one frame) | 0 of 10 | 0 of 10 | 0 of 10 |
| Worst frame, each frame's least time of the ten runs | 6.8 ms | 6.9 ms | 4.8 ms | 4.8 ms |

**Worst frame under 16 ms in every single run: met by this set as the player runs (raised priority), in both modes.** At the normal priority `accurate` missed it in one run (17.3 ms). One run of ten
against none does not prove that the priority made the difference; the lower median of the worst frame in `accurate` points the same way, and in `fast` there is no difference. It is no
guarantee on a busy computer: the heaviest frame, 7.2 ms in the earlier set, times 2.5 is 18 ms with the core shared. The runs are faster than the ten of issue 273 (224 frames a second against
190) with the same machine code; the computer was quieter (2-6 % other load against 5-8 %), and no other reason was looked for.

### Under other load

Before that the computer was in use by other programs all evening. With 10-22 % other load, in turns, four runs each:

| `rcbench` | `accurate` normal | `accurate` raised | `fast` normal | `fast` raised |
|---|---|---|---|---|
| Worst frame, median (range) | 16.4 ms (15.1-21.6) | 15.6 ms (15.1-17.4) | 10.3 ms (9.9-10.6) | 11.1 ms (10.4-11.9) |
| Runs with a frame over 16 ms | 2 of 4 | 1 of 4 | 0 of 4 | 0 of 4 |

Too few runs under too uneven a load to give the change a figure. One raised run left out for its load (30 %) still had a frame of 30.0 ms; it was not looked into.

## A slowdown found by this measurement

The commit that added the CD32 (retroclawd PR 264) made the older Amigas slower as well: about 15 % on the A1200 and 10 % on the A500. Two causes, both removed:
every memory access decoded its address a second time to look for Akiko, which only a CD32 has; and the sprites were worked out for each of the 4 or 8 pixels
of a colour clock, also when no sprite had an edge between lores pixels. The CD32 itself went from 77 to 128 frames a second. Least time a frame,
250 frames from power-on, 12 runs in turns with the build before the CD32 (200 frames, 24 runs for the last column pair):

| | before the CD32 | PR 264 | fixed | | before the CD32 | fixed |
|---|---|---|---|---|---|---|
| `amiga-1200` | 7.84 ms | 9.19 ms | 7.73 ms | | 8.07 ms | 7.71 ms |
| `amiga-500` | 4.04 ms | 4.46 ms | 4.23 ms | | 3.95 ms | 3.58 ms |

Pictures and sound did not change (the three manifests, the sprite and scroll checks, the smoke test).
