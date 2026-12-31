# STATUS: ColecoVision, MSX, PET and Game Boy (issues 249, 201, 257, 250, branch `claude/new-machines`, 2026-12-31)

Decisions and references: `docs/decisions/new-machines-2026-12.md`. **No game was at hand for any of them**: everything below is our own test programs.

**Passes**
- Six manifests, 44 of 44. Pictures against the reference: ColecoVision (Gearcoleco) and MSX (blueMSX) 0 pixels differ; PET (VICE) 0 but for the 2001's free-memory
  line; Game Boy (MAME) 55 and Color 247 of 23040, a sprite rule where ours follows Pan Docs. Game Boy processor: 420 instructions, values and times equal to MAME's.
- Unit tests, clippy both ways, smoke test (46 older cases unchanged, 8 new), `pipe_check.sh` 49 of 49 (the ZX80 not run, no ROM), speed 884 to 3175 frames a second.
- retroclawd-tools pull request 34: `rcld` and `rcb` for the PET, MSX and ColecoVision, each template run here and reassembled from its disassembly.

**Open**
- What only a game shows: bank chips, timing inside a line, copy protection (the "Open" part of each facts file).
- The PET 2001 cannot use a disk (BASIC 1's own IEEE routines; VICE patches the ROM). No PET tape recording, option ROMs, MSX disk drive or MSX keyboards other than the international one.
- Game Boy in the tools and MSX `.cas` in `rctape`: issue 372. The Oric (226) waits for a ROM.
- None of the firmware is on the RomM server, so `--firmware auto` finds none yet. The RetroBIOS column of the new firmware rows was not checked.

# STATUS: 25 open items (branch `claude/go-issues-736735`, 2026-12-31)

**Passes**
- Every unit test with and without `debug`, clippy both ways, the smoke test (the Lynx case has a new hash: its CPU now loses the display's bus time, so the
  title spins at another phase), `pipe_check.sh` 43 of 43.
- Every scenario manifest that has its goldens here: all of Sinclair, Amstrad, Commodore, Atari, Neo Geo, NEC, Sharp, Genesis, Mega-CD, 32X, and the Amiga 500.

**Open**
- Not run for want of goldens or media on this computer: `arcade`, `amiga-cd32`, `sms`, one picture of `amiga-1200`.
- `rc-z80` 0.1.3 (retroclawd-core pull request 26: `LD (IX+d),n` takes 19 clocks) waits to be published; the checks above ran with it, the lock file still names 0.1.2.
- Follow-ups: issues 368, 369, 370; 307 stays open.

# STATUS: Atari 5200, 2600, 7800 and Lynx (issues 246-248, branch `atari-consoles-246-248`, 2026-12-25)

Decisions, references and comparisons: `docs/decisions/atari-consoles.md`. Bench: `docs/bench/atari-consoles.md`.

**Passes**
- Unit tests, clippy (with and without debug), smoke test (four new cases, older ones unchanged), `pipe_check.sh` on the four.
- Speed: 3.2x (5200) to 14.6x real time, no frame over 16 ms.
- retroclawd-tools (same branch name): 65SC02 assembler and disassembler, linker layouts, `rcb` templates, `.a78`/`.lnx`
  headers. The four template programs run in `rcd`; disassembly reassembles to the same bytes.

**Open**
- No bootable `.lnx` from the linker (needs a signed loader); no bank-switched cartridges from the linker.
- 7800 Commando and Ballblazer differences; 2600 Yars' Revenge difference.
- Sound was not compared with the references (only checked that there is some).
- No scenario manifests (`rc-scenarios`) for the four yet.
- Nothing to publish: no published crate changed. Nothing pushed.

# STATUS: Amiga CD32 (issue 131, branch `amiga-131-cd32`, 2026-12-24)

Decisions: `docs/decisions/amiga-cd32.md`. Facts: `machines/amiga/docs/hardware-facts.md` (AK, CP, A13-A15, CT8). Bench: `docs/bench/amiga-cd32.md`.

**Reference** (a black box): PUAE libretro core, SHA-256 `ff5bd32bda083502332a45651cb21f9dbf5cc7142560a013e6b94eb59c188e1f`.

**Passes**
- `amiga-cd32.manifest.toml` 9 of 9 (the ROM's CD player, four games' pictures, a pad script, CD sound, states in both modes, frame length); `amiga-1200` 4 of 4, `amiga-500` 7 of 7.
- `cd32_scroll_check.py` 276 of 276, `cd32_sprite_check.py` 81 of 81, `speed_check.py --dma all` 342 of 342 within 20 %.
- Smoke test: the 34 older cases unchanged, `amiga-cd32` recorded. `pipe_check.sh` on the four Amigas. `rcd` and `rcdd` give the same picture and sound.
- Save memory: formatted by the ROM, written to its file, accepted by the next run.
- Speed (`docs/bench/amiga-cd32.md`): on a quiet computer 224 frames a second (4.5x real time) in `accurate`, 273 in `fast` (ten runs each, 2-6 % other load). Worst frame under 16 ms: met by every one of those runs at the priority the player uses, one step above normal (at most 13.9 ms in `accurate`, 9.6 in `fast`); at the normal priority one of ten `accurate` runs went over (17.3 ms). Not guaranteed on a busy computer: a shared processor core can make the heaviest frame about 18 ms (issue 276).
  Single runs show 23-34 ms, as the computer was not idle: repeat it on an idle one.
- retroclawd-tools (branch `amiga-131-cd32`): coverage and input rows; no crate changed there or in retroclawd-core, so nothing waits to be published.

**Found on the way, for every Amiga:** the sound was played at half speed and pitch (the adapter did not say it is stereo); a pressed right or middle button now wins over a pot
pin the program drives high; AGA sprite colour banks, pixel sizes and fine positions.

**After the merge (branch `amiga-cd32-bench`):** the CD32 commit had slowed every Amiga (A1200 about 15 %, A500 about 10 %); fixed, details in the bench file.

**Open**
- The ROM reads the contents list twice in the reference and once here; cause not found.
- Not done: the MPEG (FMV) cartridge; the drive's error answers; a disc template in the tools (needs Commodore's trademark file).

