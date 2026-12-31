# Where the machines spend their time

Part two of the CPU benchmark work (`retroclawd-core`, `docs/superpowers/specs/2026-12-08-cpu-benchmarks-design.md`).
No code was changed for it. 2026-12-08, AMD Ryzen 9 5900HX, Windows 11, rustc 1.100.0.

**Since these recordings** the release profile was changed to `opt-level = 3`, fat LTO and one codegen unit (candidate 2
below): Amiga 500 +54 %, Amiga 1200 +41 %, Atari ST +19 %, Mega Drive +29 % frames a second. The shares are from the old
build (`opt-level = "s"`).

## Every machine, frames a second

2026-12-12, `python tools/speed_test.py`: release `rcd`, headless, fastest of 3 runs of 600 frames, on the start-up screen (or the cartridge or disc the
script names). Same computer (Ryzen 9 5900HX), after the Atari 8-bit work of 2026-12-12 and the Master System sound-buffer fix. Another computer, a
window or a busy game gives other numbers; a browser running alongside moved single results by up to 15 %. Every machine is above the 60 the owner requires.

| Machine | fast | accurate |
|---|---|---|
| `amiga-500` / `amiga-500plus` | 189 / 176 | 191 / 181 |
| `amiga-1200` | 127 | 108 |
| `atari-800`, `800xl`, `65xe`, `130xe` | 207-209 | 210-213 |
| `atari-st` / `ste` / `mega-st` | 500 / 498 / 505 | 443 / 442 / 444 |
| `sega-genesis` / `sega-cd` | 497 / 298 | 505 / 308 |
| `neogeo`, `pcengine`, `pcengine-cd` | 588, 599, 513 | |
| `nes`, `snes` | 495, 358 | |
| `sega-master-system`, `sega-game-gear` | 1786, 1662 | |
| `vic20` | 985 | 875 |
| `c64` / `c128` | 1481 / 1467 | 559 / 578 |
| `cpc464`, `664`, `6128`, `464plus`, `6128plus`, `gx4000` | 2135-2308 | |
| `zx81`, `zx-spectrum`, `128`, `2a3` | 6250, 4412, 4380, 4027 | |

Before this table (2026-12-08): Amiga 1200 97 / 75, Atari 8-bit 86-90 / 83-94, Atari ST 314-360, Mega Drive about 334; the release profile, the Amiga
sprite and per-instruction changes and, on 2026-12-12, GTIA and ANTIC shortcuts (Atari 8-bit 141-145 to 207-213, picture and sound unchanged) account
for the difference. Through `rcd` the Master System ran 63 for a few hours: its undrained sound buffer was trimmed one sample at a time (fixed, 1846).
The lesson: measure through the program, not only the machine crate.

What the two changes after the release profile gave, same computer:

| Change | Effect |
|---|---|
| Amiga sprites skipped where there are none | A500 +38 %, A1200 +35 % (probe); with the next one, in `rcd`: A500 91 to 128, A1200 56 to 76 |
| Crash flag atomic, cheaper instance lookup (pinned to one core) | ZX Spectrum +52 %, C64 +18 %, Atari ST +6 %, Mega Drive +4 % |

The Atari ST gained much less than the shares below suggested (34 % "app glue"): the samples counted to `adapter_step_inner` were not all removable cost.

## Shares of CPU time

| | `amiga-500` | `amiga-1200` | `atari-st` accurate | `genesis` |
|---|---|---|---|---|
| CPU core | 3 % (`mc68000`) | 12 % (`m68k`) | 7 % | 12 % (68000 9, Z80 3) |
| Video | 67 % (`denise` 58, `agnus` 9) | 51 % (`denise` 45, `agnus` 7) | 20 % (`st_shifter`) | 41 % (`vdp`) |
| Sound | 9 % (`paula`) | 8 % (`paula`) | 1 % | 20 % (`ym2612`) |
| Bus, timers, machine | 17 % | 21 % | 37 % (`atari_st` 34, MFP 3) | 14 % |
| App glue | 3 % | 7 % | 34 % | 11 % |
| Windows and under 0.5 % | 1 % | 1 % | 1 % | 2 % |

* All four are `rcd` runs. The Amiga's share of glue is small because its chip set does far more work per instruction.
  The `amiga` crate share includes the audio mixer (about 1 %), and `agnus` is counted as video although it also times DMA.
* The Amiga runs show the Kickstart screen, the ST the EmuTOS desktop, the Mega Drive Sonic 2. Games will weigh differently.
* Standard library time (hash maps, locks, `memcpy`, 128-bit division) is counted for the crate that called it.
* `genesis`' glue is `sega_adapter_impl` and `adapter_api`; the ST's is `atari_st_adapter_impl`, `adapter_api` and `retroclawd`.

## What to optimise, in order

