# Amiga CD32 speed (`rcbench cd32`)

Headless, the machine crate called directly: no window, no host pacing, no audio device; the audio is drained every frame. Real time = 49.92 frames a
second (PAL).

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, AVX2), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Date and build | 2026-12-24, branch `amiga-cd32-bench`, `cargo build --release -p rcbench`, rustc 1.100.0 |
| Workload | Dangerous Streets (RomM 9903, CHD), 1500 frames from power-on, `tools/bench/scripts/cd32-dangerous-streets.txt` |
| Other load | 24-30 % of the computer during every run: it was **not idle** (other builds and programs) |

## Results, five runs of each mode, taken in turns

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
same in every run, so its least time over the runs (`rcbench --frame-times`) is its cost. To be repeated on an idle computer.

The heaviest part is the game's scene at frames 1100-1300, 11.4 ms a frame against 3.7 for a black screen. It is the picture and not the processor: the
black frames 901-1000 run the most instructions (65 000 a frame), the scene 48 000.

Through the program (`tools/speed_test.py --only amiga`, best of 3 runs, 600 frames): `amiga-cd32` 158 accurate / 163 fast, `amiga-1200` 113 / 100,
`amiga-500` 212 / 218, `amiga-500plus` 223 / 221.

The reference, for context only: PUAE takes 9.9-10.2 s for the same disc and number of frames (about 150 a second, without the button script and with the
comparison script's reading of its memory each frame); ours takes 11.7 s.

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
