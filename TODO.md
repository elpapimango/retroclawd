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

- **DONE 2026-12-12: profile every machine** (`docs/profile-2026-12-12.md`). To profile again: `cargo build --profile profiling -p retroclawd`, then from an
  **administrator** terminal `python tools/profile_all.py` (`--only TEXT` for one machine), then `python tools/profile_top.py` (needs `llvm-symbolizer`, found in Visual
  Studio's LLVM folder). Profiles go to `profiles/` (git-ignored). The first run showed `fun_XXXX` names because the profiling profile inherited `strip = true`.

## 2. Easy wins, in this order (the easy ones left)

Done 2026-12-12 (PR #67): NES and SNES in `tools/speed_test.py` (495 and 358 fps); `docs/performance-profile.md` remeasured for all 30 machines; the
`snes-smw` smoke baseline re-recorded (a SNES timing commit of 2026-12-10 had moved the frame; the picture is right and deterministic); NES/SNES open
items in `STATUS.md` refreshed.

1. **DONE 2026-12-13: `machines/sega/sms.manifest.toml` through `rc-scenarios`**: 8 passed, 0 failed, 0 known gaps (release `rcdd`,
   `RC_ROMS=software/roms`, goldens in `../goldens/sms`).
2. **DONE 2026-12-17: the 3 SMS and 9 Game Gear games that fail to compare.** Fantastic Dizzy was our 224/240 mapping; Cosmic Spacehead and Micro Machines
   are right as they are (Genesis Plus GX shows 192 lines, Gearsystem 224 like us, see `sms-facts.md`); the nine GG games are Master System mode (fact V11).
   **DONE 2026-12-17: Game Gear cartridges in Master System mode** (facts V11, V13): the nine checked cartridges run so by default, option `gg_mode`.
   Left: SMS Power lists nine more (not in the ROM set), and the shrinking of the picture to the handheld's screen is not modelled.

**DONE 2026-12-16: run-ahead.** It cloned a machine by saving a state and loading it into a new one, up to 37 ms a frame (Neo Geo;
Amiga 17 ms, Sega CD 8.5 ms). `MachineAdapter::clone_instance` now copies the structs for Amiga, Sega (Genesis, Mega-CD), SNES, NES, SMS/GG,
PC Engine (and CD) and Neo Geo; the copy owns no file (before, dropping it wrote the battery RAM file every frame). A whole tick with run-ahead is
now 5 to 8.5 ms on the machines timed. The computers still use the state path (Atari ST 10.8 ms a tick, the 8-bit ones about 2 ms).

Emu-thread items from the review the owner pasted on 2026-12-11 are **NEXT, only if a profile shows them** (timed in the window on 2026-12-16:
`registers()` takes 2 to 120 us a tick, copying the rendered frame under 0.5 ms, AVI recording 1.2 to 2.9 ms on the emulation thread): gate `registers()` (`apps/retroclawd/src/emu_thread.rs`, about line
1145; four readers: overlay, diagnostics, PC/SP for the tape, the debugger); reuse the recording frame buffer (about line 1192); batch the per-instruction break and frame-end checks in `advance_one_frame` (about line 250; must not
change emulated timing). The audio queue as a `Mutex<VecDeque<f32>>` is on purpose; the review's plugin-ABI note is stale since 2026-11-22. The JIT in that
review is **HELD** (section 5).

## 3. Speed work, from the profiles of 2026-12-12

Profiled with samply (`tools/profile_all.py`, read with `tools/profile_top.py`); every machine and mode, crate shares and biggest functions in
`docs/profile-2026-12-12.md`. All machines pass 60 (table in `docs/performance-profile.md`; thinnest: Amiga 1200 accurate 108, Amiga 500 about 190,
Atari 8-bit 207-213, Sega CD about 300, SNES about 330-358). Each change must keep the picture and sound byte-identical (capture `--dump-screen` and
`--dump-audio` before and after; the Atari 8-bit `examples/timing.rs` prints a hash and the ms a frame) and carry a test against the old code.
Done 2026-12-12: Atari 8-bit GTIA/ANTIC (PR #65); VIC-20 key matrix (accurate +30 %), SID filter coefficients, NES mixer memo (+10 %).

In the order of the thinnest machines first (the share of the profile, the function):

1. **Amiga** (`denise` 32-50 % of the time; done 2026-12-12: `next_pixel_indices` runs four pixels a plane at a time, A1200 121 -> 140 fps fast and 101 -> 116 accurate,
   A500 about +4 %, A500+ +8 %, picture and sound identical; then `colour_clock` reuses a neighbouring pixel's colour: A1200 140 -> 153 / 116 -> 128, A500 198 -> 215, A500+ 204 -> 219. Paula `advance` returned at once for idle channels but `colour_clock` still worked out the attach bits first: idle channels are skipped before the call, and the small Denise mode tests (`ham_mode`, `dual`, `planes`, `hires`) are `#[inline]` (profile 2026-12-12: `ham_mode` was 3-5 % as a call): A500 about 190 -> 207, A500+ 195 -> 217, picture and sound identical in six cases. Then (same day): `next_pixel_indices` reads four bits at once for a plane mid-data with nothing arriving, `colour_clock` skips `collide` with no sprite and no dual playfield, `Sprites::value` no longer calls the generic `u8::clamp` (3-5 % as a call): A500 about 205 -> 223, A500+ 218 -> 235, A1200 145 -> 153 / 120 -> 125, picture and sound identical. Next: `chip_cycle` 6-10 %, `Audio::advance` 4-7 % (per-channel counters each colour clock), `Sprites::collide` 3 %, `decode` 3-5 % on the A1200 only. Left: `Bus::chip_cycle`/`decode`/`read`, 12 %): was `Denise::next_pixel_index` 18 %, `colour_clock` 9 % (A1200 accurate); then `amiga::bus` `chip_cycle`, `decode`,
   `read` 12 %, Paula `Audio::advance` 3 %. Pixel output is the whole story; look at doing it per run of pixels and not per colour clock.
2. **Atari 8-bit** (ANTIC 40 %, POKEY 15 %, GTIA 16 %): `Antic::fetch_slot` 9 %, `Antic::pixel_with` 9 % (still per pixel), `Pokey::timer_clock` 10 %,
   `Gtia::compose` 7 % (the player/missile case), `tick_color_clock_with_next` 5 %.
3. **Sega CD and Genesis** (`vdp` 28-39 %, `ym2612` 20 %): `Vdp::render_line_indexed` 16 %, `plane_px_cached` 10 %, `plane_tile_row` 4 %, `rgb_of` 3 %.
4. **SNES** (`ppu` about 40 %): `Ppu::pick` 18 %, `render_bg` 14 %, `compose` 9 %, `chr_pixel` 12 %.
5. **Atari ST** (the machine 27-35 %, Rust's own library 25 %): `StBus::run_events` 8 %, `Shifter::draw` 7.5 %, `copy_nonoverlapping` 4.5 %, `Mmu::translate`
   and `cell` 5 %. Find where the "core" 25 % comes from (iterators and slice indexing in the bus path).
6. **NES** (`nes` 84 %): `Ppu::tick` 22 %, `Ppu::rendering` 8.5 %, `draw_pixel` 7.5 %.
7. **C64 and C128 accurate** (`vic_ii` 32 %, `sid` 29 %): `Vic::run_sequencer` 11 %, `run_sprite_logic` 7 %, `Cia::tick` 6 %, `core::iter::range` 5.5 %.
   Fast mode is mostly the SID (41 %): `Filter::tick` 11 %, `tick_one_cycle` 8 %.
8. **PC Engine** (`huc6260` 19 %): `Vce::rgb` 12 % and its closure 7 %. Needs an RGB cache in the encoder kept in step with palette and control writes
   (the state is saved, so the cache must be `serde(skip)` and rebuilt after a restore).
9. **Master System and Game Gear** (`sms_vdp` 45 %): `render_background` 32 %, `colour` 6 %, slice indexing 6 %.
10. **Neo Geo**: 20 % of the samples are outside `rcd` (system); `Bus::byte` and `read` 13 %.
11. **Host guard on the small machines: tried 2026-12-12, not worth it.** The profile showed `panic_count` and `Mutex::lock` at about 6 % of the Spectrum.
    A non-poisoning `parking_lot` lock in the Spectrum family gave 4412 -> 4511 fps (48K) and 4110 -> 4255 (128K): inside the run-to-run spread, on a machine
    that already runs 70 times real time. Reverted. Batching instructions per host call (`step_frame`) would remove the cost, but moves where breakpoints and
    audio sampling happen; leave it until a machine is near 60 fps.

The window and games under load are still unmeasured. The emu-thread review items (section 2) stay behind these: the host path adds under 10 % on the
machines where it was measured, except on the smallest ones (item 11).

## 4. Next (medium and large, after the easy ones)

- **DONE 2026-12-12 (first pass): a structured `--help`** (owner, 2026-12-11). `rcd --help` shows the global options in underlined sections (Machine and
  settings, Media, Window and picture, Keyboard and controls, Headless and scripted runs, Debugging, Information), each option with the first sentence of
  its text, and the list of machines; `rcd <machine> --help` adds that machine's own options and leaves out the media options it takes no media for (no
  `--tape` or `--disk` for the NES, no `--printer-out` outside the Commodores); `--help-long` is clap's full text. Media options show only in a machine's help (after its own options), not in `rcd --help`; the machine list there is the `--list-machine` text. Code: `HELP_SECTIONS`,
  `render_compact_help`, `hide_media_the_machine_lacks` in `apps/retroclawd/src/lib.rs`. Media lists checked 2026-12-12: every family declares what it takes (CPC by
  model, C64 and C128 refuse snapshots, the Spectrum's cartridge is only an extension map); `every_machine_declares_the_media_it_takes` pins them. `--acsi-save`
  is shown for the Atari ST machines only and `--cartridge-save` (EasyFlash) for the C64. Left: the debug build's own sections, shorter option texts (some are
  paragraphs), `-h` against `--help`.
- **DONE 2026-12-13 (PR pending): `--help` second pass, consolidate and simplify** (owner, 2026-12-13; a machine's help now has one list, `<id> options`: its media first, then its own options; a console's game file is `--rom` and its `--cartridge` is left out of the help; `--load-state` is under Machine and settings; lines are cut at a clause break near 100 characters. Done 2026-12-16: one set of value names (`FILE`, `N`, `0-4`, `a|b`, `true|false`); `-h` and `--help` stay the same compact help, `--help-long` is the full one. The original item: seen in `rcd cpc464 --help` and `rcd snes --help`). Too much, and the
  split is unclear. (1) "options" and "Media" read as the same thing: a machine's own `--rom`, `--rom-slot`, `--run` sit in one list and `--program`, `--snapshot`,
  `--tape` in another, with no rule a user can see. Merge into one short list per machine, or give a clear rule (what to run vs how to tune the machine).
  (2) One name for the game file on every console: SNES has `--rom` ("The cartridge") and, with C64's, `--cartridge`; on a console the cartridge is just the
  ROM image. Use `--rom <file>`: "ROM image" and keep `--cartridge` only where a cartridge is a separate plug-in (C64, VIC-20, Atari 8-bit, CPC+). Survey
  2026-12-13: RetroArch and ZSNES take the ROM as a bare positional argument ("rom file", "romname"); MAME has a `-cart` slot name only because it has
  media slots. No one says "cartridge" for a console's game file. (3) Drop `--load-state` from the media list (it is not media; put it with save states)
  and do not repeat the same sentence ("instead of booting the ROM") on every line. (4) Texts cut mid-sentence ("none: keep it in ...") and long
  paragraphs: one short line each, detail in `--help-long`. (5) Rule for every new machine: see the add-machine skill, step 10a.
- **NEXT M: Game Gear cartridges with a serial EEPROM** (93C46: World Series Baseball, World Series Baseball '95, Majors Pro Baseball; black screen or
  wrong today). The chip has a datasheet; which bits of `$8000` and `$FFFC` drive it has no source yet, so read it off the game's own write sequence.
  Needs the chip, the save file and the save state.
- **NEXT M: Master System and Game Gear, the pictures.** 61 SMS and 30 GG games differ from Genesis Plus GX at one of frames 120/400/900 (2026-12-17; 26 of the 93 equal the second reference, Gearsystem; was 97 and 54)
  (`machines/sega/docs/sms-facts.md`, `scenarios/sms/summarize.py`). Interrupt placement is the main suspect (no single fixed cycle fits all games:
  Altered Beast needs the line event at 50 or earlier, Spider-Man 36 or later; 43 is used), then boot-timing drift at frame 120 (Sonic 2, Great Golf,
  the Japanese games).
- **NEXT M: Master System and Game Gear, the rest.** Audio level and pitch against the reference (mixer `GAIN`); BIOS-boot comparison; YM2413 (Japan);
  SG-1000 / SC-3000; exotic mappers; light phaser and paddle.
- **NEXT M: Master System follow-ups in retroclawd-tools:** `rcld` layout target, `rcrom` `TMR SEGA` header, `rcasset` (tile conversion), the `rcb`
  template, the coverage row in `docs/coverage.md`. (`rcrom` publishing is HELD.)
- **DONE 2026-12-16: machine ids named by maker for every machine** (`sinclair-zx81`, `amstrad-cpc6128`, `commodore-c64`, `nec-pc-engine`, `snk-neo-geo`,
  `nintendo-snes`; Atari and Amiga ids already did). Old ids stay accepted (`app_config::RENAMED_MACHINES`), and quick-save slots written under them are
  still loaded. Left as they were: save-state id bytes, default battery-file names, golden and ROM folder names. Still open: a real `mvs` arcade id;
  whether the GX4000 belongs in `rcdh`.
- **NEXT M: video recording polish.** `.mp4` choice in the window (today convert the AVI with `ffmpeg`), a recording indicator in the picture.
- **NEXT L: NES and SNES accuracy** (`STATUS.md` "Open items"): SNES fade-in below brightness 8 (bsnes is darker; cause unknown), SNES colour math low bits,
  NES output level re-measure, one transition frame in Mega Man 3 and Super Mario Bros. 3, `cpu_timing_test6`. Hard parts are **HELD** (section 5).
- **Amiga: interrupt timing and the demos (2026-12-13).** Done: the 68000 machines (A500, A500 Plus) now take the chip side's time inside an instruction into account (facts P7-P9, `bus.rs` `catch_up_to_access`, `machine.rs` `advance`): a request the processor raises itself is seen one instruction later (probe p63 equals PUAE for every alignment), the interrupt level is sampled one colour clock before the end of an instruction, and a read of INTREQR or DMACONR sees the chip side as of its own cycle. Obliterator (Squadream) polls INTREQR for VERTB with the interrupt enabled; it stayed black and now plays (credits, logo, scroller over the portrait, as in Amiberry). The A1200 is unchanged (its clocks inside an instruction are not tracked). `inject_program` now lets a processor parked in Kickstart's STOP wake first. Open: (1) the sample point inside the read cycle (`ACCESS_AT` = 4) and the one colour clock lead are not measured: probes p62 (INTREQR poll; PUAE's counts depend on the frame phase) and p64/p65 (INTREQR/DMACONR against the end of a blit) cannot fix them because (2) done 2026-12-13 (fact T11): the blitter starts at the write cycle and its busy time follows the channel mix (p66, 48 cases within one step); open: line blits' busy time, the processor sharing the bus with a blit (a blit in PUAE slows a processor running from chip RAM), the A1200. (3) State of the Art's filled vectors and Despair's 3D parts drew nothing because line mode skipped D when USED was clear (fact T10); fixed. D.O.S. (Andromeda) and Odyssey disk A run as in Amiberry.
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
- **DONE 2026-12-15: what "family" means.** Family is the maker or product line (`machines/<family>/`; Amiga its own, a single-machine maker such as SNK or NEC is a family too);
  the crate unit that answers the host is an Adapter (`MachineAdapter`, `crates/adapters/<machine>-adapter`, `adapters.rs`, `--list-adapters`; `--list-families` and `-lf` still work). `GLOSSARY.md` has both. The
  per-machine `CLAUDE.md`/`README.md`/`TODO.md` files still say "family" in places; where they mean the maker that is now right, where they meant the crate unit it is to be fixed as the files are touched.
- **BLOCKED: 68k stage 4** (the 68010-040 inside the exact 68000 engine) needs a 68020 timing oracle (PUAE probes cover the A1200 only; SingleStepTests has
  the 68000 only). `retroclawd-core/docs/decisions/rc-68k.md`.
- **PARKED, each with its reason in the archive ("Parked, and why"):** Atari 8-bit fast-mode Acid800 (batching by design); Atari STE P29/P34 (Hatari counts
  accesses where we count time); CPC FDC acid programs (mostly test bugs); PC Engine VRAM/sprite DMA durations (two references disagree), Populous and
  the Arcade Card (no game on RomM); Sega CD accurate mode, FMV speed and `[H?]` facts; Neo Geo sound details; Enterprise 64/128 and MSX roadmaps; WASM
  frontend; native CI beyond the one workflow; hardware-only checks (dead keys, pad chords).

## 6. Done recently (kept so the baseline is clear)

- **2026-12-12 (later):** every machine profiled with samply (`tools/profile_all.py`, `tools/profile_top.py`, `docs/profile-2026-12-12.md`); NES and SNES in the speed script;
  VIC-20 key matrix, SID filter coefficients and NES mixer memo (VIC-20 accurate +30 %, NES +10 %); the TODO rewritten (this file).
- **2026-12-12:** Master System and Game Gear (PR #63); undrained sound buffer fix, headless 63 to 1846 fps (PR #64); Atari 8-bit 141-145 to 196-213 fps and
  `tools/profile_all.py` (PR #65).
- **2026-12-11:** machine ids by maker for Sega; machine lists split by kind; recording from the window (Shift+Print Screen) and `--video-out` in headless;
  `cargo clippy --workspace --all-targets -- -D warnings` clean with and without `--features debug` (keep it so).
- **2026-12-09/10:** one 68k crate, stages 1-3 (`rc-m68k` 0.4.2).
- **2026-12-01:** the builtin firmware list (`docs/firmware.md`, `rcd firmware list|check`).
- **2026-11-22:** one repository, one workspace, `rcd` and `rcdd`; no family libraries, no C ABI, no submodules.
