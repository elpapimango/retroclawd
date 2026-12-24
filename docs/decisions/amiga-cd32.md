# Amiga CD32: decisions, facts and what is left (issue 131)

**In progress (2026-12-24).** The machine runs; "Left to do" at the end lists the open steps of the `add-machine` skill.
Started from retroclawd `b92ada7b`, retroclawd-tools `e41d9e0`, retroclawd-core `53961b0`. Issues and pull requests that touch it: 131, 205 (CDTV), 238, 236, 159; 244.

Reference: PUAE libretro core `puae_libretro.dll`, SHA-256 `ff5bd32bda083502332a45651cb21f9dbf5cc7142560a013e6b94eb59c188e1f`, a black box.
ROMs (RomM firmware 388, 390): SHA-1 `3525be8887f79b5929e017b42380a79edfee542d`, `5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f`.

## Decisions
- `cd_speed = drive` is the default: the ROM driver sets the double-speed flag only for 150 sectors/s, so an unflagged read runs at 75/s. The reference always
  reads 150/s; compare with `cd_speed = double`. The real drive's rate: SKIPPED (hardware-only).
- No keyboard and no floppy in the profile: a CD32 has neither without an expansion. Port 1 is a mouse until pad 2 is used; pad 1 is in port 2.
- The save memory is one file for every game (`backup_ram`), as the console has one EEPROM.
- The 1 MiB file with both ROMs in one is not accepted: the two separate files are on RomM.
- Clean room: a web search summary showed a few lines derived from another emulator's comments (what `$B80004/08/10/14` mean). The file was not opened, and
  each fact was established again from the CD32's own ROM driver and probes.
- `docs/firmware*.md|toml`: this worktree has no `roms/` folders, so existing rows were kept as they were and only the CD32's were added.

## Facts (to become rows of `machines/amiga/docs/hardware-facts.md`; the code cites these numbers)
[O] = seen in the reference or in the ROM's own driver, [H?] = not confirmed.
- AK1 Akiko at `$B80000-$B87FFF`, repeating every 64 bytes; `$00` reads `$C0CACAFE`.
- AK2 `$04` INTREQ (read only), `$08` INTENA (mirror `$0C`). Bits: 31 subcode, 30 always set, 29 answer bytes waiting, 28 RX index = compare, 27 TX index = end
  (both levels), 26 sector arrived (acknowledged by any `$20` write), 25 overflow (never seen).
- AK3 `$24` control: 31 subcode, 26 sector DMA, 23 C2P flag; the driver writes `$79000000`.
- AK4 `$10` slot base (64 KiB aligned, 16 x 4096), `$14` ring page (1024 aligned: +0 RX, +$100 subcode, +$200 TX), `$18` subcode offset, `$19` TX index, `$1A` RX index,
  `$1D` TX end, `$1F` RX compare, `$20.w` free slots (writes OR in), `$28` last byte. Command lengths without checksum, 0-10: 1,2,1,1,12,2,1,1,4,1,4; bytes sum to `$FF`.
- AK5 Answers 2-3 scan lines after the command; a waiting answer blocks the next command. 2 pause `x2 01`, 3 unpause `x3 01`, 4 play/read `00`/`02`/`42` (no disc `01`),
  5 LED none, 6 Q (16 bytes), 7 `01 "CHINON  O-658-2 24"`; door report `0a 01`/`0a 00` at power-on, again after the first command 7, and on a disc change.
  The reference's link stalls while `$24` bit 26 is set; ours does not. Error answers `x5 89`, `05 89`, `x5 81`, `10 ef` were seen and are not modelled.
- AK6 Contents packets `06 0a 00 ctl 00 point 99 24 FF 00 PM PS PF 00 00 ck`, each three times: A0, tracks, A1, A2; ctl 41 data, 01 audio.
- AK7 Sectors go to the highest free slot, 2352 bytes, first long = running number (5 bits); delivery waits for a free slot and bit 26. Command 4 byte 7: `$80` data,
  `$03` lead-in, `$04`/`$08` scan (4 sectors a sector here [H?]); byte 8 bit 6 = double speed.
- AK8 C2P at `$38`: 8 writes, then 8 reads, which repeat. AK9 EEPROM port `$30` (31 SCL, 30 SDA, 15/14 direction), 24C08, 1 KiB, 16-byte pages.
- AK10 Subcode: 96 bytes with Q in bit 6, then `FF FF 00 00`, in halves +0/+128. AK11 CIA-A PA0 low mutes the CD; the overlay is latched off at the first PA0 low [H?].
- AK12 Extended ROM at `$E00000`, repeated at `$A80000` and `$B00000-$B7FFFF`. AK13 A ROM longword costs 6 clocks (the A1200: 4).
- CP1-CP4 Pad: pin 5 low = shift mode, pin 6 rising edge clocks, pin 9 low = pressed; blue, red, yellow, green, forward, reverse, play, 1, then 0s; pin 5 high = a two-button joystick.
- A13 AGA BPLCON1: 3-0/7-4 low scroll, 9-8/13-12 half and quarter lores pixels, 11-10/15-14 16 and 32 lores pixels; a wide fetch starts at the scroll value modulo the fetch
  width whatever DDFSTRT is (replaces A9's "32-bit delay [H?]", corrects V14 for AGA). A14 planes = slots in a fetch group (lores 8, hires 4 x width, super-hires 2 x width, at most 8).
  [O] `scenarios/cd32_scroll_check.py`: 276 of 276 cases equal.
- CT8 The 68EC020 reads a custom register at the end of the read cycle (corrects P9 for the A1200); Alien Breed 3D hangs without it.
Public sources: mrdictionary.net/PSCD32 (gamepad page, diary 2019-09), forum.amiga.org topic 51616, eab.abime.net threads 81114 and 64225 (search summaries),
github.com/vs-sr-dev/cd32-universe-doc, the CD32 ROM 40.60 itself.

## Compared with the reference (at double speed)
CD player boot: frame 200 exact, 300 30 px, 500/600 12 px. Exact at most sampled frames of 300-900: Alien Breed 3D, Dangerous Streets, Pinball Illusions, Simon the Sorcerer (the others
are a different fade or animation phase). IK+ black in both for 900 frames. Frog Feast differs in the junk below its 200-line picture.
Known gap: the ROM reads the contents list twice in the reference and once here, so a disc with many tracks boots up to 40 frames later. Cause not found.

## Left to do
1. Tests: adapter (profile, pads, save memory file, floppy refused), machine (map, state, reset keeps the disc), chips (A13, A14, CT8).
2. With the ROM: save states, save memory round trip, pad input, CD audio against the reference, debug on/off equality, IK+ past 900 frames.
3. The A1200 again after the Denise, Agnus and CT8 changes: manifest, smoke hashes, `speed_check.py` (lores8, hires4).
4. `tools/smoke_test.sh` for every machine and a baseline for `amiga-cd32`; `amiga-cd32.manifest.toml`; bench; clippy with and without `debug`; fmt.
5. retroclawd-tools: `docs/coverage.md` row, `rcb` template or a decision for each gap (branch `amiga-131-cd32`, nothing changed yet).
6. The facts above into `hardware-facts.md` and `sources.md`; STATUS.md, both CLAUDE.md files, benchmarks.
