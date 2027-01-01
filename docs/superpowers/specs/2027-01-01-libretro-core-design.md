# One libretro core for everything rcd runs: design

Status: approved by the owner 2027-01-01 (issue #358).

## Intent

RetroArch (and any other libretro frontend) gets one core, `retroclawd_libretro`, with every machine `rcd` has. It is built by
`tools/build_all.sh` together with `rcd` and `rcdd`, from the same machine features, so it can never lag behind.

- **Goals:** every machine and media type of `rcd`; firmware, saves, options, disk swapping and save states the libretro way.
- **Non-goals:** debugging of any kind; RomM or any network access; what RetroArch does itself (shaders, bezels, recording,
  hotkeys, fast forward); the Online Updater and platforms other than Windows (the code stays portable).
- **Failure would be:** a second copy of the launch or input logic that drifts away from `rcd`.

## Approaches

1. **Move the shared logic into `crates/host` and use it from both programs (chosen).** The media routing, key bindings, pad
   layouts and auto-run leave `apps/retroclawd`; the core is a thin translation of the libretro API.
2. Link the whole application into the core: no move, but it brings the window, graphics and sound libraries into a DLL that uses none.
3. Copy the code: quickest, and the two drift apart.

## Behaviour

| Area | Rule |
|---|---|
| Machine | Core option `retroclawd_machine`, default `auto`. Auto: file extension, then contents (arcade set by checksum, disc and disk headers), then the name of the folder. An ambiguous file (`.bin`, `.dsk`) may need the option. No game: the chosen machine boots on its own. |
| Options | Every option a machine declares that a player can choose (`Bool`, `Enum`, small `Int`) is a core option `retroclawd_<machine>_<key>`; only the running machine's are shown. Changing one takes effect at the next start of the game. Files, paths, network and output options are not offered. |
| Firmware | `<system>/` and its subfolders, by checksum, against the same manifests as `--firmware auto`; then rcd's own firmware cache (read only). A missing required file is named in an on-screen message. |
| Saves | Battery RAM, backup RAM, memory cards and settings RAM go to files in the frontend's save folder, `<game>.<option>`. Disks written to are saved there as a copy; the game's own file is never changed. |
| Input | RetroPad through rcd's pad layouts (4 ports), analogue sticks and triggers, mouse, and the keyboard with rcd's key names (positional layout). |
| Disks | `.m3u` and the disk control interface (eject, choose, insert, add). |
| Save states | The machine's own state in a fixed-size buffer with its length in front. The size is settled at load with room to spare; a state that does not fit is refused, never truncated. |
| Video, sound | XRGB8888, one picture per `retro_run`; geometry follows the machine. Stereo 16-bit at the machine's rate. |
| Failure | No panic crosses the C boundary: a crashed machine shows a message and keeps the last picture. |

## Testing

Unit tests in the host and core crates; `tools/libretro_check.py` runs every machine through the built DLL and compares its picture
with `rcd --headless --dump-screen` at the same frame, and checks save state round trips; then a selection in the installed RetroArch.
