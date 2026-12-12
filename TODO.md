# TODO

The live list, rewritten 2026-12-12. Everything before that date (probe numbers, parked items, design notes, what each phase did)
is in `docs/todo-archive.md`; section names below point into it. Machine state is in `CLAUDE.md` and `STATUS.md`.
Comments and notes elsewhere in the repository that cite a section of `TODO.md` ("Acid suites", "VIC-II coverage", "Atari ST: Phase 4", ...) mean that section
of the archive.

**Rule (owner, 2026-12-08): every machine runs at 60 frames a second or more.** Check: `python tools/speed_test.py` on a release `rcd`.
**Order (owner, 2026-12-12): the simplest, easiest items first.** Size: **S** under an hour, **M** a few hours, **L** days.
Status words: **NOW** being done, **EASY** do first, **NEXT** after the easy ones, **NEEDS OWNER**, **HELD** (do not start without the owner's word),
**BLOCKED** (needs something outside our control), **PARKED** (reopen only for the reason given).

## 1. Now

- **NEEDS OWNER: profile every machine.** `cargo build --profile profiling -p retroclawd`, then from an **administrator** terminal
  `python tools/profile_all.py` (one `samply` profile per machine and mode in `profiles/`, git-ignored; `--only TEXT` for one machine). Claude cannot
  elevate, so nothing has been profiled yet. The results become the speed work list (section 3).

## 2. Easy wins, in this order (the easy ones left)

Done 2026-12-12 (PR #67): NES and SNES in `tools/speed_test.py` (495 and 358 fps); `docs/performance-profile.md` remeasured for all 30 machines; the
`snes-smw` smoke baseline re-recorded (a SNES timing commit of 2026-12-10 had moved the frame; the picture is right and deterministic); NES/SNES open
items in `STATUS.md` refreshed.

1. **EASY S: run `machines/sega/sms.manifest.toml` through `rc-scenarios`** (never run; build `rctools` and the release `rcdd` first: a long build). Fix
   what it finds.
2. **EASY M: the 3 SMS and 9 Game Gear games that fail to compare** (Cosmic Spacehead, Fantastic Dizzy, Micro Machines and nine GG games fail at a
   later frame, cause unknown): run each alone, say which side fails and why. `machines/sega/scenarios/sms/`.
3. **EASY S: look at the profiles** the owner records (section 1) and turn them into the list in section 3.

Emu-thread items from the review the owner pasted on 2026-12-11 are **NEXT, only if a profile shows them** (checked 2026-12-12: `registers()`, the recording
frame copy and the run-ahead clone each run once a frame, not once an instruction, so they cost microseconds of a 16 ms frame; the Master System takes 0.5 ms
a frame in the machine alone and 0.54 ms through `rcd`, so the host path adds under 10 %): gate `registers()` (`apps/retroclawd/src/emu_thread.rs`, about line
1145; four readers: overlay, diagnostics, PC/SP for the tape, the debugger); reuse the recording frame buffer (about line 1192); a spare machine for run-ahead
instead of `machine.clone()` (about line 1176); batch the per-instruction break and frame-end checks in `advance_one_frame` (about line 250; must not
change emulated timing). The audio queue as a `Mutex<VecDeque<f32>>` is on purpose; the review's plugin-ABI note is stale since 2026-11-22. The JIT in that
review is **HELD** (section 5).

## 3. Speed work (after the profiles)

- Thinnest now (2026-12-12, `tools/speed_test.py`, fastest of 3; the full table is in `docs/performance-profile.md`): Amiga 1200 accurate 108, Amiga 500
  about 190, Atari 8-bit 207-213, Sega CD about 300, SNES 358, Atari ST about 440-500, Genesis about 500, NES 495. All pass 60. Not measured: a window,
  games under load.
- Do the machines in that order, each from its profile, each change proved by an identical picture and audio hash (the Atari 8-bit work of 2026-12-12 is the
  pattern: `machines/atari/crates/machines/atari-8bit/examples/timing.rs` prints the hash and the ms a frame; each shortcut has a test against the old code).
- Atari 8-bit has about 5 ms a frame left: POKEY about 1 ms (`chips/pokey`, timers and noise per clock), GTIA video, ANTIC.
- Pixel output: Amiga A1200, Atari ST `Shifter::draw`, Mega Drive line renderer. CPU cores are only 3-12 % of a machine's time.
- Measure the window and games under load once the headless numbers have been worked through.

## 4. Next (medium and large, after the easy ones)

- **NEXT M: a structured `--help`** (owner, 2026-12-11). Global options only in `rcd --help`; what a machine supports in `rcd <machine> --help` (a ZX81
  has no `--disk`, an NES no `--tape`, a CPC464 no hard disk or CD). Headed, underlined groups like `eza` (Global, Video, Audio, Input, Media, Debugging,
  Scripting). Checked 2026-12-12: not done (`rcd nes --help` lists 58 options including `--tape`, `--disk`, `--acsi-save`; `cpc464` 62).
  Needs a pass over every clap flag: which machines take it.
- **NEXT M: Master System and Game Gear, the pictures.** 96 SMS and 52 GG games differ from Genesis Plus GX at one of frames 120/400/900
  (`machines/sega/docs/sms-facts.md`, `scenarios/sms/summarize.py`). Interrupt placement is the main suspect (no single fixed cycle fits all games:
  Altered Beast needs the line event at 50 or earlier, Spider-Man 36 or later; 43 is used), then boot-timing drift at frame 120 (Sonic 2, Great Golf,
  the Japanese games).
- **NEXT M: Master System and Game Gear, the rest.** Audio level and pitch against the reference (mixer `GAIN`); BIOS-boot comparison; YM2413 (Japan);
  SG-1000 / SC-3000; exotic mappers; light phaser and paddle.
- **NEXT M: Master System follow-ups in retroclawd-tools:** `rcld` layout target, `rcrom` `TMR SEGA` header, `rcasset` (tile conversion), the `rcb`
  template, the coverage row in `docs/coverage.md`. (`rcrom` publishing is HELD.)
- **NEXT S-M: machine ids named by maker for the other machines** (`pcengine`, `neogeo`, and so on), by the same table as `sega-genesis` and `sega-cd`
  (old ids stay accepted: `app_config::RENAMED_MACHINES`). Also open: a real `mvs` arcade id; whether the GX4000 belongs in `rcdh`.
- **NEXT M: video recording polish.** `.mp4` choice in the window (today convert the AVI with `ffmpeg`), a recording indicator in the picture.
- **NEXT L: NES and SNES accuracy** (`STATUS.md` "Open items"): SNES fade-in below brightness 8 (bsnes is darker; cause unknown), SNES colour math low bits,
  NES output level re-measure, one transition frame in Mega Man 3 and Super Mario Bros. 3, `cpu_timing_test6`. Hard parts are **HELD** (section 5).
- **NEXT L: Amiga.** Slot contention on the A500; scan doubling and the A1200 screen (`machines/amiga/CLAUDE.md`); then CDTV and CD32 (ROMs only in the
  RetroArch folder: add them to RomM first; `docs/firmware-wanted.md`).
- **NEXT L: X68000** (68000 and 68030), through `docs/new-machine-playbook.md`.
- **NEXT L: C16 / Plus4** (parked in the Commodore family; the TAP-v2 crate exists, no machine).
- **Ideas, research first:** Xbox Game Bar widget or Game Mode registration (needs a packaged app; decide if it is worth it).

## 5. Held, blocked, parked

- **HELD (owner): publishing `rcrom`** to crates.io, until the owner says so. Publishing other `rc-*` crates for the machines is allowed when needed.
- **HELD (owner, go-ahead needed): the hard emulation items:** SNES timing, SNES hi-res and interlace output, SNES DSP-1 and other coprocessors (Super
  Mario Kart, SuperFX, SA-1), NES mappers above 4.
- **HELD (owner, 2026-12-12): the JIT and the emulation-thread redesign.** "Much later; so many other smaller things to close first."
- **NEEDS OWNER: submit the 17 firmware files RetroBIOS lacks** (`docs/firmware.md`, end of the file) to `bios/Manufacturer/Console/`; rerun
  `rctools/scripts/firmware_registry.py` when a machine gets new firmware.
- **NEEDS OWNER: what "family" means.** The code calls the unit that links machines together a "family" (`MachineFamily`, `*-family` crates), so the ZX81 or
  the NES is a family of one; the owner thinks Sinclair is the family and the ZX81 a machine in it. Settle the words before any rename (archive,
  "Brainstorm: what family means").
- **BLOCKED: 68k stage 4** (the 68010-040 inside the exact 68000 engine) needs a 68020 timing oracle (PUAE probes cover the A1200 only; SingleStepTests has
  the 68000 only). `retroclawd-core/docs/decisions/rc-68k.md`.
- **PARKED, each with its reason in the archive ("Parked, and why"):** Atari 8-bit fast-mode Acid800 (batching by design); Atari STE P29/P34 (Hatari counts
  accesses where we count time); CPC FDC acid programs (mostly test bugs); PC Engine VRAM/sprite DMA durations (two references disagree), Populous and
  the Arcade Card (no game on RomM); Sega CD accurate mode, FMV speed and `[H?]` facts; Neo Geo sound details; Enterprise 64/128 and MSX roadmaps; WASM
  frontend; native CI beyond the one workflow; hardware-only checks (dead keys, pad chords).

## 6. Done recently (kept so the baseline is clear)

- **2026-12-12:** Master System and Game Gear (PR #63); undrained sound buffer fix, headless 63 to 1846 fps (PR #64); Atari 8-bit 141-145 to 196-213 fps and
  `tools/profile_all.py` (PR #65).
- **2026-12-11:** machine ids by maker for Sega; machine lists split by kind; recording from the window (Shift+Print Screen) and `--video-out` in headless;
  `cargo clippy --workspace --all-targets -- -D warnings` clean with and without `--features debug` (keep it so).
- **2026-12-09/10:** one 68k crate, stages 1-3 (`rc-m68k` 0.4.2).
- **2026-12-01:** the builtin firmware list (`docs/firmware.md`, `rcd firmware list|check`).
- **2026-11-22:** one repository, one workspace, `rcd` and `rcdd`; no family libraries, no C ABI, no submodules.
