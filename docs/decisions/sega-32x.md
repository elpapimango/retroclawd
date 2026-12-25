# Sega 32X (issue 132): decisions and state

Branch `sega-132-32x` in retroclawd, retroclawd-core and retroclawd-tools; nothing pushed or published. Results: `docs/bench/sega-32x.md`,
`STATUS.md`. Facts: section 15 of `machines/sega/docs/hardware-facts.md`.

## Start

- 2026-12-24: retroclawd `b92ada7b` (rebased onto `ae09a9db`, pull request 245), retroclawd-core `53961b0`, retroclawd-tools `24c48e4`,
  each the default branch's tip.
- Related pull requests: retroclawd 245, 244, 89, 83, 63, 56, 46, 26, 21, 20, 13; tools 23, 18, 17. Issues 132 (this), 133-136. No
  pull request was open.
- Clean room: written from "32X Hardware Manual" (MAR-32-R4-072294), "32X Hardware Information" (MAR-25), "SH7604 Hardware
  Manual" rev. 4.0 and "SH7000/SH7600 Series Programming Manual" (1994). No emulator source is read, `refsrc` included.

## References (black boxes)

- PicoDrive libretro 2.05 `1890c29`, SHA-256 `86e453c2f417a1a5f6e11a85c44e0880755ede85383f5e4af1ff0c512aa40359`.
- MAME 0.289 (driver `32x`), `mame.exe` SHA-256 `af6966108d9b52c22465c6d50f4e5d50cc371b50f2d27dc443935f287aad37a3`.
- For `p51_div_zero` also Genesis Plus GX, BlastEm and clownmdemu (the libretro cores the Genesis probes use).
- BIOS SHA-1: 68000 `dbebd76a448447cb6e524ac3cb0fd19fc065d944`, master `1e5b0b2441a4979b6966d942b20cc76c413b8c5e`, slave
  `4103668c1bbd66c5e24558e73d4f3f92061a109a` (RomM firmware 407, 408, 406).

## Decisions

The machine:
- Id `sega-32x` (alias `32x`), a third machine of `sega-adapter`: it is a Genesis with something on its cartridge port, as the Mega-CD is.
- A new crate implements `genesis::Expansion`; the trait's methods get the cartridge, because both SH-2s read it too, and a hook
  that composes the 32X picture with the VDP's.
- The real BIOS files are required (`--firmware auto`): games check what they leave in the communication registers.
- A Mega-CD with a 32X is not supported: a different machine, with games of its own.
- The options `lock_on`, `tmss` and `interlace_output` of the Genesis are left out: no 32X cartridge uses them.
- The host's reset is a full reset of the 32X (no VRES interrupt to running SH-2s): the host has only one kind.
- The 320 dots of the 32X lie over a 256-dot console picture stretched to 320: no game was seen to do this.
- Breakpoints work on the 68000 only: the host has them for a machine's main CPU, as with the other machines' second CPUs.
- Every address has a fact (X11, X12), so the 32X never stops the machine; the console's own unmapped addresses still do.

Processors:
- `rc-sh2` is the whole SH7604 (cache, DMA, divider, timers), because 32X games program those parts directly.
- No SingleStepTests suite exists for the SH-2: probe cartridges run in MAME and PicoDrive check it. `insn`: equal to MAME in all but
  seven saturating MAC rows. `mac`: the references disagree with each other there; `rc-sh2` follows the Programming Manual.
- The watchdog's flag clears when 0 is written, read before or not: both references do (`open`), and Star Wars Arcade never reads it.
- Both SH-2s run to the 68000's clock x 3/7, the one that is behind first, 16 clocks ahead of the other at most (`accurate`) or 48 (`fast`).
- Waits for the bus the two SH-2s share are modelled in `accurate` only. The 68000's competition for the cartridge is not: the manual
  gives no figures.
- An SH-2 that only waits (a loop that returns to the same state, reads at most six places and writes nothing) is parked until a place it
  reads changes. The bus it would have used is charged to the other as an average. Without it two busy loops cost half of the time.
- `rc-m68k` 0.4.4: a division by zero stacked the wrong address (fitted to one SingleStepTests case that contradicts the manual and five
  emulators); After Burner Complete hung on it. Every machine with a 68000 gets this: see rule 14 below.

Sound and picture:
- The references differ fourfold in the 32X's loudness (`tone`); ours lies near the middle of the two.
- FEN's refresh pulse is modelled (Metal Head waits for it); the time it takes from a fill is not.

Tools and documents:
- SH-2 code has no relocatable object form in `rcasm`: programs are assembled to images; `rcld` has no SH-2 relocations.
- The cartridge's security code is Sega's and is never committed; probes take it from a cartridge of the owner's.
- `docs/firmware-registry.toml` got its three rows by hand: generating it anew needs every machine's `roms` folder.
- `--firmware auto` takes a file out of a zip on the RomM server (`archive_sha1`, `entry` without `url`): the server holds the three programs zipped.
- `origin/master` was merged into the branch at the end: five small conflicts, and CD32 could be checked with the changed 68000.
- `rcbench` has the workload `32x`, with the picture composed and the sound taken in each frame.

## Boot sweep against PicoDrive (2026-12-24, 1500 frames, `scenarios/32x/sweep.py`)

All 33 games fetched from RomM platform 108 run to their title or attract mode. What the sweep found and what was wrong:

| Game | Was | Cause |
|---|---|---|
| NBA Jam TE, NFL Quarterback Club | the game's error screen | serial EEPROM boards not in the table (H14) |
| Motocross, Pitfall, FIFA 96 | stopped with a report | accesses to addresses without a fact (X11, X12) |
| Metal Head | black | waits for FEN, not modelled (X29) |
| Star Wars Arcade | black | the watchdog's flag was not cleared unread |
| After Burner Complete | froze at frame 625 | division by zero in `rc-m68k` |

Frame numbers differ from the reference's: boot takes other times, and scenes that depend on the SH-2s' speed drift. Static screens (logos,
titles, licence texts) are equal. PicoDrive keeps no bus waits, so its speed is no measure of ours.
