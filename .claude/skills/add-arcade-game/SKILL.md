---
name: add-arcade-game
description: Add an arcade game or arcade board to retroclawd's `arcade` machine end to end with no questions. Use whenever a MAME game, a clone or an arcade board is added. Reads MAME and FBNeo for hardware facts, matches MAME's pictures, checks against FBNeo, and benchmarks against MAME.
---

# add-arcade-game

Goal: the named game plays, its pictures equal MAME's, and it runs faster than MAME. A game on a known board is a data entry; a new board is one crate under `machines/arcade/crates/boards/`. The task prompt names one or more MAME games. Never ask the user questions; record each decision in `docs/decisions/arcade.md` (one line: decision, reason) and continue.

Read `machines/arcade/CLAUDE.md` first, then `.claude/skills/add-machine/SKILL.md`. Its rules, "When to stop", "Done when" and the steps named below apply here. This file lists only what differs.

## What differs from add-machine
| add-machine | Here |
|---|---|
| Rule 2, never read an emulator's source | Read MAME's and FBNeo's source for hardware facts (owner, 2026-12-26). See "Reading the sources". |
| Step 4, retroclawd-tools | Nothing to do. An arcade game loads no program of the user's. Only a CPU or chip crate that is new goes to retroclawd-core (step 3). |
| Step 6, media from RomM | ROMs come from the owner's MAME pack. |
| Step 5, a plugin | A board crate linked into the program. |
| Step 10a, help text | `rcd arcade --help` stays one list. DIP switches go through `--dips`, not one option each. |
| `docs/decisions/<machine>.md`, `STATUS.md` | `docs/decisions/arcade.md`, `machines/arcade/games/status.toml`. |

Unchanged and required: pull first (step 0, `retroclawd` and `retroclawd-core`), the clean-code rules, vector paths with a scalar reference (rule 12), the smoke test of every machine when a shared crate changes (rule 14), crates before the board (rule 6), debugging in `rcdd` only (step 8), the memory dump, register dump and register write log of every chip (rule 15, step 8a), the bench (step 9), and input mapping (step 5a).

