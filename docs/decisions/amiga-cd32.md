# Amiga CD32: decisions and facts (issue 131)

2026-12-24. What passes and what was skipped: `STATUS.md`.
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

- The drive's seek time is not modelled (fact AK14): the reference's follows no rule that could be measured, and the real one is SKIPPED (hardware-only).
- Tools (retroclawd-tools, its `docs/decisions/amiga-cd32.md`): no disc template, because a bootable disc holds Commodore's trademark file.
- A pressed button pulls a pot pin low even when POTGO drives it high (fact I11): found because the ROM's CD player saw no Play or shoulder button. It
  holds for the A500 and A1200 mouse buttons too (probe `p86_potgo.s`).
- AGA sprites use BPLCON4's banks, BPLCON3's pixel sizes and SPRxCTL's fine positions (fact A15): found because Dangerous Streets' title line had the
  wrong colour. It changes no smoke hash and no A1200 comparison.
- Every Amiga declares its two sound channels to the host. Unset, the host took them for one: the window and `--dump-audio` played every Amiga at half
  speed and pitch since the first sound (2026-12-05). Found by the `S4-cd-audio` scenario; the earlier sound checks read the machine crate directly.

## Facts
Rows A13-A15, AK1-AK14, CP1-CP4, CT8 and I11 of `machines/amiga/docs/hardware-facts.md`; public sources in `machines/amiga/docs/sources.md`.

## Compared with the reference (at double speed, same frame number unless said)
Pictures count as equal when no channel of any pixel differs by more than 8. Blank frames are left out: an earlier version of this list counted some.

| Media | Result |
|---|---|
| CD player, audio disc | the panel at frame 700: 12 pixels differ. Play, forward and red send the same commands on the same frames; 440 and 1002 Hz at the same level (RMS 8485, reference 8482), 0.2-0.4 s earlier here (AK14) |
| Start-up animation (frames 380-420) | 4 frames behind the reference; 1194 of 206 640 pixels differ at that shift |
| Dangerous Streets, red button pressed | equal at 800 and 1100-1400; a walking figure in another phase at 1000. Without buttons equal at 1300-1700, 1900-2200, 2400 |
| Alien Breed 3D | equal at 400, 600, 700, 900; then the copy protection asks for a random table entry (354 pixels) |
| Pinball Illusions | equal at 600, 700, 1200, 1400 and 1700; between them the text dissolves in another phase; its white flash comes 16 frames later here |
| Simon the Sorcerer | both titles equal, 200-260 frames earlier here (AK14) |
| Frog Feast | equal except its last 32 lines, which show the memory after its 224-line bitmap: other leftovers there |
| IK+ | equal to frame 1000 with input, then the game plays in both; the opponents move differently |

Known gap: the ROM reads the contents list twice in the reference and once here, so a disc with many tracks boots up to 40 frames later there. Cause not found.
Not modelled: the error answers in AK5, the MPEG (FMV) cartridge.

Speed: the worst frame is judged by each frame's least time over five runs, reason: the computer could not be had idle and the work of a frame is the same in every run. The runs as measured are recorded too (`docs/bench/amiga-cd32.md`). Since issue 268 the single runs on a quiet computer are the verdict (`fast` met, `accurate` not in four of ten, in two of ten after issue 273, and in the ten of issue 276 one at the normal priority and none at the player's raised one), and the least time only shows the machine's own cost.

Thread priority (issue 276): the player's emulation thread runs one step above normal on Windows, for every machine, reason: at the normal priority another program can take the processor away in the middle of a frame; one step did nearly as much as two. The bench keeps the normal priority unless `--raised-priority` is given, reason: its older figures stay comparable.
