# Sega Master System and Game Gear decisions (2026-12-11, branch `master-system`)

Started from: retroclawd `master` 428230f, retroclawd-core `main` b355982, retroclawd-tools `main` 2ba7fc4 (the owner's tools checkout is on `nes-snes-rcrom` and was not touched).

## References (black boxes)

- **Genesis Plus GX v1.7.4 (60bee4c), libretro core, `genesis_plus_gx_libretro.dll` SHA-256 `8865e4e880e726e3ac91f6fc66858375984f4f3ea19ee696e744e8ebab4c583e`**, driven only through `tests/refharness` and `rctools/scripts/libretro_run.py` (video, RAM, audio). Reason: it is the main reference of the Sega family, it runs SMS and Game Gear, and its frame rate (59.9227 Hz NTSC) was measured equal to ours.
- gearsystem and PicoDrive cores exist in the same RetroArch folder and were not used. Reason: one reference was enough for the pictures; a second is the next step for the open timing items.

## Decisions

- **The SMS and Game Gear are a new `sms-family` crate in the `sega` cargo feature, not more ids in `sega-family`.** Reason: `sega-family` is the 68000 Mega Drive glue (1 600+ lines, two CPUs); the SMS shares only the SN76489.
- **A new `sms-vdp` chip crate; the Genesis `vdp` is not reused.** Reason: mode 4 (TMS9918 derived) has different memory, 12-bit/6-bit palettes, 8 sprites a line and no DMA; sharing would add switches to a 1 000-line chip.
- **Reuse `sn76489` (one added method, `channel_outputs`) and `rc-z80` 0.1.0 unchanged.** Reason: the PSG is the same part; the CPU core already passes its suites.
- **Ids `sega-master-system` and `sega-game-gear`.** Reason: maker-first naming (see TODO "machine ids named by maker for Sega"); both are listed as consoles in `machine_kind`.
- **BIOS is optional (`rom_bios`, `bios = auto|off|on`).** Reason: the machines boot cartridges without it and the reference's pictures match with none (Alex Kidd, Alien Syndrome and others from frame 60). The BIOS hashes are in `machines/sega/firmware.toml` (RomM firmware 309/311/312/292).
- **Without a BIOS the machine starts as the BIOS leaves it: stack pointer `$DFF0`, memory control `$A8`, RAM byte 0 = `$A8`.** Reason: Ace of Aces needs the stack (black screen without it) and the reference's RAM holds `$A8` at `$C000` from frame 1 (Sonic 2, Golden Axe Warrior).
- **Line counter and line interrupt rise at cycle 43 of the line, frame flag at cycle 8 of line 192/224/240.** Reason: scanned against the reference: Altered Beast's split title needs the line event at 50 or earlier, Spider-Man's play screen at 36 or later; 43 is the middle. Frame flag 24 fixes ten games and breaks Spider-Man, Fantasy Zone and Time Soldiers, so it stays at 8. Open: the real chip's interrupt timing is not one cycle count (see the facts file, V5/V6).
- **One 8 KB cartridge RAM option `sram`, saved to `saves/<id>-<fnv1a>.sav` when changed.** Reason: same convention as the other families.
- **Scenario manifest uses `similarity` with `max_mad = 3.5`.** Reason: the reference outputs 5/6-bit expanded colours and the machine 2-bit levels; the sweep scripts compare after reducing ours to the reference's precision and find 0 differing pixels.
- **Not done, recorded:** YM2413 FM sound unit (Japan), SG-1000 / SC-3000 (TMS9918 legacy modes; `.sg`/`.sc` files are skipped), Korean and other exotic mappers, 3-D glasses, light phaser, paddle, sports pad. Reason: none is needed by the owner's 259 SMS and 246 Game Gear games for the first PR.
- **Debug features reuse the family's debug hooks only (registers, disassembly via `rc-z80`, address spaces main/vram/cram, memory read).** Reason: the debugger inventory in `apps/retroclawd` already provides stepping, breakpoints and trace for any machine that answers these requests.

## Tools (retroclawd-tools), recorded, not changed in this branch

- `rcasm` and `rcdis` already support the Z80. `rcld` has no SMS/GG layout target, `rcrom` does not read the `TMR SEGA` header, `rcasset` has no SMS 4-bit planar tile format, `rcb` has no SMS template. **Decision: each is a follow-up in retroclawd-tools (a separate repository with its own branch rules), listed in TODO.md.** Reason: nothing in the machine needs them, and the tools repository was not touched while the owner's checkout is on another branch.
