# Arcade RDB Implementation Plan

> Executed inline (superpowers:executing-plans), no subagents: the owner's standing preference.

**Goal:** RetroArch's scanner adds the supported arcade games from `retroclawd - Arcade Games.rdb`.

**Architecture:** a Python script writes the committed libretro-db file from the game lists, `mame -listxml` and the installed
FBNeo and MAME databases; a Rust test keeps it in step with the game lists.

**Spec:** `docs/superpowers/specs/2027-01-02-arcade-rdb-design.md`

## Global Constraints

- All 265 games of the `arcade` machine; no Neo Geo. Names and checksums only, no ROM data.
- Record `name` is the game's title, `rom_name` is `<game>.zip`.
- Set fingerprint: CRC-32 of the distinct member CRCs, ascending, four big-endian bytes each; `.cue`, `.gdi` and empty members left out.
- libretro-db: `RARCHDB\0`, big-endian u64 offset of the metadata map, MessagePack maps, `nil`, `{"count": uint}`.

## Review Focus

- A merged zip (parent and clones): named as the parent, not a clone.
- A zip with extra device files (`dl-1425.bin`) or without them: found either way.
- A game with no file of its own: no "one ROM" record, so no wrong name.
- A regenerated file with unchanged inputs is byte-identical.
- A new game without a rerun of the script: a test fails.

## Tasks

### 1. Test and generator

Files: create `machines/arcade/crates/formats/arcade-set/tests/rdb.rs`, `machines/arcade/tools/make_rdb.py`,
`apps/retroclawd-libretro/retroclawd - Arcade Games.rdb`.

- Test `the_retroarch_database_names_every_game`: the file exists, its count equals its records, and each of `games()` has a
  record with its `rom_name` and `title`. Run `cargo test -p arcade-set --test rdb`: fails (no file).
- `make_rdb.py --xml mame.xml --db FBNeo.rdb --db MAME.rdb [--out FILE]`: fingerprint records (two per record, `set_fp1`,
  `set_fpm1`), one-ROM record (`crc`, `size`), whole-zip records (`crc`, `size`, `releaseyear`, `publisher`). Stops if a
  game is missing from the XML. Run it; the test passes. Commit.

### 2. Core info, build and documents

Files: `apps/retroclawd-libretro/src/content.rs` (the `.info` writer), `retroclawd_libretro.info`, `tools/build_all.sh` (copy the
`.rdb` with the core), `apps/retroclawd-libretro/README.md`, `CREDITS.md`, `.claude/skills/add-arcade-game` (rerun the script).
`cargo test -p retroclawd-libretro info_file` passes. Commit.

### 3. Prove it

Compare the fingerprints with the zips of a real folder, then scan that folder in RetroArch (scratch copy of its settings)
and count the games and wrong names. Drop a record kind that misnames. Then `cargo clippy` for both crates, push, pull request.
