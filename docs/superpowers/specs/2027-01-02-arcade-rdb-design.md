# A RetroArch database for the arcade games

## Why

RetroArch's scanner adds only the games a database knows. The FBNeo and MAME databases know an arcade game by the checksum
of the whole zip, so another packing of the same ROMs is not found: of 58 zips of supported games in one folder, the scan
added 6. The core's `.info` file also names no arcade database that a RetroArch install has (`Arcade (various)`).

## Goals

- `retroclawd - Arcade Games.rdb` holds every game of the `arcade` machine (265 today, clones included).
- Scanning a folder adds the supported games, however their zips were packed, as far as the installed RetroArch allows.
- A new arcade game cannot be added without the database noticing.

Not goals: Neo Geo, other machines, box art, publishing the file to libretro-database. No ROM data is committed, only
names and checksums.

## Approaches

1. **Our own database** (chosen by the owner): exact list of what runs, matches by contents. A separate playlist, and box
   art may not be found automatically.
2. Add `FBNeo - Arcade Games|MAME` to the `.info` file: one line and their box art, but only exact packings, and MAME lists
   far more than runs here.

## The file

The format is [libretro-db](https://github.com/libretro/RetroArch/blob/master/libretro-db/README.md): a header, MessagePack
records, a count. Each record has `name` (the title) and `rom_name` (`<game>.zip`). Per game:

| Record | Fields | Finds | RetroArch |
|---|---|---|---|
| contents | `set_fp1`, `set_fpm1` | a zip with exactly the set's files: merged, or not | newer than the owner's (Nov 2025), which lacks it |
| one ROM | `crc`, `size` of a file only this game has | a zip holding that file | hoped to work on the owner's; **to be proven by a scan** |
| whole zip | `crc`, `size` from the FBNeo and MAME databases | those exact packings | any |

The set's files are the full list of `mame -listxml` (0.289), not ours: 44 of the 58 zips also hold PLDs and other files
the emulation does not load. 17 games have no file of their own (`agallet` and its regions, `sf2ea`...) and get no "one ROM"
record.

## Parts

- `machines/arcade/tools/make_rdb.py`: game lists + `mame -listxml` + the two installed databases -> the `.rdb`.
- `apps/retroclawd-libretro/retroclawd - Arcade Games.rdb`: committed next to the `.info` file.
- `retroclawd_libretro.info`: `database` names `retroclawd - Arcade Games` instead of `Arcade (various)`.
- A unit test: every game of `arcade-set` has a record under its name and title.
- The libretro README (copy the file to `database/rdb`), `CREDITS.md`, and the `add-arcade-game` skill (rerun the script).

## How it is checked

The script's fingerprint and reader against the 58 zips and an existing database; then a real scan in RetroArch of that
folder, counting games added and looking for a clone named where the parent should be (a merged zip holds both). A record
kind that does harm or never matches is dropped. Without a newer RetroArch, the fingerprints are checked only against its
source.

## Left to the builder

Which file stands for a game in the "one ROM" record, and the order of the records.
