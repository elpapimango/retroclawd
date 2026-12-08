# Where the machines spend their time

Part two of the CPU benchmark work (`retroclawd-core`, `docs/superpowers/specs/2026-12-08-cpu-benchmarks-design.md`).
**The per-part shares (CPU, video, sound, bus) are not here yet:** they need a `samply` recording from an administrator
terminal.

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
| `atari-st --accuracy accurate`, EmuTOS, 3000 frames | 257 | 270 | +5 % |
| `genesis`, Sonic 2, 2000 frames | 206 | 244 | +18 % |

`rcd.exe` grows from 63.3 MB to 81.4 MB when everything is built at 3. Naming only the hot crates would cost less; which
those are is what the recordings will show.

The A1200 as shipped ran below the 50 frames a second it needs on this PC under that load.
