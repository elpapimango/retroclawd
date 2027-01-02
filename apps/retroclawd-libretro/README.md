# retroclawd as a libretro core

Every machine of `rcd` in one core for RetroArch and other libretro frontends. No debugging code, no network.

`tools/build_all.sh` builds it with `rcd` and `rcdd`, for the same machines (`--only libretro` builds it alone). Copy
`retroclawd_libretro.dll` (`.so`, `.dylib`) from `target/release/` to the frontend's `cores` folder and `retroclawd_libretro.info` to `info`.

## Scanning arcade games

RetroArch adds only the games a database names. Copy `retroclawd - Arcade Games.rdb` to RetroArch's `database/rdb` folder, then
scan the folder of zips. The games go into a playlist of that name. It names the games of the `arcade` machine, not the Neo Geo.

A zip is known by the ROMs in it, whatever packed it (a full set of MAME 0.289, merged or not), by a RetroArch with that
matching (1.22.2 of January 2027 has it). An older one knows only the packings of the FBNeo and MAME databases.
`machines/arcade/tools/make_rdb.py` writes it.

## Use

- **Machine:** found from the file's type, then its contents, then the name of its folder. Where that picks wrong, set the core option
  *Machine*. Without a game, the machine chosen there starts alone.
- **Options:** each machine's own settings; only those of the running machine are shown. They count from the next start of the game.
- **System ROMs:** anywhere in the frontend's `system` folder (four folders deep), under any name: they are known by checksum. Images
  `rcd` has downloaded are used too. A missing one is named on the screen. The Neo Geo wants `neogeo.zip` by that name.
- **Saves:** battery memory and memory cards are `<game>.<option>` in the save folder. A disk or cartridge the machine writes to is saved as
  `<game>.saved.<type>` and used the next time; your own file is never changed. Delete the copy to start fresh.
- **Several disks:** an `.m3u` playlist, changed in the frontend's disk menu. The X68000 gets the first two in its two drives.
- **Starting:** programs start by themselves; tapes and disks too unless *Auto-start* is off.
- **Keyboard:** by position, as on a US keyboard. In RetroArch turn on Game Focus (Scroll Lock), or its hotkeys take the keys.

Shaders, bezels, recording and hotkeys are the frontend's. Cheats are not connected to the frontend's cheat menu.

## Code

| File | Holds |
|---|---|
| `lib.rs` | the functions of `libretro.h`, the picture size, the frame rate, save-state buffers |
| `session.rs` | one running game: building the machine, media, saves, a frame |
| `content.rs` | which file types go where, and which machine a file is for |
| `options.rs` | core options from the machines' profiles |
| `input.rs` | pads, mouse, keyboard |
| `frontend.rs`, `ffi.rs` | calls to the frontend, the types of `libretro.h` |

A new machine needs nothing here unless its files have a type other machines use too (`content.rs`). When the file types change, a test asks to
renew the `.info` file: `RC_WRITE_INFO=1 cargo test -p retroclawd-libretro info_file`.

`python tools/libretro_check.py` runs every machine in the core and in `rcd` and compares the pictures, and checks save states.