**SKIPPED (hardware-only)**: the drive's single-speed rate for reads without the speed flag, and its seek times (the reference shows no rule).

# STATUS: NES and SNES (branch `nes-snes`)

Decisions with their reasons: `docs/decisions/nes-snes.md`. Bench: `docs/bench/nes-snes.md`. Hashes of the media: `machines/nintendo/media.toml`.
Family notes: `machines/nintendo/CLAUDE.md`.

## References (black boxes, driven through libretro by `tests/refharness`; never read, decompiled or copied)

| Reference | Version | File SHA-256 |
|---|---|---|
| Mesen (NES) | 0.9.9 | `59823ABAA5B56D7AC778266DD58D4F97F559B565DA36D000E99DF655BD5BC2D7` |
| bsnes (SNES) | 115 | `DD58543EE29FAAC83A60443143158F704CBAAE19FF23FEC50CD5D06AAF315F7B` |

Both harness checks passed first: Mesen runs blargg `instr_test-v5/01-basics` to "Passed", bsnes runs PeterLemon `CPUADC` to all PASS rows.

## What passes

**Crates (retroclawd-core)** `rc-mos6502` 0.1.2 published (the 2A03's ARR #imm stays binary with D set: found by blargg `03-immediate`).
`rc-w65c816`: SingleStepTests 65816, 5 080 400 cases in 512 files, 0 failures. `rc-spc700`: SingleStepTests, every file passes.
fmt, clippy `-D warnings` and `cargo test --workspace` pass in retroclawd-core.

**Tools (retroclawd-tools)** `rcrom` (new crate, published as 0.6.5) reads iNES / NES 2.0 and SNES headers; `rcdis` has a real-ROM
round trip over sampled SFC images. rcasm, rcdis and rcld already supported 65816, SPC700 and the NES / SNES layouts. fmt, clippy and tests pass.
rcsnap holds computer snapshots, not cartridges, so it is unchanged.

**NES** (`machines/nintendo/crates/machines/nes`): nestest follows the reference log for all 8991 instructions; blargg
instr_test-v5 16/16, instr_timing 2/2, ppu_vbl_nmi 10/10, apu_test 8/8 (the test fails on anything but `cpu_timing_test6`).
Pictures against Mesen, 900 frames: Super Mario Bros., Mega Man 2, Zelda 900/900; Mega Man 3 and Super Mario Bros. 3 899/900. Explained 2026-12-22 (#142): Mega Man 3 matches one frame shifted, so 899 frames overlap and all are equal; Super Mario Bros. 3's frame 11 is a palette load with rendering off, where the picture records the write timing: most of it is the arbitrary power-on alignment of CPU and PPU (3 extra start cycles take it from 253 to 43 pixels; not changed, ours passes the timing ROMs), the rest Mesen showing each written colour for one dot before the address moves on (not modelled, no documentation read). `cpu_timing_test6` passes (judged by its screen). Level against Mesen over 1500 frames without input: Mega Man 2 1.008, Mega Man 3 1.006, Zelda 0.985 (the two Mario games are silent in Mesen there).
Mappers 0-4 (later also 5, 7, 9-11, 34, 66, 69, 71, 79, 87), battery RAM files. Smoke case `nes-smb` (recorded hash).

**SNES** (`machines/nintendo/crates/machines/snes`): Super Mario World, Super Metroid and Zelda: A Link to the Past boot to their
title screens through `rcd`. Pictures against bsnes, PeterLemon test ROMs (240 frames): the CPU (ADC to TRN), SPC700 and BANK ROMs
are 221 to 238 of 240 frames equal; the differing frames are the first ten, the fade-in (see open items); every static result
screen is pixel-equal and shows PASS in every row. The SPC700 audio ROMs are 240/240 equal as pictures. Smoke case `snes-smw` (recorded hash).

**Audio** (not bit-exact, see open items): against bsnes, over 900 frames, level ours/theirs and correlation of the 30-frame level
envelopes: Axel-F 1.09 / 0.98, FFVII Prelude 1.00 / 0.99, Italo 1.01 / 0.98, Play Noise 0.99 / 1.00, Speech Synth 1.00 / 0.98,
Super Mario World 0.99 / 0.96, Zelda 1.00 / 0.94, Super Metroid 0.90 / 0.99; zero-crossing rate ratios 0.91 to 1.21. Against Mesen:
Mega Man 2 level 1.26, Zelda 1.23, Mega Man 3 1.26 (ours louder), envelope correlation 0.99 to 1.00.

**Bench** (`tools/bench`, release): NES 7.95x real time, worst frame 3.69 ms; SNES 4.95x, worst frame 6.03 ms. Both targets (at least
1.0x, worst frame under 16 ms) are met. Details and the reference cores' times: `docs/bench/nes-snes.md`.

**Debugging (rcdd only, behind the `debug` feature)**: inventory first: debug-ui (HTTP), debug-zrcp, debug-log, step, step over,
step by source line, back-step, breakpoints with conditions, memory and port watch, snapshots and states, symbols, `--at` input scripts.
Added: step out, frame step, run to cursor (debug-ui `/api/step-out`, `/api/frame-step`, `/api/run-to`; zrcp `step-out`, `frame-step`,
`run-to`), a GDB remote serial protocol stub (`--debugger debug-gdb:port=2331`), named memory spaces (SNES `wram`, `vram`, `cgram`,
`oam`, `apuram`; NES `ppu`, `oam`, `palette`) and the SNES sound CPU as a second debug CPU (`spc`). Verified live (rcdd, SMW): GDB stub steps and reads registers/memory, frame-step, run-to and step-out report correctly, and rcdd (debug off) writes a screenshot byte-identical to rcd at frame 600. A latent bug was fixed on the way: `--debugger` was prescanned but rejected by clap, so no debugger could start.

## Open items and what was skipped

- **SNES picture against bsnes** (2026-12-22, #144): the three items are gone. Mode 7 was drawn one line off (the first
  visible line is line 1); an HDMA entry of `$80` transferred on every line instead of once; a channel enabled after the
  top of the frame never ran. The fade-in and colour math differences no longer show (the earlier darker shades came from
  the bsnes core's default gamma). With the video test ROMs (200 frames) and Super Metroid (1500) equal after start-up,
  what is left is timing: fades that land a step apart at start-up, moving sprites in some games, and two test ROMs
  (`8x8BGMap8BPP32x32`, `StarWars`) whose scroll and zoom run about 1.5 times as fast in bsnes. Their pictures are right;
  the cause is not found (both poll `$4210`).
- **SNES audio**: the S-DSP uses the documented 512-entry Gaussian table (2026-12-11); audio is still compared by level and pitch,
  not bit for bit. Echo, noise and pitch modulation are written from the public descriptions and checked only by the
  level / pitch comparison above.
- **SNES chips and hi-res** (2026-12-21, #143): DSP-1, Super FX, SA-1, modes 5 and 6 at full width, pseudo hi-res and
  interlace are in. Against bsnes: Super Mario Kart (DSP-1) 1783/1800 frames, identical from frame 175; the PeterLemon
  interlace, mode 5 mosaic and pseudo hi-res ROMs identical after start-up; the GSU drawing ROMs identical but for three
  256x160 8BPP ones (faint top rows); the GSU instruction ROMs end on the same screen; `tests/sa1_oracle.rs` (our own
  cartridge) is pixel-equal. Super FX and SA-1 games from the owner's library were run 2026-12-22 (attract screens only):
  Star Fox and Star Fox 2 drift in timing, the others are equal for most of 1500 frames. **Not checked:** play with input;
  SA-1 timing (bus contention between the two processors is not modelled); interlaced sprites. A video recording keeps the
  size of its first frame, so a later switch to hi-res is cut off.
- **NES**: `cpu_timing_test6` reports only on screen (no `$6000` result) and is not judged; one transition frame in Mega Man 3 and
  mappers 7, 9, 10, 11, 34, 66, 69, 71, 79, 87 were added 2026-12-21; 7, 9, 11, 34, 66, 69, 71 and 79 were compared with Mesen on games from the owner's library on 2026-12-22 (attract screens and a short Start/move script, 1800 frames; differences are animation phase, single lines and gameplay drift, cause not traced; 10 and 87 have unit tests only), others (5, 19, 21-26, 85...) are not implemented. PAL timing since 2026-12-22 (#206, `--tv pal`; an iNES file does not say it is European): Mr. Gimmick matches Mesen in 2567 of 2600 frames; the PAL palette and Dendy are not done. 2026-12-21 for the rest of this item: Mega Man 3's one frame was the comparison's shift edge (no real difference); Super Mario Bros. 3 frame 11 differs in 5 lines of the screen-clear loop (rendering off, the PPU shows the palette entry the VRAM address points at: implemented, the colour sequence now matches, its phase is still about 10 dots off; not the MMC3 IRQ delay); `cpu_timing_test6` shows PASSED and is judged by its screen hash (`blargg.rs`); output level ours/theirs is 1.00-1.01 on Mega Man 2/3 and Zelda. (Save states for both machines exist since 2026-12-11: RCST envelope, `05ae594` NES, `a86a5a7` SNES.)
- **Debugger**: GDB watchpoints (`Z2`-`Z4`) and threads are not supported. (debug-zrcp was removed, 2026-12-23, #220.)
- **Workspace clippy**: `cargo clippy --workspace --all-targets -- -D warnings` was not clean before this branch (CLAUDE.md: about 135 lints
  from a newer toolchain); the crates added here (`nes`, `snes`, both families, `refharness`, `rcbench`) are clean, fmt is clean everywhere.
- Super Mario Kart (DSP-1) and the 58 `CHIP__*` / MSU-1 PeterLemon ROMs are not run.

## Oracle numbers (2026-12-11, shift 0, 900 frames, bsnes 115 with neutral video options)

Frames equal to bsnes: A Link to the Past 899 (frame 83 differs), Super Mario World 398 (first divergence frame 303), Super Metroid 576 (first divergence 476), HelloWorld 225 of 240 (first divergence frame 5; its fade-in leads by one frame, cause open). Open items: GitHub issues.

## Blockers met

None blocked a deliverable. RomM had no test ROMs (test ROMs came from public GitHub repositories, see the decisions log); the
firmware directory holds nothing the SNES or NES need.

## Not pushed

Everything is committed on local branches (`nes-snes` here, `nes-2a03-arr` in retroclawd-core, `nes-snes-rcrom` in retroclawd-tools); nothing is pushed
and no pull request is opened.

---

# STATUS: Sega Master System and Game Gear (branch `master-system`, 2026-12-11)

Decisions with their reasons: `docs/decisions/master-system.md`. Facts: `machines/sega/docs/sms-facts.md`. Bench: `docs/bench/master-system.md`.
Scripts: `machines/sega/scenarios/sms/`. Ids: `sega-master-system`, `sega-game-gear` (`sms-adapter`, `sms`, `sms-vdp`).

## Reference (black box, libretro through `tests/refharness`; never read, decompiled or copied)

| Reference | Version | File SHA-256 |
|---|---|---|
| Genesis Plus GX | 1.7.4 (60bee4c) | `8865e4e880e726e3ac91f6fc66858375984f4f3ea19ee696e744e8ebab4c583e` |

## What passes

- Crates: `sms-vdp` 14 tests, `sn76489` 11, `sms` 20, `sms-adapter` 5. fmt, clippy `-D warnings` (with and without `--features debug`) and `cargo test --workspace --features debug` (2527 tests) pass.
- Pictures against the reference at frames 120, 400 and 900 with no BIOS: Master System 160 of 259 games identical, Game Gear 185 of 246.
- Smoke cases `sms-alexkidd` and `gg-axbattler` (recorded hashes, pictures looked at).
- Bench: about 31x real time on both machines, worst frame 1.4 ms (target: 60 fps, worst frame under 16 ms).
- Firmware list regenerated (3 BIOS files).

## Skipped or open (and why)

- **96 SMS and 52 GG games differ from the reference in a frame, 3 + 9 could not be compared.** Mostly small timing offsets (line and frame interrupt placement is one fixed cycle, which no single value fits for all games: frame flag 24 fixes ten games and breaks four) and boot-timing drift at frame 120. Not chased further: GitHub issue #135.
- Audio is not compared with the reference; the mixer gain is not calibrated. YM2413, SG-1000 / SC-3000, exotic mappers, light phaser and paddle are not done.
- The scenario manifest `machines/sega/sms.manifest.toml` has not been run through `rc-scenarios` (not installed on this machine); the same pictures were compared with `scenarios/sms/compare_frames.py`.
- BIOS boot is not compared (a first try differed at frame 120).
- retroclawd-tools (`rcld` layout target, `rcrom` header, `rcasset` tiles, `rcb` template, coverage row) is not changed: recorded as follow-ups, not done.
- No debug features were added beyond the family's registers, disassembly and memory spaces; the `rcdd` inventory already provides stepping, breakpoints and trace for any machine.

# STATUS: Sega 32X (issue 132, branch `sega-132-32x` in all three repositories, 2026-12-24)

Decisions with their reasons: `docs/decisions/sega-32x.md`. Bench: `docs/bench/sega-32x.md`. Facts: section 15 of `machines/sega/docs/hardware-facts.md`.
Run: `rcd sega-32x --firmware auto --rom game.32x`.

## References (black boxes; never read, decompiled or copied)

| Reference | Version | File SHA-256 |
|---|---|---|
| PicoDrive (libretro) | 2.05 `1890c29` | `86e453c2f417a1a5f6e11a85c44e0880755ede85383f5e4af1ff0c512aa40359` |
| MAME, driver `32x` | 0.289 | `af6966108d9b52c22465c6d50f4e5d50cc371b50f2d27dc443935f287aad37a3` |

## What passes

- **Processor** `rc-sh2` 0.1.0 (new): unit tests, and the probe cartridge `insn` equal to MAME but for seven saturating MAC rows, where the two references
  disagree with each other and the programming manual decides.
- **Tools**: `rcasm`, `rcdis` for the SH-2, an `rcld` target and an `rcb` template for `.32x`; coverage row and test.
- **Machine**: 20 unit tests; the probes `regs`, `open`, `tone` against both references; `sega-32x.manifest.toml` 9 of 9 (five pictures against PicoDrive, a 440 Hz
  tone, states, both frame lengths).
- **Games**: all 33 on hand run to their title or attract mode over 1500 frames. Still screens equal PicoDrive's; moving ones drift by some frames.
- **States**: saved and loaded every frame, five games and a PAL one give the same pictures and sound.
- **Input**: the Genesis pads (3 and 6 buttons), no key of its own; `machine_tests` pass.
- **Debugger**: `rcd` and `rcdd` draw the same picture (Doom, frame 900); `tools/pipe_check.sh` passes; registers of both SH-2s, SDRAM, frame buffers and
  palette can be read. Breakpoints are on the 68000 only.
- **Bench**: 116 to 192 fps (1.9x to 3.2x real time), median worst frame 8.2 to 14.3 ms: target met.
- **Every other machine** (rule 14, `rc-m68k` changed): the smoke test gives the recorded hash for all 37 other machine ids, CD32 and the two X68000s included; `sega-32x` has its
  own hash now (Doom's title menu). Scenario manifests with the changed 68000: Genesis 31, Mega-CD 11, Neo Geo 5, Atari ST 48, Mega ST 1, STE 13 (its two known gaps as
  before), Amiga 500 7, all passed. Amiga 1200's could not run (its golden is not on this computer). X68000 15 and X68030 5, all passed.
- **Workspace**: 2825 unit tests, clippy with and without `debug`, fmt.

## Waiting for the owner

- `rc-m68k` 0.4.4 and `rc-sh2` 0.1.0 are published (2026-12-24, retroclawd-core pull request 20, merged). retroclawd-tools 0.6.9 has the 32X support.
- Nothing else: all pull requests are merged (retroclawd 269, retroclawd-tools 27).

## Skipped or open

- Hardware-only: nothing is claimed that only a console could show; the `[H?]` rows below are `SKIPPED (hardware-only)`.
- Loudness of the 32X against the console: the references differ fourfold, ours lies between them (X46).
- `[H?]` rows X17, X27, X29, X32, X43: places and times the manuals do not give.
- The 68000's competition with the SH-2s for the cartridge is not modelled (X36).
- A Mega-CD with a 32X (the 32X CD games) is not supported.
