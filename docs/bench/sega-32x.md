# Sega 32X speed (tools/bench, `rcbench 32x`)

Headless, release profile, the machine crate called directly: a frame is the emulation, the composed picture and the sound taken out. Medians of
five runs, lowest and highest in brackets.

| Field | Value |
|---|---|
| Machine | AMD Ryzen 9 5900HX (8 cores, 16 threads, AVX2), 63.4 GB RAM, Windows 11 Pro 10.0.26300 |
| Commit | `bc69ea99` (branch `sega-132-32x`), `rc-sh2` 0.1.0 and `rc-m68k` 0.4.4 from the core branch |
| Build | `cargo build --release -p rcbench`, rustc 1.100.0; no vector code in the 32X |
| Workload | the first 900 frames from power-on (BIOS, logos, title, attract mode), no input |
| Load | the whole computer 9 to 11 % busy during a run, ours being 6; a run that saw more than 14 % was dropped and done again (6 were) |

| Game | Mode | fps | Real time | Mean frame | Worst frame | Peak heap | Frames over 16 ms, all runs | Runs |
|---|---|---|---|---|---|---|---|---|
| Doom | accurate | 154.3 (152.5-154.9) | 2.58x | 6.48 ms | 8.2 ms (7.8-9.2) | 8.3 MB | 0 | 4 |
| Doom | fast | 154.1 (153.1-155.3) | 2.57x | 6.49 ms | 10.0 ms (7.7-10.8) | 8.3 MB | 0 | 5 |
| Virtua Racing | accurate | 187.7 (185.5-189.6) | 3.13x | 5.33 ms | 9.9 ms (9.2-23.7) | 8.3 MB | 1 | 5 |
| Virtua Racing | fast | 192.0 (191.4-193.5) | 3.20x | 5.21 ms | 9.2 ms (8.8-9.7) | 8.3 MB | 0 | 5 |
| Metal Head | accurate | 117.0 (115.9-118.4) | 1.95x | 8.54 ms | 13.7 ms (13.2-15.9) | 8.3 MB | 0 | 5 |
| Metal Head | fast | 117.5 (116.8-117.7) | 1.96x | 8.51 ms | 14.3 ms (13.3-25.4) | 8.3 MB | 2 | 5 |
| After Burner | accurate | 116.4 (113.8-117.2) | 1.94x | 8.59 ms | 11.4 ms (11.2-24.8) | 6.3 MB | 1 | 5 |
| After Burner | fast | 115.8 (114.5-117.5) | 1.93x | 8.64 ms | 11.6 ms (11.1-12.4) | 6.3 MB | 0 | 5 |
| Star Wars | accurate | 132.4 (131.2-133.5) | 2.21x | 7.55 ms | 11.9 ms (11.1-14.2) | 7.3 MB | 0 | 5 |
| Star Wars | fast | 134.2 (133.8-135.2) | 2.24x | 7.45 ms | 11.8 ms (11.1-12.7) | 7.3 MB | 0 | 5 |

**Target** (real time, worst frame under 16 ms): **met**, median worst frame 8.2 to 14.3 ms. Four frames of 44 100 took longer (16.8 to 25.4 ms), in four
different runs; the same frames stayed under 16 ms in the other runs of that game, so other work on the computer is the likely cause (not proven). The four runs of Doom in `accurate` are joined by the
five made beside the reference (worst frame 7.7 to 11.6 ms).

On a computer busy with other builds (30 % and more) the same frames take up to twice as long: Doom 82 to 122 fps, Metal Head 66 to 97, worst frames 17 to 30 ms.

## What costs time

- Metal Head, After Burner and Star Wars are the heaviest of the 33 in the boot sweep; Doom and Virtua Racing are for scale. Metal Head and After Burner keep both SH-2s busy, so little of their time is parked.
- `fast` gains at most 2 %: what it leaves out (waits for the shared bus, the finer interleave) costs little. It is kept because the option is common to all
  machines.
- Reading the cartridge 16 bytes at a time instead of by the byte was tried: no measurable gain (the SH-2's cache takes most reads), not kept.

## The reference, for context only

PicoDrive 2.05 through `refharness` (it hashes every picture; PicoDrive recompiles SH-2 code to the host's, and keeps no bus waits): Doom 1716 fps, 28.7x real time;
Virtua Racing 1525 fps, 25.4x.

Reproduce: `target/release/rcbench 32x GAME.32x --frames 900 --system-dir FOLDER_WITH_THE_THREE_BIOS_FILES [--fast] [--oracle picodrive_libretro.dll]`.