1. **Work done around every instruction by the app** (ST 34 %, Mega Drive 11 %, A1200 7 %, A500 3 %; every machine). Each step calls
   `adapter_api::guard::has_crashed()`, which locks a global mutex and clones an `Option<String>`, then locks the adapter's
   state mutex and looks the instance up in a `HashMap` with the default (SipHash) hasher. An atomic flag for the crash and
   a cheaper way to the one instance would remove most of it; the same pattern is in all the adapter crates.
2. **Compile setting** (done, see above; the first measurement is below).
3. **Amiga sprites** (`denise::sprite`: `sample`, `value`, `collide`; 29 % on the A500, 22 % on the A1200). All eight are
   examined twice every colour clock, also when none is armed. Collision rules between playfields must keep working.
4. **Pixel output:** `Denise::next_pixel_index` (12 %), the Mega Drive's line renderer (`render_line_indexed`,
   `plane_px_cached`, `plane_tile_row`; about 20 %), `Shifter::draw` (17 % of the ST).
5. **YM2612** (20 % of the Mega Drive).
6. **ST timing:** `MfpClock::ticks_at` and `cycle_for` divide 128-bit numbers (3 %); the event scheduler's `BinaryHeap`
   shows several percent.
7. **CPU cores** come last for these machines: at 3 to 12 % of the time, a core made twice as fast would give 2 to 6 %.
   Their own profiles are in `retroclawd-core/docs/benchmarks.md`.

## How it was measured

Build with symbols, record from an administrator terminal, summarise with `retroclawd-core`'s script (do not rebuild in
between):

```
CARGO_PROFILE_PROFILING_STRIP=false cargo build --profile profiling -p retroclawd
samply record --save-only -o amiga-500.json.gz -- target/profiling/rcd amiga-500 --firmware auto --headless --frames 1500
samply record --save-only -o amiga-1200.json.gz -- target/profiling/rcd amiga-1200 --firmware auto --headless --frames 1500
samply record --save-only -o atari-st.json.gz -- target/profiling/rcd atari-st --firmware auto --execution-mode accurate --headless --frames 6000
samply record --save-only -o genesis.json.gz -- target/profiling/rcd genesis --rom <Sonic 2> --headless --frames 3000
python ../retroclawd-core/tools/profile_summary.py genesis.json.gz
```

## Compile setting: `opt-level`

The release profile builds for size (`opt-level = "s"`) and lists the packages that get `opt-level = 3`. Not on that list,
among others: `rc-m68k`, `rc-mos6502`, `huc6280` and the Amiga, Mega Drive and PC Engine chip crates (`agnus`, `denise`,
`paula`, `vdp`, `ym2612`...).

2026-12-08, AMD Ryzen 9 5900HX, Windows 11, rustc 1.100.0, web browser running. Headless, fastest of five runs, frames a
second (including start-up). "All 3" is `CARGO_PROFILE_RELEASE_OPT_LEVEL=3`.

| Machine and run | As shipped | All 3 | Change |
|---|---|---|---|
| `amiga-500`, Kickstart 1.3, probe example, 600 frames | 62 | 83 | +32 % |
| `amiga-1200`, Kickstart 3.1, probe example, 600 frames | 46 | 58 | +26 % |
| `atari-st --execution-mode accurate`, EmuTOS, 3000 frames | 257 | 270 | +5 % |
| `genesis`, Sonic 2, 2000 frames | 206 | 244 | +18 % |

`rcd.exe` grows from 63.3 MB to 81.4 MB when everything is built at 3. Adding only the hot crates would cost less: from
the table above `denise`, `agnus`, `paula`, `rc-m68k`, `cia-8520`, `vdp`, `ym2612` and the adapter crates.

The A1200 as shipped ran below the 50 frames a second it needs on this PC under that load.

## The thinnest machines, 2026-12-31 (issue 154)

`tools/speed_test.py`, frames a second, before and after; pictures, sound and (Atari 8-bit) the frame hash are byte-identical in
12 Atari 5200 games, 4 HuCards and 3 SNES games.

| Machine | Before | After | What changed |
|---|---|---|---|
| Atari 8-bit, 5200 | 184 | 234 | ANTIC finds its fetch slots by shifting and once a clock, draws the wide modes a colour clock at a time; POKEY skips the timer loop between events |
| PC Engine | 600 | 680 | the colour encoder looks colours up |
| PC Engine CD | 490 | 535 | the same |
| SNES | 350 | 359 | the priority list is walked once a line, not for every pixel |

Slowest now: Amiga 1200 accurate 137, 32X 141, Amiga CD32 206. Their profiles are flat: on the A1200 no function has more than 6 % of
the time (`chip_cycle`, `read`, `decode`), on the 32X the SH-2 cache lookup has 14 % and is already without branches. A profile without an
administrator: Visual Studio's `VSDiagnostics.exe start 8 /launch:... /loadConfig:AgentConfigs\CpuUsageHigh.json`, `stop`, unzip,
`samply import`, then `tools/profile_top.py`.