## Where things are
| What | Where |
|---|---|
| MAME 0.289 (`mame.exe`, `mame0289.xml`) | `C:\Users\matti\Workspace\Emulators\Mame\` |
| Curated list of wanted games | `ADB_0.289_Working_nonmerged_v5.dat` in the same folder |
| ROM sets | `D:\roms\MAME\MAME 0.289 ROMs (non-merged)` |
| FBNeo | `C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores\fbneo_libretro.dll`, run with `rctools/scripts/libretro_run.py` |

Pin both references by version and file hash in the decisions log. A game that is not in the curated list is still added; say so in the report.

## ROM sets
Non-merged only: one zip holds every file of one game, BIOS and device files included. The loader finds the game by CRC32 and size. Copy a zip to `machines/arcade/software/` (git-ignored; check with `git check-ignore`) and never change it. Never commit a ROM, a picture of a game, or a golden. Split and merged sets are not supported. A game that needs a CHD is a blocker unless its board already reads discs.

A set larger than `arcade-set`'s `MAX_ENTRIES` or `MAX_BYTES` needs the limit raised to a figure the largest wanted game fits; keep a limit, the zip is untrusted input.

## Reading the sources
- MAME: the driver and the devices it includes, at the tag of the reference (`mame0289`), from `github.com/mamedev/mame`. `mame.exe -listxml <game>` names the source file.
- FBNeo: the matching driver under `src/burn/drv/`, from `github.com/finalburnneo/FBNeo`, at the commit of the installed core where it can be fetched; record the commit read.
- Read online or into the scratchpad. No source file of either goes into a repo.
- Write each fact in our own words in `machines/arcade/docs/hardware-facts.md`, naming the file it came from.
- Copy no code, no tables written by their authors, no comments. FBNeo's licence is non-commercial and cannot be mixed with GPL-3.0-or-later. Check the header of each MAME file and record its licence.
- The board's `CREDITS.md` names every file read, its licence and its copyright holders.
- Also use datasheets, schematics and board notes. FBNeo drivers often draw on MAME's, so the two agreeing does not prove a fact.

## Which emulator is right
MAME sets the look. When ours differs from MAME, ours is wrong unless a hardware document shows otherwise. When MAME and FBNeo differ, hardware documents decide; without any, follow MAME and record the difference. Where a document shows MAME wrong, follow the document, and record the frame, the difference and the source. That is the only way to be "better" in the picture.

## Known board or new board
Take the game's source file and hardware from `mame -listxml`. It is a known board when a crate under `crates/boards` runs that hardware. A different bank size or an extra chip is a setting on the board, not a new crate. Related boards share one crate, a module each, while most of the code is common.

### A game on a known board
1. Add it to the board's table: rerun `machines/arcade/tools/gen_games.py mame0289.xml <board> <every game of the board>` and write the output to `machines/arcade/games/<board>.toml`. Never edit that file by hand. Add the parent's clones that fit the board too.
2. `RC_UPDATE=1 cargo test -p arcade-set`, then `RC_ARCADE_ROMS=<folder> cargo test -p arcade-set`.
3. Compare (below), add its DIP switches and controls if they differ, and set its status.
4. Rewrite the settings file (step 8 under "A new board"): `RC_UPDATE_EXAMPLE=1 cargo test -p retroclawd the_example_configuration`.

### A new board
1. **Survey** (add-machine step 1) and check the open issues for the game.
2. **Read** both drivers and write the facts, before any code: CPUs and clocks, memory and I/O maps, interrupts, raster timing, graphics layouts, sprites, priorities, palette, sound wiring, banking, protection, DIP switches, controls.
3. **Crates** (step 3): reuse the CPU and sound crates that exist. A chip only arcade boards use goes in `machines/arcade/crates/chips/`; any other goes where shared chips live. Unit-test each.
4. **Board crate** in `crates/boards/<board>`, with tests. Register its table in `arcade-set` (`TABLES`, `region_size`) and the board in the adapter.
5. The adapter holds one board type (`Capcom1942`, its DIPs and keys). The first second board turns that into a `Board` trait, and 1942's recorded pictures must not change.
6. Game entries, comparison, save states, debugger (step 8) and input mapping (step 5a): coin and start on the centre buttons, two players where the game has them, the screen already turned.
7. **Dumps (required, add-machine step 8a).** The board's `Board` methods in the adapter's `boards.rs` and `read_space` in its `lib.rs` cover every processor, memory and chip: the memory of each processor (video memory it cannot reach gets a space of its own), `chips` (every register, sound chips included), and `log_chips`, `set_write_log`, `take_write_log` over a `LOG_CHIPS` list in the board crate. The main and the sound side run in turns, so each has a `write_log::ClockLog` in the same clock unit and the two are merged. Add the board to the table in `docs/debugging-dumps.md`. A game that brings another chip to a known board adds that chip to all three.
8. **Settings file.** `RC_UPDATE_EXAMPLE=1 cargo test -p retroclawd the_example_configuration` rewrites `retroclawd.example.toml` from the code; a board or game that adds an option, key or pad control must show up in `[machines.arcade...]`. Never edit that file by hand. Commit what changed.

## Comparing
- **MAME, pictures:** `machines/arcade/scenarios/capture_mame.py mame.exe <rom folder> <game> <out> <frame>... --compare target/release/rcd`. Our frame N is usually MAME's N-1 or N-2.
- **Coverage:** attract mode at several frames, then coin, start and play with a scripted input, flip screen, and each DIP setting that changes the picture. Zero differing pixels. A difference is fixed, or explained as above; it is never accepted by loosening a threshold.
- **FBNeo, pictures:** run the core with `libretro_run.py` (`--frame-at`, `--input`). A vertical game's frames may come unrotated: rotate before comparing. FBNeo may want other files than the MAME zip holds; if it will not load the game, record that and go on with MAME alone.
- **Sound:** `machines/arcade/scenarios/check_sound.py` for timing and loudness shape, and pitch against MAME. A level difference from an unmodelled analogue network is recorded.
- **Manifest and smoke:** scenarios for the game in `machines/arcade/arcade.manifest.toml` (hashes only) and, for each new board, one case in `tools/smoke_test.sh`.

## Speed
Faster than MAME on the same game and input is the target, after the pictures match. Add the board to `tools/bench` (`rcbench`), record in `docs/bench/arcade.md` per step 9, and time MAME with `-bench <seconds>` on the same computer (`machines/arcade/scenarios/bench_mame.py` runs both in turns), noting what each run drew and played (`-bench` draws no window and plays no sound; say so beside the number). Record FBNeo's time for context. Profile before optimising, and check the pictures again after. A missed target is recorded with its cause, not lowered.

## Status
Set every added game in `machines/arcade/games/status.toml`: `working` only if it was compared as above, `imperfect` with the differences, `broken` with the reason. A clone that was not compared stays `untested`. Then `RC_UPDATE=1 cargo test -p arcade-set` writes `machines/arcade/docs/games.md`.

**RetroArch database.** Rerun `machines/arcade/tools/make_rdb.py --xml mame0289.xml --db "FBNeo - Arcade Games.rdb" --db MAME.rdb` (the databases in RetroArch's `database/rdb`) and commit `apps/retroclawd-libretro/retroclawd - Arcade Games.rdb`; `cargo test -p arcade-set` fails for a game it does not name.

**Machine list.** `rcd --list-arcades` is where the owner looks up what can be emulated. It prints the parents, each with its clones, all in alphabetical order whatever the order of the tables, from the tables built into the program. Rebuild `rcd` and read that output: every added game must be there. An `rcd` built earlier does not show the new games, so the final report says to rebuild after the merge (`tools/build_all.sh`) and names the added games as the list prints them.

## Done when
- `rcd --list-arcades` from a fresh build names every added game and clone.
- `rcd arcade --rom <zip>` plays the game; its pictures equal MAME's at the compared frames, with every difference recorded.
- FBNeo was compared, or the reason it could not be is recorded.
- The bench shows it faster than MAME, or the miss and its cause are recorded.
- `retroclawd.example.toml` is current: `cargo test -p retroclawd the_example_configuration` passes without `RC_UPDATE_EXAMPLE`.
- Tests, clippy with warnings as errors and the format check pass; `cargo test -p retroclawd machine_tests` passes.
- `rcdd arcade --rom <zip> --headless --frames 600 --dump-list --dump-registers --log-writes all --log-writes-file writes.log` shows every chip of the board and the writes to each one the game uses.
- The smoke test passes for every board, and for every machine if a shared crate changed.
- Facts, credits, decisions, status and games list are current. `machines/arcade/CLAUDE.md` says what changed.
