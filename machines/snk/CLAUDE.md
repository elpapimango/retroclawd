# CLAUDE.md

The SNK family repository of retroclawd (`machines/snk` in the host). Machine families are shared libraries loaded by the host
through the family ABI; this repository will hold the Neo Geo (MVS/AES cartridge, id `neogeo`).

## Status (2026-10-31)

**The games boot and show their screens.** `neogeo-adapter` (library `neogeo_adapter`, machine id `neogeo`) runs the real
BIOS (`neogeo.zip`, firmware 259 on RomM) and a cartridge set: the NEO-GEO logo screen, then Cyber-Lip's title and attract mode, Fatal Fury's
title and Aero Fighters 2's staff roll, all like FinalBurn Neo's pictures, and with sound: the YM2610 (`crates/chips/ym2610`: timers, SSG,
FM, ADPCM-A, ADPCM-B) plays the BIOS jingle and the games' music at about the reference's level (`docs/neogeo-gaps.md`).
Run it: `retroclawd neogeo --firmware auto --rom romm:7017` (the system set is found on RomM by `firmware.toml`, option `rom_bios`), or
`retroclawd neogeo --rom cyberlip.zip --rom-bios "neogeo.zip#*"` (the `#*` hands the zip on whole; the game `--rom` is a path or `romm:<id>`).

Crates: `formats/neo-set` (a game zip into its P, S, C, M, V regions), `machines/neogeo` (`Bus`: the 68000's map and registers; `Sound`:
the Z80's map, ports, command/reply latches, YM2610 registers; `video`: the fix layer and sprites; `system::NeoGeo`: both CPUs in master
clocks, set loading, keys, picture), `families/neogeo-adapter` and `plugin-dlls/neogeo` (the C ABI). Facts: `docs/hardware-facts.md`
N1-N35. `neogeo.manifest.toml`: 5 scenarios pass, no gap (S1 Cyber-Lip title, S3 Fatal Fury and Aero Fighters 2, S4 the BIOS's silence, S6 the frame
length). Goldens are FinalBurn Neo's, made by `scenarios/capture_neogeo_goldens.py` (needs `roms/neogeo.zip` and the sets in
`software/sets/`, both git-ignored).

Measuring programs: `scenarios/probes/run_probe.py X.asm` puts a 68000 program (`lspc.asm`: interrupt lines, timer modes, loop timing) into a patched Cyber-Lip and runs it here and in FinalBurn Neo (its `fbneo-allow-patched-romsets`, from a private system folder), printing the work RAM it leaves side by side.
Probe: `crates/machines/neogeo/tests/bios.rs` (ignored; env `RC_NEOGEO_ZIP`, `RC_GAME`, `RC_FRAMES`, `RC_OUT` (a PPM), `RC_LIST`, `RC_AT`, `RC_STACK_AT`, `RC_DUMP_WORK`).
The LSPC timer interrupt is in (fact N41). Every official cartridge board is in since 2026-12-31 (`neo-set/src/carts.rs`: one table by game
number; `neogeo/src/protection.rs`), the picture is drawn line by line (N66), and no address stops the machine any more (N55; `RC_LOG_ACCESSES`
lists the ones nothing answers). `scenarios/sweep.py SET.zip...` compares sets with FinalBurn Neo; the whole library was, see `docs/neogeo-gaps.md`. Save states, the backup RAM file (`backup_ram`, default
`saves/neogeo-backup.bin`, `none` for no file) and the memory card (`memory_card FILE`, `memory_card_protect`) are in since 2026-11-27.

`snk-neo-geo` is the home console (AES) and `snk-neo-geo-mvs` the arcade board since 2026-12-29 (fact N60): `Bus::console`; manifests
`neogeo-aes.manifest.toml` and `neogeo.manifest.toml`. A probe runs as the console with `run_probe.py X.asm --aes`.

## Rules (same as the other families)

- Clean room: no code, tables or constants copied from FBNeo or any emulator; reference sources are read for understanding only.
  Every hardware fact is a row in `docs/hardware-facts.md` with its source tag.
- Never commit ROMs, BIOS sets, goldens, datasheets or oracle cores. The owner's RomM holds the BIOS (firmware id 259) and the
  game sets (platform 79); `retroclawd romm games 79` lists them.
- `#![forbid(unsafe_code)]` in chip and format crates; machine time only from the scheduler.
- Oracle: `rctools/scripts/libretro_run.py` with `RetroArch-Win64/cores/fbneo_libretro.dll` and
  `--system-dir RetroArch-Win64/system` (the BIOS is in its `fbneo/` folder).
- Commits end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.
