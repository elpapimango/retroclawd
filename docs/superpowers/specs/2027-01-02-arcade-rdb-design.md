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
| contents | `set_fp1`, `set_fpm1`, `crc` | a zip with exactly the set's files: merged, or not | with content matching (1.22.2 of 2027-01-02 has it) |
| whole zip | `crc`, `size` from the FBNeo and MAME databases | those exact packings | any |

The set's files are the full list of `mame -listxml` (0.289), not ours: 44 of the 58 zips also hold PLDs and other files
the emulation does not load.

## What the scan showed (2027-01-02, RetroArch 1.22.2)

The installed build does match by contents. It drops a fingerprint hit on a record without a `crc`, so those records carry
the fingerprint as one. A third kind of record (one ROM file only that game has) named merged zips after a clone
and is gone. With the two kinds left, the scan of the 58 zips added 58 games, none misnamed.

## Parts

- `machines/arcade/tools/make_rdb.py`: game lists + `mame -listxml` + the two installed databases -> the `.rdb`.
- `apps/retroclawd-libretro/retroclawd - Arcade Games.rdb`: committed next to the `.info` file.
- `retroclawd_libretro.info`: `database` names `retroclawd - Arcade Games` instead of `Arcade (various)`.
- A unit test: every game of `arcade-set` has a record under its name and title.
- The libretro README (copy the file to `database/rdb`), `CREDITS.md`, and the `add-arcade-game` skill (rerun the script).

## How it is checked

The unit test, and a scan in RetroArch of a folder of zips, counting games added and names.

## Left to the builder

The order of the records.
