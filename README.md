<p align="center">
  <img src="assets/icon-256.png" width="128" alt="retroclawd icon">
</p>

# retroclawd

> **Work in progress. Use at your own risk.** This is an active,
> unfinished personal project -- behavior, flags, and file formats can
> change without notice, and things can break. Not accepting outside
> code contributions or issue reports at this time; please don't open
> pull requests or issues on this repo.

A multi-machine retro-computer and console emulator written in Rust. One program, every machine inside it: the
application draws the picture in a window (winit and wgpu), plays the sound, handles keyboards, gamepads, hotkeys, media and the
debuggers, and carries all the machines linked in. There are no machine libraries and nothing else to install.

Two executables come out of the build:

| | |
|---|---|
| `rcd` | **Play.** Every machine, no debugging code at all. |
| `rcdd` | **Develop.** The same program built with the `debug` feature: the browser debugger, the GDB stub, the log sink, `--show-overlay`, `--symbols`, port and memory watch points, instruction history, stepping backwards (`backstep`, `reverse-continue`: [docs/reverse-debugging.md](docs/reverse-debugging.md)) and the diagnostic reports. |
| `retroclawd_libretro` | **Play in RetroArch.** Every machine of `rcd` as one libretro core ([apps/retroclawd-libretro](apps/retroclawd-libretro/README.md)). |

Machines:

| Family | Machines | CPU |
|---|---|---|
| Sinclair | ZX80; ZX81; ZX Spectrum 48K, 128K, +2, +2A, +3 | Z80 |
| Amstrad | CPC464, CPC664, CPC6128, CPC464+/6128+, GX4000 | Z80 |
| Commodore | PET 2001, 3032, 4032 and CBM 8032 (tape, disk); VIC-20; C64, C128 (8502 and Z80, 40/80 columns), 1541/1570/1571/1581 drives | 6502, 6510/8502, Z80 |
| Atari | 2600 (cartridges, joysticks and paddles); 7800 (cartridges, POKEY, 2600 games); Lynx; 5200 (cartridges); 800/800XL/65XE/130XE; ST, Mega ST, STE (floppies, ACSI hard disks, Blitter, DMA sound) | 6507, 6502, 68000 |
| Amiga | Amiga 500, 500 Plus and 1200 (four floppy drives, `.adf`/`.adz`); Amiga CD32 (`.chd`/`.cue`/`.iso` discs, two pads, save memory) | 68000, 68EC020 |
| Sega | Mega Drive / Genesis (cartridges, lock-on, J-Cart, EEPROM); Mega-CD (real BIOS, `.cue`/`.iso`/`.chd` discs); 32X (cartridges, the three boot programs); Master System and Game Gear (cartridges, optional BIOS) | 68000, Z80, SH-2 |
| SNK | Neo Geo (MVS and AES sets, memory card, backup RAM) | 68000, Z80 |
| Arcade | `arcade`: Capcom 1942 and clones; the Capcom CPS1 library; six Capcom CPS2 games; eight Irem M72 family games, R-Type to Air Duel; DoDonPachi, Air Gallet, Hotdog Storm, Thunder Heroes (`--rom` a full MAME set; `--dips lives=5,...`) | 1942: two Z80, two AY-3-8910; Willow: 68000, Z80, YM2151, OKI M6295; M72: V30 or V35, Z80, i8751; DoDonPachi: 68000, YMZ280B |
| NEC | PC Engine / TurboGrafx-16 (HuCards, backup unit, SuperGrafx); CD-ROM² and Super CD-ROM² (no Arcade Card) | HuC6280 |
| Sharp | X68000 (10 MHz; XVI with `--clock 16`) and X68030: floppies, FM and ADPCM sound, mouse, two joysticks; no hard disk | 68000, 68EC030 |
| Coleco | ColecoVision (cartridges, MegaCart; needs its BIOS) | Z80 |
| MSX | MSX1 (cartridges with the Konami, SCC and ASCII chips, `.cas` tapes; needs a BIOS) | Z80 |
| Nintendo | Game Boy and Game Boy Color (MBC1, 2, 3, 5; no boot ROM needed); NES / Famicom (mappers 0-5, 7, 9-11, 34, 66, 69, 71, 79, 87); Super Nintendo / Super Famicom (LoROM, HiROM, no coprocessor chips) | SM83, 2A03, 65C816 + SPC700 |

The CPU cores (Z80, validated with ZEXALL/ZEXDOC; NMOS 6502 with the illegal opcodes, validated with Klaus
Dormann's and Tom Seddon's suites; 68000, validated against SingleStepTests) and the chips several families share
live in `shared/`. In short, the machines have: a real keyboard matrix, video and audio (the Spectrum's
beeper and AY, the CPC's PSG, the C64/C128's SID), real-time tape playback (`.tap`/`.tzx`/`.cdt`/`.pzx`/
`.csw`/`.voc`/`.wav`, C64 `.tap`/`.t64`) with a turbo multiplier and fast-load traps, floppy images (`.dsk`/`.edsk`,
`.d64`/`.d71`/`.d81` and more, writable with `--disk-save`/`--disk-writeback`), cartridges (C64 `.crt`, CPC+
`.cpr`), snapshots (`.z80`, `.sna`, `.szx`, `.p`/`.p81`/`.81`) and this project's own `.state` save states.
The application adds zip and URL inputs, an optional input-latency "run-ahead" mode, CRT shaders, gamepads,
remappable keys and hotkeys, file dialogs, clipboard paste, and (in `rcdd`) a browser debugger with disassembly and
symbol names. Per-machine detail is in each family's `README.md` and `CLAUDE.md` under `machines/`.

## Downloads

[Releases](https://github.com/elpapimango/retroclawd/releases) has one archive each for Windows (x86-64), Linux (x86-64, built on
Ubuntu 24.04) and macOS (Apple Silicon), with `rcd`, `rcdd` and the libretro core. Unpack it anywhere; there is nothing to
install. The programs are not signed, so Windows SmartScreen and macOS Gatekeeper warn on first start. No ROMs or firmware
are included.

A release is made by pushing a tag `vX.Y.Z` that matches the version in `apps/retroclawd/Cargo.toml`
(`.github/workflows/release-artifacts.yml`; started by hand, it builds the archives without publishing).

## Building

**One command** builds both executables:

```
git clone https://github.com/elpapimango/retroclawd
cd retroclawd
tools/build_all.sh            # release; --dev for a debug-profile build, --tools for the assemblers and test tools
```

On Windows use PowerShell: `tools\build_all.ps1` (same arguments; also `smoke_test.ps1`). The `.ps1` files only start the
bash scripts through Git for Windows' bash, so you need Git for Windows and Rust installed, nothing else. (The `.sh`
files keep LF line endings through `.gitattributes`; a CRLF copy fails in bash.)

Afterwards `target/release/rcd sinclair-zx81 --rom <your ZX81 ROM>` just works. Plain cargo does the same:

```
cargo build --release -p retroclawd --bin rcd
cargo build --release -p retroclawd --bin rcdd --features debug --target-dir target/release-debug
```

Smaller builds pick their machines by cargo feature: `--no-default-features --features home` (Sinclair, Amstrad,
Commodore, Atari, Amiga, Sharp), `console` (Sega, SNK, NEC), `arcade` (SNK), or one family (`sinclair`, `amstrad`, `commodore`, `atari`, `amiga`,
`sharp`, `sega`, `snk`, `nec`). The separate `rcdd` target folder keeps both builds cached. `tools/build_all.sh --variant a|c|h` builds the
single-kind programs `rcda` (arcade), `rcdc` (console) and `rcdh` (home computers); with plain cargo:

```
cargo build --release -p retroclawd --bin rcda --no-default-features --features variant-arcade
```

(`rcdc` with `variant-console`, `rcdh` with `variant-home`). Without `--no-default-features` the program is the same, but
cargo compiles every other machine first.

The repository is one cargo workspace:

| Path | Holds |
|---|---|
| `apps/retroclawd` | the application (`rcd`, `rcdd`) |
| `apps/retroclawd-libretro` | the same machines as a libretro core |
| `shared/` | the shared crates: `machine`, `adapter-api` (the typed machine protocol), the Z80, 6502 and 68000 cores, AY-3-8910, uPD765A, WD1770, `.dsk`, tape formats |
| `machines/<family>/` | `sinclair`, `amstrad`, `commodore`, `atari`, `amiga`, `sharp`, `msx`, `sega`, `snk`, `nec`, `nintendo`, `coleco`, `arcade`: machines, chips, formats, ROM tables (`firmware.toml`), documentation, scenario manifests; `roms/` and `software/` hold your own, git-ignored dumps |
| `crates/` | app-only crates (configuration files, file loading, POK cheats) |
| `rctools/` | the scenario runner and integration suites that drive `rcdd` (the command-line tools are their own project, see Tools) |
| `tools/` | build, smoke-test and check scripts |

- `tools/smoke_test.sh` builds `rcd`, boots every machine headless and checks the boot screens against recorded
  hashes. `tools/check_all.sh` runs every check (build, unit tests, smoke test, scenario manifests, integration suites).
- `cargo test --workspace --features debug` runs every unit test; `cargo test -p retroclawd` checks the app without
  the debug feature.

The project used to be eight repositories (the app, `retroclawd-crates`, one per machine family, and
`retroclawd-tools`) tied together by git submodules and a C family ABI; they were merged into this one with their
history in November 2026, and the machines are now linked into the executables.

On Linux, building the GUI needs two system packages (`apt install
libwayland-dev libudev-dev` on Debian/Ubuntu) for windowing and
gamepad support -- Windows and macOS builds don't need anything extra.

## Tools

The command-line tools are a separate project, [retroclawd-tools](https://github.com/elpapimango/retroclawd-tools), released on its own: `rcasm`, an assembler for the 6502, Z80, HuC6280, 65816, SPC700 and 68000 (flat images, relocatable objects, ca65-style sources) whose symbol files `--symbols` reads and whose `.rcdbg` debug information `rcdd --source-info` reads, `rcdis`, a disassembler that writes source `rcasm` assembles back to the same bytes, disk, tape and CHD tools (`rcdisk`, `rctape`, `rcchd`), a linker and image writer for every machine (`rcld`), libraries (`rcar`), asset converters (`rcasset`) and the project driver `rcb` (`rcb new`, `build`, `run`, `debug`, with a hardware kit per machine); `tools/build_all.sh --tools` installs them from crates.io. The cores in retroclawd-core now also include the 65816, SPC700, Super FX, SA-1, and the 68000 family up to the 68030 with its FPU (`rc-m68881`) and PMMU (`rc-pmmu`); the emulator does not have machines for them yet. They share the CPU cores and file-format crates with the emulator through [retroclawd-core](https://github.com/elpapimango/retroclawd-core). `rctools/` here holds `rc-scenarios`/`rc-suite`, the scenario runner and integration suites that drive `rcdd`.

## Running

```
target/release/rcd <machine> [--rom <path-to-rom>] [options]      # after tools/build_all.sh
```

`<machine>` is a positional argument and must come first (e.g. `retroclawd
cpc6128 --rom machines/amstrad/roms/cpc/cpc6128.rom`), the same convention `git`/`cargo`/`docker` use
for their own leading subcommand-like argument. Machine ids are the machines linked into the
program (`rcd -lm` prints the list): `sinclair-zx80`, `sinclair-zx81`, `sinclair-zx-spectrum`, `sinclair-zx-spectrum-128`, `sinclair-zx-spectrum-2a3`, `amstrad-cpc464`,
`amstrad-cpc664`, `amstrad-cpc6128`, `amstrad-cpc464plus`, `amstrad-cpc6128plus`, `amstrad-gx4000`, `commodore-c64`, `commodore-c128`, `commodore-vic20`, `commodore-pet`, `commodore-cbm-8032`, `msx`, `atari-800`, `atari-800xl`,
`atari-65xe`, `atari-130xe`, `amiga-500`, `amiga-500plus`, `amiga-1200`, `amiga-cd32`, `atari-st`, `atari-mega-st`, `atari-ste`, `sharp-x68000`, `sharp-x68030`, `sega-genesis`, `sega-cd`, `sega-32x`, `snk-neo-geo`, `snk-neo-geo-mvs` (the arcade board), `nec-pc-engine`,
`nec-pc-engine-cd`, `nintendo-nes`, `nintendo-snes`, `nintendo-game-boy`, `nintendo-game-boy-color`, `colecovision`. Ids start with the maker, and every machine also answers to short names: `genesis`, `sms`, `gg`, `c64`, `nes`, `snes`, `pce`, `a1200`, `st` and so on (any letter case; `rcd -lm` shows them beside each id). The machine (and every other setting)
can also come entirely from `--game-config`/`retroclawd.toml` -- see
**Machine-specific options** below -- so `rcd amstrad-cpc6128 --disk
game.dsk` works with no `--rom` flag at all once that machine's ROM path is
configured in `retroclawd.toml` (copy `retroclawd.example.toml`, which points at `machines/<family>/roms/` for your own dumps; the
+2A/+3 ROM has no default path, so `sinclair-zx-spectrum-2a3` needs `--rom`).

`rcd` reads `retroclawd.toml` from the current directory; without one there, from your config folder (`%APPDATA%\retroclawd\` on
Windows, `~/Library/Application Support/retroclawd/` on macOS, `$XDG_CONFIG_HOME/retroclawd/` or `~/.config/retroclawd/` on Linux;
`RETROCLAWD_CONFIG_DIR` names another). `--config FILE` picks a file. Only one file is read. Relative `[input] keymap` paths are
relative to the file; relative ROM paths are relative to the current directory, so use absolute ones in the config folder. The
downloaded firmware and games stay in the cache folder (`%LOCALAPPDATA%\retroclawd\cache` on Windows).

This opens a live window showing the machine's video output, booting
straight from the ROM's reset vector (same as powering on real hardware).
The host keyboard types on the emulated one by physical position, or by the character typed
(`layout = "symbolic"`), and can be remapped; gamepads drive the machine's joystick -- see **Key bindings**,
**Keyboard layouts** and **Gamepads** below. On the Spectrum and CPC the arrow keys and Space also
act as joystick 1 (Kempston on the Spectrum by default), alongside their normal meaning.
Running with no arguments at all (e.g. double-clicking the exe with no console attached)
prints usage and exits cleanly instead of erroring.

ROM images are copyrighted and are not bundled with the application -- supply your own dump. Each family's
`docs/firmware.md` says where each file goes and the exact size the machine expects; `--firmware auto` can fetch
them from a RomM server by hash.

**The built-in firmware list.** `docs/firmware.md` lists every firmware file the machines accept, with its size, MD5, SHA-1 and
SHA-256, its region, whether this project has tested it, and where it sits in the [RetroBIOS](https://github.com/Abdess/retrobios)
collection. It starts with the 27 files that run everything tested, then every variant and regional file. The program carries the
same list: `rcd firmware list [machine]` prints it, and `rcd firmware check <file or folder>...` says which of your files are on it
(by hash, names do not matter) and which machines they make ready to run. `rctools/scripts/firmware_registry.py` regenerates it from
the `firmware.toml` files; a unit test fails when a manifest names a hash the list lacks.

### Machine-specific options

Every machine family declares its own options -- ROM paths, and anything
meaningful only to that machine family (e.g. CPC's tape motor policy/RAM
expansion/upper-ROM slots, ZX Spectrum's speaker/joystick/Turbosound
choices) -- rather than the host hardcoding every machine's flags. The host
only owns options that apply the same way across every machine (shaders,
debugger family selection, dump/state flags, `--headless`, etc.).

Two ways to see a given machine's own options:

```
rcd amstrad-cpc6128 --help     # common flags + its own options
rcd -lf                # every discovered family's options, machine and debugger
```

A flag only exists in a given machine's parsed command line if that
machine actually declares it -- e.g. `--ram-banks` only parses under
`amstrad-cpc6128`/`amstrad-cpc6128plus` (the only real hardware with that expansion slot);
`rcd amstrad-cpc464 --ram-banks 2` is a clean clap "unexpected argument"
error, not a silent no-op.

Every family-declared option can also be set in `retroclawd.toml` directly in
the machine's `[machines.<id>]` section (flat, beside shader/fullscreen/vsync/
max_fps -- there is no nested options table), or in a `--game-config` file's own `[options]`
table (which overrides `retroclawd.toml`'s value for the same key) --
precedence is CLI flag > `--game-config`'s `[options]` >
`retroclawd.toml`'s `[machines.<id>]` > the family's own default.
An unrecognized key in either toml table is a clear runtime error naming
the real available options for that machine, not a silent no-op. See the
committed `retroclawd.toml` for commented-out examples for every machine.

A repeatable numbered option (CPC's upper-ROM expansion slots, `--rom-slot
N=path` on the CLI) becomes a nested slot-number table in toml instead of
a single value:

```toml
[machines.amstrad-cpc6128]
rom = "machines/amstrad/roms/cpc/cpc6128.rom"
ram_banks = 3

[machines.amstrad-cpc6128.rom_slot]
7 = "amsdos.rom"
```

### Atari ST, Sega, Neo Geo and PC Engine at a glance

Each family's `CLAUDE.md` and `docs/` hold the detail; these are the entry points.

```
rcd atari-st --firmware auto --disk game.st            # also atari-mega-st, atari-ste; EmuTOS by --firmware auto; --acsi0 hd.img, --program x.prg
rcd sharp-x68000 --firmware auto --disk game.dim       # also .xdf and .d88; sharp-x68030 needs Human68k 3 disks
rcd genesis --rom game.md                              # region from the header (--console-region overrides); --cheats, --lock-on
rcd segacd --firmware auto --disc game.cue             # the real Mega-CD BIOS; .cue, .iso or .chd, or romm:<id>; backup RAM in a file
rcd 32x --firmware auto --rom game.32x                 # the 32X with its three boot programs; battery RAM in a file
rcd snk-neo-geo --firmware auto --rom romm:7017             # a set as .zip or romm:<id>; the system set neogeo.zip by --firmware auto
rcd nec-pc-engine --rom game.pce                            # HuCards, no firmware; --supergrafx, --backup-ram
rcd nec-pc-engine-cd --firmware auto --disc game.chd        # System Card by --firmware auto (--system-card 1|2|3); press Run to start
rcd nintendo-nes --rom game.nes                                 # iNES / NES 2.0, common mappers; battery RAM in saves/nes-<hash>.sav
rcd nintendo-game-boy --rom game.gb                             # also nintendo-game-boy-color --rom game.gbc; battery RAM in saves/
rcd colecovision --rom-bios coleco.rom --rom game.col
rcd msx --rom-bios MSX.ROM --rom game.rom                       # or --tape game.cas; --mapper names the bank chip when the guess is wrong
rcd commodore-pet --firmware auto --program game.prg --run      # its ROMs from your server, or named; --model 2001|3032|4032; also --tape x.tap, --disk x.d64; commodore-cbm-8032
rcd nintendo-snes --rom game.sfc                                # LoROM / HiROM, no coprocessors; battery RAM in saves/snes-<hash>.sav
```

The Atari ST family has save states, floppy and hard-disk writing, an accurate (`--execution-mode accurate`) mode that follows every
bus cycle, and the Blitter and DMA sound on the STE. The Mega-CD has save states and CHD discs; the Neo Geo a memory card
and a backup RAM file. Open points and what is parked are in the [GitHub issues](https://github.com/elpapimango/retroclawd/issues) (older detail: `docs/todo-archive.md`).

### RomM (firmware and games from your own server)

`retroclawd` can read firmware and games from a [RomM](https://romm.app) server you run. Set `ROMM_URL` and
`ROMM_TOKEN` (a read-only client API token) in the environment, or `[romm] url` / `token` in `retroclawd.toml`
(keep the token out of anything you commit; the environment variables win).

```
rcd romm platforms [--all]        # platforms with ROMs or firmware (--all: every platform)
rcd romm games zx-spectrum        # a platform by id, slug or name; --search <text> narrows it
rcd romm firmware [<platform>]    # id, name, size and SHA-1, as an aligned table
rcd romm match [<machine>]        # which firmware on the server satisfies which machine option
rcd cache list | clean (--days N | --all) | remove romm:<id>...
```

Copy an id into the next command: `romm:<id>` is a game and `romm:fw/<id>` a firmware file, accepted wherever a file
is (`--disk romm:42`, `--rom romm:fw/7`, `media = "romm:42"` in a game config). Downloads are cached (move the cache
with `RETROCLAWD_CACHE_DIR`; `cache clean --days 90` removes what has not been used for 90 days).

**Behind a proxy:** downloads use what the machine is set to use: `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` when set,
else the Windows or macOS proxy settings, including a Windows setup script (PAC) or auto-detection. `--proxy none`
connects directly and `--proxy http://host:8080` names one; `[network] proxy` in `retroclawd.toml` does the same. A
proxy that asks for a Windows (NTLM or Negotiate) sign-in is not supported.

**`--firmware auto`** (or `[romm] firmware = "auto"`) fills every ROM option you did not name -- from a flag, the
game config or `retroclawd.toml` -- from the server's firmware, matched by SHA-1: `rcd commodore-c64 --firmware auto`
needs no `--rom-*` flag at all. Which dump satisfies which option is data: each machine family has a `firmware.toml`
(hashes only), staged next to its libraries as `<family>.firmware.toml` by `tools/build_all.sh`. A downloaded file is
checked against the hash it was chosen by before a machine sees it, and `rcd romm match commodore-c128` shows what
would be used (the C128's two BASIC halves are joined into the one image it needs).

### Batch mode (`--headless`)

For scripting, dumps, or debugging without a window, add `--headless`:

```
rcd sinclair-zx81 --rom machines/sinclair/roms/zx81/zx81.rom --headless --max-cycles 2000000 --dump-screen screen.png
```

This runs to completion in the terminal instead of opening a window --
same behavior this tool always had before the GUI existed. Without
`--headless`, a real ROM never executes `HALT` (no keyboard input in
batch mode means it spins forever) -- `--max-cycles` caps it, or Ctrl+C.

### Flags

**Core (common to every machine)**
- `<machine>` -- positional, must come first (required, either here or as
  `machine` in `--game-config`)
- `--region <pal|ntsc|japan>` -- affects clock speed and frame rate
  (default `pal`, or `region` in `--game-config`)
- `--game-config <path>` -- per-game `.toml` file supplying
  `machine`/`region`/`media`/`tape_speed`, plus an `[options]` table for
  family-declared options (see **Machine-specific options** above); any of
  those also given directly on the command line overrides the toml's value
  for that setting, rather than conflicting with it. It also takes, for this game only, a `[keys]` table (host key ->
  machine key name(s), layered over `retroclawd.toml`'s `[keys]` and the machine's own), `layout = "symbolic"`
  (`--layout` still wins), `symbols = "game.sym"` (or a list; loaded before `--symbols`), a `[hotkeys]` table
  (`action = "chord"`, a list or `"none"`, plus `modifier`; `--hotkey` still wins) and `[pads]`/`[pads.1]`
  (`button = "machine key"`, plus `deadzone`). Each replaces only the actions / buttons it names
- `--version` (`-V`) -- print the version, build number and git commit of retroclawd and of every machine family found, and exit; the
  same lines head `--help`, and `--list-adapters` shows them per family. A line reads `retroclawd 0.1.0 build 39 (6bdc7515ff, 2026-10-17)`:
  the **build number** is the number of commits in the repository up to the one built from, the hash and date are that **commit**'s (the
  one that was pushed, once it has been), and `dirty` is added when tracked files differ from it. The host reports the retroclawd
  repository (every machine is linked into the same executable, so there is one build to report; `rcd -lm` lists the
  machines). Built without git, set `RC_BUILD_NUMBER`, `RC_GIT_COMMIT`, `RC_GIT_DATE` (and `RC_GIT_DIRTY=1`).
- `--list-machines` (`-lm`, also `--list-machine` and `--list-cores`) -- print discovered machine ids, grouped as home computers, consoles and arcade, and exit. Under `arcade:` the lines are the supported games of the `arcade` machine, each parent followed by its clones: `- willow (willowj, willowu, willowuo)`. Every group is in alphabetical order.
  `--list-computers`, `--list-consoles` and `--list-arcades` print one group each (or more, given together)
- `--list-adapters` (alias `-lf`) -- print discovered machine/debugger
  family libraries and exit (debugger entries include selector names and
  available options; machine entries include each machine's own declared
  options)
- `--debugger <selector>` -- repeatable family selector; supported forms:
  `debug-ui[:OPT[:OPT...]]`, `debug-log[:OPT[:OPT...]]`,
  `debug-gdb[:port=N]`, `debug-pipe[:name=NAME]`,
  `debugger[:OPT[:OPT...]]` (legacy alias for `debug-ui`), `machine=<path>`, or plain `<path>` (the debuggers take options, never a path: they are built in)
- Every machine is linked into the program (since 2026-11-22 there are no family libraries and no `families/` folder):
  `rcd` is the player with every machine, `rcdd` the same program with the debuggers (`debug-ui`, `debug-gdb`,
  `debug-log`), `--symbols` and the diagnostic reports. Cargo features choose the machines (`home`, `console`, `arcade`,
  or one family); `tools/build_all.sh` builds both executables. "Family" in the options below means a machine family's
  options and, for `--debugger debug-ui` and the like, a built-in debugger.
- `--program <path>` -- optional standalone program to load and run
  instead of booting the ROM, with `--org <0xNNNN>` for its load address
  (default `0x4000`) -- works in both GUI and `--headless` mode; mutually
  exclusive with `--snapshot`/`--tape`/`--load-state`

**Hotkeys**

Emulator actions are bound to key chords in `retroclawd.toml` -- `[hotkeys]`
for every machine, `[machines.<id>.hotkeys]` to override per machine
(`rcd --list-hotkeys [machine]` prints the effective table; `--hotkey ACTION=CHORD`, repeatable, binds one
for a single run: `--hotkey pause=ctrl+KC_P --hotkey reset=none --hotkey modifier=alt_right`, the first flag for an
action replacing what the config bound and later ones adding chords). Layers:
built-in defaults, then `[hotkeys]`, then the machine's table, per binding;
`"none"` unbinds; a list binds several chords (`reset = ["KC_F12", "ctrl+KC_R"]`).
Host keys are written as [QMK keycodes](https://docs.qmk.fm/keycodes_basic)
(`KC_F12`, `KC_PAUS`, `KC_PSCR`, `KC_RALT`, `KC_GRV`, ...; case does not matter,
long forms such as `KC_ENTER` work, and the older spellings `f12`/`alt_right`
still parse). A chord is `key` or `modifier+key` with `ctrl`, `shift`, `alt`,
`super` (or `KC_LCTL`, `KC_LSFT`, `KC_LALT`, `KC_LGUI`; either physical side
matches, and modifiers are matched exactly): `KC_F12`, `shift+KC_F11`,
`ctrl+shift+KC_Q`. QMK's shifted keycodes are chords too: `KC_PLUS` is Shift and
the `=` key, `KC_AT` Shift and `2`, `KC_COLN`, `KC_DQUO`, `KC_UNDS`, ... A key
used by a hotkey is not also sent to the emulated machine.

| Action | Default | What it does |
|---|---|---|
| `reset` | `KC_F12` | reset the machine (CPU only, RAM kept) |
| `fullscreen` | `KC_F11` | toggle borderless fullscreen |
| `mute` / `volume_down` / `volume_up` | `KC_F9` / `ctrl+KC_F9` / `ctrl+KC_F10` | audio mute, volume in 10% steps |
| `overlay` | `KC_F10` | show / hide the debug overlay (cpu panel, or the `--show-overlay` panels) |
| `version` | `KC_LSFT` + `KC_F9` | show / hide the version panel in the overlay (shows the overlay too if it was hidden) |
| `pause` | `KC_PAUS` | pause / resume emulation |
| `screenshot` | `KC_PSCR` | save `screenshots/<machine>-<date>-<time>.png` (UTC) |
| `quick_save` / `quick_load` | `shift+KC_F11` / `shift+KC_F12` | save / load `states/<machine>-slotN.state`, or `states/<machine>-<game>-slotN.state` when a game was loaded (the file stem of the media: `--tape`/`--disk`/`--snapshot`, a game config's `media`, `--program`, `--cartridge`), so games do not share slots; screenshots are named the same way |
| `state_slot_next` / `state_slot_prev` | `shift+KC_F10` / unbound | pick the slot, 0-9 |
| `fast_forward` | `KC_SCRL` (hold) | run 8x faster while held (also tape loading), audio off |
| `rewind` | `shift+KC_SCRL` (hold) | run the machine backwards while held, about 6x; needs `--rewind SECONDS`; audio off |
| `shader_next` / `shader_prev` | `ctrl+KC_F11` / unbound | cycle the bundled shaders |
| `paste` | `shift+KC_INS` | type the clipboard's text into the machine (again to cancel; see **Paste**) |
| `release_mouse` | `ctrl+alt+KC_ENT` | give the captured mouse back (machines with a mouse: a click in the window captures it) |
| `quit` | `ctrl+KC_F12` | quit |
| `load_tape` / `load_disk` | `ctrl+shift+KC_F9` / `ctrl+shift+KC_F10` | file dialog: put a tape / disk in (see "File dialogs") |
| `load_snapshot` / `save_snapshot` | `ctrl+shift+KC_F11` / `ctrl+shift+KC_F12` | file dialog: load / save a snapshot |
| `eject_tape` / `eject_disk` | unbound | take the tape / disk out |
| `load_disk_b` / `eject_disk_b` / `save_disk_b` | unbound | the same for the second drive, drive B (CPC664/6128 and Spectrum +3): choose a disk image for it, take it out, save a copy; replacing or ejecting a drive B disk with unsaved changes is refused unless `--disk-b-save` / `--disk-writeback` can write them first |
| `load_state` / `save_state` | unbound | file dialog: any `.state` file (quick-save slots stay on `quick_save`/`quick_load`) |
| `save_tape` / `save_disk` | unbound | save the cassette recording (`.cdt/.tzx/.voc`, CPC) / a copy of the disk image |
| `freeze` | `ctrl+KC_PAUS` | press the freeze button of a C64 cartridge that has one |
| `next_disk` / `prev_disk` | unbound | swap the disk of an `.m3u` playlist (or the CD, where `--disc` names one) |

The defaults stay on F9-F12, Pause, Print Screen and Scroll Lock because no
emulated machine uses them (the C64's F1/F3/F5/F7 stay the machine's). For a
machine that needs those too, or to avoid clashes while typing, set a hold
modifier: `[hotkeys]` `modifier = "KC_RALT"` makes every hotkey fire only
while Right Alt is held (on Linux/X11 avoid combining it with `ctrl+F1`..`F12`
chords: the X server treats Ctrl+Alt+Fn as a VT switch and never delivers the
key). Quick-save files are this project's internal
`.state` format and need the same `--rom`/`--tape`/`--disk` on load.

```toml
[hotkeys]
modifier = "KC_RALT"         # optional: hold this with a hotkey
mute = ["KC_F9", "KC_M"]
quit = "none"

[machines.commodore-c64.hotkeys]
reset = "ctrl+KC_F12"
```

**File dialogs**

The file hotkeys above open a native file dialog ([`rfd`](https://docs.rs/rfd);
on Linux the XDG desktop portal, so a portal backend such as
`xdg-desktop-portal-gtk` or `-kde` must be running) so you can swap a tape or
disk, load or save snapshots and states, and save a recorded cassette or a copy
of the disk image while the machine runs.

- The machine is held still and silent while a dialog is open, and keys typed
  meanwhile reach neither the machine nor the hotkeys. Cancelling changes
  nothing.
- A dialog opens in the folder last used for that kind of file (tape, disk,
  snapshot, state), remembered in `retroclawd.state.toml` next to
  `retroclawd.toml` (the config is never rewritten); the first time, in the
  folder of the file the session started with, else the working directory. The
  filter shows the extensions that machine takes.
- Putting in a disk or ejecting one the program has written to asks first, in
  the window (the portal has no message boxes): `[S]` save as, `[O]` overwrite
  the original file (when it is known), `[D]` discard the changes, `[Esc]`
  cancel. A disk swapped in later is covered by the same exit policy as the
  `--disk` one: with `--disk-writeback` its own file, with `--disk-save` that
  path, otherwise a warning on exit if it was modified -- never a silent loss.
  `save_disk` saves a *copy* and leaves that exit policy alone.
- `eject_*` and `load_*` are family commands (`DetachMedia`/`AttachMedia`);
  results are shown as one-line messages ("Disk loaded: game.dsk", "Tape load
  failed: ..."). Tape and disk slots exist where the machine has them (ZX81:
  snapshots only; C64 has no snapshots; disks on the +3, CPC664/6128 and C64;
  only drive 0 exists).
- In a `--headless --frames` run the same actions are `--at FRAME:ACTION[=FILE]` (see below): no dialog, the file is named
  on the command line.
- Not done: drag and drop, a recent-files list,
  more than one drive. macOS and Windows use rfd's native dialogs, which were not
  exercised here (this was built and tested on Linux without a desktop portal:
  the hotkeys, the machine pause, the prompt and every command behind them are
  tested, a real dialog window was not seen).

**Paste**

`shift+KC_INS` (the `paste` hotkey) types the system clipboard's text into the machine, one key at a time
(`paste_delay_ms` per key press and release: 120 on the ZX81 and the ZX Spectrum, 200 on the ZX80, whose ROMs miss faster typing, 60 elsewhere), using the same character-to-key table as the
symbolic layout, so it works on every machine. Line breaks become Enter, tabs and no-break spaces become
spaces, typographic quotes and dashes become ASCII, and a character the machine has no key for is skipped
and counted in the message. Pressing it again cancels. It waits while a host Shift/Ctrl/Alt/Super is held.
`[input] paste_case` (or per machine) is `"fold"` (default; every letter is the plain key -- an uppercase
BASIC listing on the C64, and on the SC-3000, whose Shift gives the small letters) or `"exact"` (a capital holds the machine's Shift -- right for Spectrum/CPC text).

**Zip and URL inputs**

Every file the application reads -- ROMs, `--program`, `--disk`, `--tape`, `--snapshot`, `--load-state`,
`--cartridge`, `--game-config`, the `media` of a game config, an `.m3u` playlist and its entries, `--symbols`
and the load dialogs -- can be a path, an `http://`/`https://` URL, a `.zip`, or a `.zip` at a URL. The name
inside the zip (else the URL's file name) decides the format, so `Game.zip` holding `Game.d81` is a `.d81`.
A zip with one file just works; `archive.zip#entry` (also on URLs) picks one file of a zip with several,
and without `#entry` such a zip is an error listing its entries. Unpacked files live in a temporary folder
that is removed when the program exits (a folder left by a killed run is swept at the next start).
One file of a zip may unpack to 2 GiB and a disc set (below) to 4 GiB in all; a larger one is refused.
`--progress` prints download and unpack progress on stderr. `--disk-writeback` refuses a URL or zip source
(use `--disk-save <file>`). `.m3u` entries may be paths, URLs or `zip#entry`.

**Disc images in a zip, and from RomM.** A CD image is several files (a `.cue` sheet and its `.bin` tracks), so a machine
option that names one, such as the Sega CD's `disc`, also takes a `.zip` or `romm:<id>`: the whole archive is unpacked
into `<cache>/unpacked/` (once per archive version; sets unused for a week are removed) and the machine gets the `.cue`
(else a `.gdi`, `.iso`, `.chd`, `.toc`) inside it. A `.chd` (version 5, cdzl/cdlz/cdfl) plays as it is, and a Sega CD game can be saved and loaded with the usual state hotkeys. `rcd segacd --firmware auto --disc romm:6764` plays a game
straight from the server; a single `.iso` or `.cue` on RomM is used as it is.

**Debugger symbols**

The debugger's disassembly shows a name after an address operand (`JSR $FFD2  ; CHROUT`,
`CALL 0x0556  ; LD_BYTES`). The C64/C128 (KERNAL jump table, vectors, VIC/SID/CIA registers) and the ZX Spectrum
(48K ROM entry points, system variables) have built-in names; `--symbols <file>` (repeatable, later files win)
adds your own from an assembler listing (`NAME = $1234`, `NAME EQU 0x1234`), a map file (`NAME 1234`) or VICE
labels (`al C:1234 .NAME`). Z80 `JR`/`DJNZ` and 6502 branches show their absolute target.

**Key bindings**

`[keys]` in `retroclawd.toml` changes which emulated key a host key presses,
for every machine; `[machines.<id>.keys]` overrides it per machine (per
binding). `rcd <machine> --list-keys` prints the machine's key names
(with their aliases), the host key names, and the bindings in effect.

```toml
[keys]
KC_SCLN = "colon"                   # host key = machine key
KC_GRV = "none"                     # the key does nothing
KC_F = ["caps_shift", "1"]          # a list presses several machine keys together
KC_AT = "at"                        # QMK's KC_AT is Shift+2: the machine gets its `at`

[machines.sinclair-zx-spectrum.keys]
KC_CAPS = "symbol_shift"
"shift+KC_7" = "apostrophe"

[machines.commodore-c64.keys]
KC_LBRC = "at"
```

- **Left side:** a host key or a chord, written like a hotkey (`KC_SCLN`,
  `KC_AT`, `ctrl+KC_F1`; `rcd ... --list-keys` lists the names).
  A chord's modifiers are matched exactly, and while a chord is held its
  modifiers are *not* sent to the machine, so `shift+2 = "at"` presses `At`
  and not `At` plus a stray Shift. A plain binding (`f = "b"`) still lets a
  held Shift through. Modifier keys themselves only take plain bindings.
- **Right side:** a name the machine reports, checked at startup. Case and
  `_` don't matter (`symbol_shift` = `SymbolShift`), and `a`, `1`, `left` work
  for `KeyA`, `Digit1`, `ArrowLeft`. A typo is an error listing the valid names.
- **Layers:** `[keys]` then `[machines.<id>.keys]`, per chord; a host key with
  no binding sends its own name, which every machine understands natively.
  A binding on a hotkey's chord (F12 by default) is an error: unbind or move
  the hotkey first.
- This replaces the old `[keymap.default]` / `[keymap.machines.<id>]`
  tables, which now produce an error pointing here.

**Keyboard layouts and keymap files**

By default a host key is the machine key at the same *physical position*
(`positional`): on a German or French keyboard the key labelled `Z`/`A` is in the
QWERTY `Y`/`Q` place and so types `Y`/`Q` on the emulated machine. Set
`layout = "symbolic"` and what the key *types* decides instead:

```toml
[input]
layout = "symbolic"        # or --layout symbolic; "positional" is the default

[machines.sinclair-zx-spectrum.input]
layout = "positional"      # per machine
keymap = "keymaps/spectrum.toml"
```

- **What it does:** letters and digits are matched by the character typed
  (`Shift`+`&` on AZERTY types `1`, so the machine gets `1` without a stray Shift;
  a capital letter keeps Shift). Punctuation is matched through the characters
  each machine family declares its keys type (`!`, `"`, `;`, `[`, ... -- ZX
  Spectrum, CPC and C64 cover the whole punctuation row, the ZX81
  letters, digits and space), and the host's Shift/AltGr used to type it are not
  also sent. A character the machine has no key for falls back to the physical
  key, exactly as in the positional layout -- except an accented letter, which types its plain letter (`é` -> `e`, `Ü` -> `U`, `ß` -> `ss`
  when pasted), and a dead key (an accent waiting for its letter), which types nothing by itself so the composed letter that follows is
  the only thing the machine sees. Paste folds accents the same way.
- **Explicit bindings still win:** a plain `[keys]` entry for a physical key beats the
  layout; chords, hotkeys and pad bindings are always physical.
- **AltGr and the ISO key:** the character is what counts, so the AltGr layer (`@ \ { } [ ] ~ |` on a German keyboard) and the extra key left
  of Z (`<`, `>`, `|`) type the right machine key whenever the machine has one, with AltGr kept from the machine. For a
  fixed binding that key is `KC_NUBS` (`KC_NONUS_BACKSLASH`). `ß`, `Æ` and `Œ` (two letters) type both, a frame apart.
- **Not covered:** dead keys and characters with no letter form (`€`, `¿`) use the physical key; the typed character is
  read as each key goes down, so switching the host layout while the emulator runs just works.
- `rcd <machine> --list-keys` shows the layout and keymap files in effect.

**Shipped keymaps:** `uk`, `us`, `es`, `de`, `fr`, `sv`, `no`, `da` (sources in `assets/keymaps/`, built into
the program) are used by name: `rcd commodore-c64 --keymap de` or `[input] keymap = "de"`. Each selects the symbolic
layout for that keyboard, which types the right characters on the ZX Spectrum, the CPC, the C64 and the other machines
that declare what their keys type. The Atari ST, Mega ST and STE (whose keys are the US positions and whose EmuTOS
uses the US table by default) have explicit bindings in each file, so e.g. Shift+2 on a German keyboard types `"`.
Every character of a US keyboard now has a key on the Spectrum (`\ | { } ~ [ ]` are typed as the ROM's extended-mode sequence, a few frames long) and on the CPC (`~` is Control+2). The 8-bit Ataris declare every ASCII punctuation key, so they need no bindings of their own. A file of the same name next to the config wins. `retroclawd` lists the names when a
keymap is not found.

**US keyboard on the C64:** the shipped `us-c64` keymap (`--keymap us-c64`, or
`[machines.commodore-c64.input] keymap = "us-c64"`) makes a US keyboard type what its keycaps say: `+`
(Shift and `=`), `:`, `@`, `*`, `^`, `_`, quotes, brackets and the shifted number
row. Without it the positional default sends Shift+`=` as the C64's Shift and `=`,
which types nothing useful, because the C64 has its own `+`, `:`, `@`, `*` keys and
a different Shift row (Shift+2 is `"` there). Copy it as the starting point for
another keyboard.

**One arcade game's own settings:** a `[machines.arcade.<game>]` section (with `.keys`, `.hotkeys`, `.input`, `.pads.1`),
named as in `machines/arcade/games/*.toml`, lies over `[machines.arcade]` when that game runs: when it is found in the zip
(a path or `romm:<id>`), or with `rcd arcade --rom willow` and `rom = "..."` in the section.

A **keymap file** is a standalone TOML file with the same `[keys]` /
`[machines.<id>.keys]` tables as `retroclawd.toml` plus an optional `layout`, so a
mapping can be kept per keyboard or shared:

```toml
# keymaps/german.toml
layout = "symbolic"
[keys]
KC_GRV = "none"
[machines.commodore-c64.keys]
"shift+KC_7" = "slash"  # chords here are host chords, like in retroclawd.toml
```

Files are listed in `[input] keymap = "file.toml"` (or a list; paths relative to the
config file) or given with `--keymap file.toml` (repeatable; relative to the working
directory). Layers, lowest first: files from `[input] keymap` (global, then the
machine's), `[keys]`, `[machines.<id>.keys]`, then `--keymap` files. The layout is
`--layout`, else `[machines.<id>.input] layout`, else `[input] layout`, else the
last keymap file that names one, else positional. Errors name the file.

**Gamepads and joysticks**

Connected gamepads (any pad the OS exposes, through the gilrs library) drive
the machine's joystick with no configuration: pad 1 is `Joy1*`, pad 2 is
`Joy2*`, and so on up to pad 4 on a machine with that many ports. D-pad and
left stick are the directions; the buttons are in "Ready-made layouts" below.

| Machine | Joystick keys the pads reach |
|---|---|
| ZX Spectrum (all models) | `Joy1Up/Down/Left/Right/Fire1` -> whichever joystick `joystick_type` selects (Kempston, Fuller, Sinclair 1/2, Cursor) |
| Amstrad CPC / CPC+ / GX4000 | `Joy1*` and `Joy2*` (`Fire1`-`Fire3`) on the keyboard matrix |
| Commodore 64 | `Joy1*` (control port 1, shares CIA1 Port B with the keyboard) and `Joy2*` (port 2, what most games read), `Fire1` only |
| ZX81 | no joystick |

A pad can also trigger the host actions of `[hotkeys]`: write the buttons held together as a chord, `pad1:select+start` (one pad) or
`pad:select+start` (any pad), beside the keyboard chords -- `reset = ["f12", "pad1:select+start"]`. The action fires when the last
button goes down, a hold action (`fast_forward`) lasts while the chord is held, and the chord's buttons are hidden from the machine
until they are let go (the first one of two reaches the machine a moment before the second arrives, as a key would). `pad:` chords
need no `modifier` key. `--list-hotkeys` shows them.

**Ready-made layouts.** Nothing needs configuring: every machine has a layout that ships with the program
(`assets/controllers/layouts.toml`, built into the executable), the same for any controller (Xbox, 8BitDo, DualShock, Switch pads).
Buttons are named by position: bottom, right, left and top face button, shoulders, triggers, the two centre buttons, D-pad and left stick.

| Machine | Layout |
|---|---|
| Mega Drive / Genesis, Sega CD, 32X | left face button = A, bottom = B, right = C, left shoulder = X, top = Y, right shoulder = Z, Start = Start, Select = Mode |
| Atari STE | bottom button = joystick fire and pad A, right = pad B, left = pad C, Select = Option, Start = Pause |
| Amstrad CPC / CPC+ / GX4000 | bottom = Fire1, right = Fire2, left = Fire3 (shoulders and triggers too); on a CPC+ and GX4000 the left stick also moves the analogue joystick |
| Master System, Game Gear, SG-1000, SC-3000 | bottom and left = button 1, right and top = button 2, Start = Pause (Start on the Game Gear) |
| PC Engine / TurboGrafx-16 and the CD unit | bottom and left = II, right and top = I, Start = Run, Select = Select |
| NES, Game Boy, Game Boy Color | bottom and left = B, right and top = A, Start and Select |
| ColecoVision | bottom and right = the two fire buttons; Start 1, Select #, left stick press *, left 2, top 3, shoulders 4 and 5, triggers 6 and 7, right stick press 0 |
| MSX | bottom, left and left shoulder = trigger 1, right, top and right shoulder = trigger 2 |
| SNES | the pad's own diamond (bottom B, right A, left Y, top X), shoulders L and R, Start and Select |
| Neo Geo | bottom = A, right = B, left = C, top = D, Start = Start, Select = coin, right shoulder = Select |
| Arcade | bottom and left = button 1, right = button 2, top = button 3, L1, R1, R2 = buttons 4-6 (L1/R1 turn Forgotten Worlds' dial), Start = Start, Select = coin |
| Amiga | right = the second fire button, every other one the first |
| Amiga CD32 | the pad's own diamond (bottom red, right blue, left green, top yellow), shoulders and triggers = reverse and forward, Start and Select = Play |
| X68000, X68030 | bottom and top = Fire1, right and left = Fire2 |
| Atari 8-bit | every face button, shoulder and trigger is fire; Start and Select are the console keys, a stick press is Option; with `paddles` the pad is a paddle |
| VIC-20 | a face button is fire; L1/R1 turn paddle A and Select is its button, L2/R2 and Start the same for paddle B |
| Atari 2600 | bottom = fire, Start = Game Reset, Select = Game Select, top = colour / black and white, shoulders = the difficulty switches |
| Atari Lynx | bottom and top = A, right and left = B, Start = Pause, shoulders = Option 1 and 2, Select = Option 1 |
| Atari 7800 | bottom and left = button 1, right and top = button 2, Start = Pause, Select = Game Select, left stick press = Game Reset, shoulders = the difficulty switches |
| Atari 5200 | bottom and right = the two fire buttons; left, top, shoulders and triggers = keypad 1, 2, 3, #, *, 0; Start, Select = Pause, left stick press = Reset |
| every other machine | every face button, shoulder and trigger is the one fire button |

**Machine keys with no PC key of their own** have a default too (same file):

| Machine | Keys |
|---|---|
| Atari 8-bit | F1 Help, F2 Start, F3 Select, F4 Option, F5 Break, F6 Inverse |
| Atari 2600 | F2 Game Reset, F3 Game Select, F4 colour switch, F5 and F6 the difficulty switches, Left Ctrl fire |
| Atari Lynx | arrows the joypad, Left Ctrl A, Left Alt B, F2 and F3 Option 1 and 2, F4 Pause |
| Atari 7800 | Left Ctrl and Left Alt the two buttons, F2 Game Reset, F3 Game Select, F4 Pause, F5 and F6 the difficulty switches |
| Atari 5200 | Left Ctrl and Left Alt the fire buttons, F2 Start, F3 Pause, F4 Reset; the keypad is typed |
| Atari ST, Mega ST, STE | Page Up Help, Page Down Undo, End and Shift+End the numeric pad's `(` and `)` |
| Amiga | Page Up Help, Page Down the European key beside Return, End and Shift+End the numeric pad's `(` and `)`, the Windows keys (or Insert and Home) the Amiga keys (the CD32 has no keyboard) |
| X68000, X68030 | the Alt keys Opt.1 and Opt.2; with Ctrl: F1-F5 XF1-XF5, F6 Kana, F7 Romaji, F8 Code Input, Home Help, End Break, Insert Copy, Delete Register, Backspace Symbol, Page Up Hiragana, Page Down Full Width, numeric Enter and `.` the numeric `=` and `,`, Num Lock the front INTERRUPT switch; Shift+End `_` |
| VIC-20 | Escape Run/Stop, Alt Commodore, Page Up Restore |
| PET | Escape Run/Stop, Page Up RVS; on the CBM 8032 End Run/Stop, Page Up RVS, Page Down Repeat |
| MSX | Left Alt GRAPH, Right Alt CODE, Page Up SELECT, End STOP, Page Down the dead accent key, Ctrl and the numeric `.` its `,` |
| ColecoVision | the first keypad is typed; Ctrl+8 and Ctrl+9 the second one's 8 and 9 |
| C64 | Page Up Restore |
| C128 | numeric * Restore, Insert Alt, End 40/80 Display (Page Up Help, Page Down Line Feed, Scroll Lock No Scroll) |
| SC-3000 | left and right Alt the pad's two buttons, End Reset, numeric 8 4 6 2 the cursor keys, F1 Func, F2 Graph, F3 Eng, F4 pi |

`retroclawd.example.toml` lists every setting with its default, then each machine's options, keys and pad buttons (`[machines.<id>.pads.1]`
is pad 1), sorted by machine id; copy what you want to change into your own `retroclawd.toml`. A test writes that file from the code. A hotkey
set on one of these keys wins.

`rcd <machine> --list-keys` prints what each button does. When a pad is plugged in the program prints its slot and name
(`pad 1: 8bitdo Ultimate Bluetooth Controller`), from the controller list in `assets/controllers/devices.toml`, which
`tools/convert_autoconfig.py` makes from RetroArch's gamepad autoconfig profiles (`python tools/convert_autoconfig.py <RetroArch>/autoconfig`).
Your own bindings below replace the layout one button at a time.

`[pads]` rebinds buttons; `[machines.<id>.pads]` overrides per machine. Pad
slots are `[pads.1]`..`[pads.4]` (first pad seen = 1; unplugging one does not
renumber the others). A button can press any machine key, not only joystick
ones -- a list presses several, `"none"` unbinds. `rcd <machine>
--list-keys` also prints the button names and the pad bindings in effect.

```toml
[pads]
deadzone = 0.5               # how far a stick must move to count (0..1)

[pads.1]
south = "Joy1Fire1"
start = "Enter"              # any machine key works
l1 = ["caps_shift", "1"]     # a list presses several together
east = "none"

[machines.commodore-c64.pads.1]
west = "Joy2Fire1"           # e.g. play port 2 games on pad 1
north = "Joy2Up"
```

Buttons: `up down left right` (D-pad), `south east west north` (also `a b x y`),
`l1 r1 l2 r2`, `select start`, `l3 r3`, and `stick_up stick_down stick_left
stick_right` (left stick past the deadzone). The right stick is unused
unless a machine axis is bound to it. The arrow keys and Space
still double as the Spectrum/CPC joystick as before.

**Batch mode (`--headless` only)**
- `--headless` -- batch mode (see above) instead of opening a window
- `--max-cycles <N>` (alias `-mc`) -- stop after N instructions even if
  never halted
- `--frames <N>` -- run N emulated frames the way the window does (a frame
  interrupt each, no stop at `HALT`), then dump; for ROMs that `HALT` while
  they wait for the next frame (the ZX81, `EI`/`HALT` game loops).
  Conflicts with `--max-cycles`
- `--type <TEXT>` (needs `--frames`) -- type TEXT on the emulated keyboard, the way the paste hotkey does (the machine's own
  key names, shifts and pacing); `\n` is Enter. `--type-after <FRAMES>` (default 150) is how long to wait for the prompt: a
  C128 with a real drive (`--true-drive`) probes it for a boot sector first and needs about 500. `--type-delay <MS>` sets the time
  between key events (default: the machine's paste delay, see **Paste**). For example
  `rcd commodore-c128 ... --headless --frames 400 --type 'PRINT 12*34\n' --dump-memory 0x0400:1000` leaves `408` on the screen
- `--at <FRAME:ACTION[=FILE]>` (repeatable, needs `--frames`) -- run a hotkey or file-dialog action at the start of a frame
  (`FRAMES` itself means after the last frame, before the dumps): `reset`, `freeze`, `screenshot[=FILE]`, `quick_save`,
  `quick_load`, `state_slot_next`, `state_slot_prev`, `load_tape|load_disk|load_snapshot|load_state=FILE`, `eject_tape`,
  `eject_disk`, `save_snapshot|save_state|save_tape|save_disk=FILE`, and `key_down=NAME` / `key_up=NAME` (a machine key by the
  name `--list-keys` prints, e.g. `Joy1Up`, held for as many frames as you like; an unknown name fails the run). It is the window's own code (a quick save goes to
  `states/` as usual) with the file named here instead of asked for; each action prints `frame N: <message>`, and a failed one
  (missing file, nothing to save) makes the run exit 1. Actions with no meaning without a window (`pause`, `mute`, `quit`...)
  are refused. For example `--frames 300 --at 100:save_state=a.state --at 200:reset --at 250:load_state=a.state`
- `--dump-audio <file.wav>` (needs `--frames`) -- write everything the machine played as a mono 16-bit 44.1 kHz `.wav`, to check a
  tone's frequency or silence without a sound card
- `--dump-memory <START:LEN>` (alias `-dm`) -- hex-dump memory after the
  run stops, e.g. `--dump-memory 0x4000:16`
- `--dump-screen <path>` -- write the current video frame as a PNG after
  the run stops
- `--dump-snapshot <path>` -- save the machine's registers/memory to a
  snapshot file after the run stops, format by extension (`.z80` or
  `.sna`) -- the save-side counterpart to `--snapshot`
- `--dump-state <path>` -- save the machine's full internal state
  (registers, memory, every peripheral's own live timing state) to this
  project's own `.state` format after the run stops -- the save-side
  counterpart to `--load-state`; never interoperates with other
  emulators, purely for resuming later

**Snapshots and save states**
- `--snapshot <path>` -- load a snapshot file, replacing the machine's
  registers/memory outright instead of booting the ROM. Format by
  extension: `.z80`/`.sna`/`.szx`/`.sp` for `zx-spectrum*`, `.p`/`.p81`/`.81` for
  `zx81`. Conflicts with a standalone program and `--load-state`
- `--load-state <path>` -- load a previously-saved `--dump-state` file,
  restoring the machine's full internal state outright. Requires the same
  ROM (and `--tape`/`--disk`, if the saved state had one attached) to
  already be given. Conflicts with `--snapshot` and a standalone program

**Tape**
- `--tape <path>` -- load a `.tap`/`.tzx`/`.cdt`/`.pzx`/`.csw`/`.voc`/`.wav` tape
  file, playing back real pulses. ZX Spectrum starts when ROM reads EAR;
  CPC loads start from its cassette motor protocol. Conflicts with
  `--snapshot`
- `--tape-speed <N>` -- turbo speed multiplier (default `1`, real time,
  or `tape_speed` in `--game-config`) -- plays the exact same real pulse
  protocol, just faster
- CPC puts `--tape-leader <ms>` (default `2000`, `0` = play the image exactly
  as stored) of silence in front of an attached tape: the firmware waits ~2.4 s
  after switching the motor on before it samples, so images that start straight
  on their first pilot tone (Arkanoid, Killapede, Dan Dare, Joe Blade 2, ...)
  otherwise lose that first block. CPCEC does the same with a 2000 ms hold.
- CPC's cassette motor policy (`--tape-mode`) and ZX Spectrum's fast-load
  trap (`--fast-tape-load`) are machine-declared options now -- see
  **Machine-specific options** above; run `rcd amstrad-cpc6128 --help` or
  `rcd sinclair-zx-spectrum --help` for their exact descriptions/defaults.

**ZX Spectrum interfaces**

One option each, with the interface's ROM (`--rom-...`, or `--firmware auto` where the ROM is known):

- `--disk-interface beta128|plusd|disciple|opus|didaktik` with `--disk game.trd` (`.scl`, `.mgt`, `.img`, `.opd`, `.opu`, `.d40`, `.d80`)
- `--interface1` with `--disk cartridge.mdr`: Microdrives
- `--div-interface divide --ide-image FILE` or `--div-interface divmmc --mmc-image FILE`: an ESXDOS ROM and a hard disk or card
- `--multiface 1|128|3`: its button, like the snapshot button of the disk interfaces, is the key `InterfaceButton`
- `--zx-printer paper.png`: what it printed is written when the machine ends
- `--uspeech`, `--ay-box melodik|fuller`, `--dac ...`: speech and sound

`--snapshot` also takes `.sp` files and +D disk images (`--snapshot-file NAME` picks the snapshot on the disk). The key `RzxRecord` starts an input
recording, and saving a snapshot as `.rzx` ends it. By default F1 is `InterfaceButton` and F2 is `RzxRecord`.

**Disk (`zx-spectrum-2a3`, `cpc664`, `cpc6128`, or `cpc6128plus`)**
- `--disk-b <path>` -- a disk for the second drive, drive B (the CPC664/6128's or +3's external drive; a machine without one refuses it).
  Same formats as `--disk`; AMSDOS finds it by the drive letter (`B:FILE.BIN`, `|B`). `--disk-b-save <path>` writes drive B's modified
  image when the session ends; `--disk-writeback` rewrites each given disk's own file. Put a disk in or out later with the
  `load_disk_b`/`eject_disk_b`/`save_disk_b` hotkeys or `--at N:load_disk_b=FILE`.
- `--disk <path>` -- load a `.dsk`/`.edsk` floppy image into the emulated
  +3/CPC drive. Standard and Extended DSK are auto-detected by content.
  Independent of `--snapshot`/`--tape`.

**Cartridge (`c64`; `.cpr` for the CPC Plus family)**
- `--cartridge <file.crt>` -- plug a cartridge into the C64's expansion port and
  reset, so it starts like a real one switched on. Normal 8K/16K and Ultimax
  images, Simons' BASIC, Ocean, Fun Play, Super Games, Epyx Fastload, System 3,
  Dinamic, Zaxxon, Magic Desk and EasyFlash (flash programming works; `--cartridge-save` keeps it), Action Replay, KCS Power,
  Final Cartridge III, Retro Replay and Expert (freeze button: `freeze` hotkey, ctrl+pause) are
  supported, as is crystalct's Unified Diagnostic Cartridge (our own `.crt` type 0xC640: the standard diagnostic as the 8K chip at `$8000`, the dead test as the one at `$E000`, switched from Ultimax to standard mode by a write to `$DE00`); `--georam 512|1024|2048|4096` fits a GeoRAM; `--serial swiftlink|turbo232` (+ `--serial-net connect:host:port` or `listen:port`) fits a TCP-backed serial cartridge, `--rrnet loopback` an RR-Net ethernet card with no real network, `--printer --printer-out out.txt` a serial-bus text printer; `--true-drive --rom-1541 dos1541.rom` runs a real 1541 (its own 6502 and your DOS ROM) on the IEC bus instead of the instant LOAD traps; any other `.crt` hardware type is a clear error naming the types that
  work. `--program game.p00` loads PC64 `.p00` programs like `.prg`.
- BASIC `SAVE"name",8` to an attached `.d64` works (`@0:name` replaces); persist it with
  `--disk-save <path>` or `--disk-writeback`. `.d71`/`.d81` are writable too (shared CBM DOS allocator). C64 `--disk` also takes `.g64` and `.nib` (decoded to sectors; with `--true-drive` the raw tracks are kept, copy protection included, and saved as `.g64`), `.x64`, a single-file `.zip`, and an `.m3u` playlist (first disk attached; bind the `next_disk`/`prev_disk` hotkeys to swap).
- `.tap` cassettes load instantly through the KERNAL (`--run` types `LOAD` and `RUN`); BASIC `SAVE"x",1` records to
  `--tape-save out.tap`. `--fast-tape-load false` (config) plays every pulse in real time instead.
- ZX81: `--tape game.p` (also `.81`, `.p81`) plays the file as the cassette signal for `LOAD ""` (real speed, about 307 bit/s: a
  small program takes seconds, a 16K one minutes); BASIC `SAVE "NAME"` is recorded and written by `--tape-save out.p`
  (or `.81`, `.p81` with the name). The ZX81 `.p` can also be saved straight from memory with `--dump-snapshot out.p`.
  `.tzx`, `.pzx`, `.csw`, `.voc` and `.wav` tapes play too (real time; rescaled to the ZX81's 3.25 MHz clock).
  The ZX80 does the same with `.o` (or `.80`) files, as `--tape` or `--snapshot`. On both, `--display beam` (the default) draws what the program sends to the
  television, hi-res included, and `--display memory` always decodes the display file.
  `--fast-tape-load` makes `LOAD` store the file at once after the ROM has matched its name from the real signal (a 16K
  program is otherwise minutes of tape). A machine with a 16K or larger pack (`--ram-kb 16`) takes about 2.4 s to reach its prompt.
- `mouse = "1351-port1"` (or `1351-port2`, `paddle-port1`, `paddle-port2`) in `[machines.commodore-c64]` turns the host mouse into a 1351
  or a paddle pair; keys `Paddle1AInc` etc. drive paddles from the keyboard or a pad. `mouse = "lightpen"` is a light pen, on the C128 too.
- `--reu off|128|256|512` fits a Commodore REU (1700/1764/1750) on the expansion
  port (not together with a cartridge); programs reach it through `$DF00-$DF0A`
  and `$FF00`.
- `--region ntsc` selects the NTSC machine (1.022727 MHz, 65x263 raster, 60 Hz; `--vic-chip 6567r56a` the first chip's 64x262);
  pair it with the `-03` KERNAL (`kernal-901227-03.bin`), which detects the
  standard itself -- the older `-01` KERNAL does not.

**Display**
- `--no-border` (alias `-nb`) -- render just the 256x192 active picture,
  without the border real hardware shows around it. Border is on by
  default (white on ZX81; the ZX Spectrum ULA's actual current border
  color otherwise); applies to both the GUI and `--headless --dump-screen`
- `--fullscreen` -- open the GUI window already fullscreen (borderless,
  current monitor's resolution); F11 toggles fullscreen live either way
  (GUI only)

- `--shader <name-or-path>` -- GUI post-processing shader. Bundled names:
  `crt`, `scanlines`, `sharp-bilinear`, `crt-geom`, `zfast-crt`, and
  `crt-potato`, `crt-easymode`, `crt-lottes`, `crt-caligari`, `crt-aperture`,
  `lcd3x`, `bicubic`, `pixellate`, `lcd1x`, `zfast-lcd`, `dot`, `smootheststep`, `smuberstep`, `controlled-sharpness`, `sharp-bilinear-scanlines`, `aa-shader-4`, `advanced-aa`, `scale2x`, `scale2xplus`, `epx`, `scale3x`, `sabr`, `xbr-lv2`; `crt-bloom`, `smaa` and `crt-hyllian` are multi-pass presets; any other value is loaded as a custom WGSL file. `--shader`
  is GUI-only. `crt-royale` and `mame_hlsl` are deferred because their
  upstream libretro presets require multi-pass render targets.
- `--shader-intensity <0.0-1.0>` -- overall curvature/mask strength for
  `crt`, `crt-geom`, `zfast-crt`, and `crt-potato` (default `0.6`). Ignored by
  `scanlines`, `sharp-bilinear`, and passthrough.
- `--scanline-intensity <0.0-1.0>` -- scanline strength for `crt`,
  `scanlines`, `crt-geom`, `zfast-crt`, and `crt-potato` (default `0.3`).
  Ignored by `sharp-bilinear` and passthrough. Both parameters also work as
  `shader_intensity` and `scanline_intensity` in `retroclawd.toml`.
  `fullscreen`, `vsync` (`false` = `--no-vsync`), `max_fps` and `present_mode` (`auto`, `fifo`,
  `mailbox` or `immediate`, as `--present-mode`) can be set there too, under `[default]` or a machine's
  own section; the command line wins.
- New shader ports keep upstream calibration values internally; no additional
  TOML/CLI parameters exist yet. `crt-geom` uses fixed progressive geometry
  and classic aperture mask, `zfast-crt` uses fixed zfast scanline/mask values,
  and `crt-potato` uses a procedural mask in place of its upstream PNG mask.

**Performance / input latency**
- `--run-ahead <N>` -- speculatively steps a cloned copy of the machine N
  extra frames ahead each tick and displays *that* clone's frame instead
  of the real machine's own, reducing perceived input latency (the real
  machine is never mutated by this). `0` (default) disables it entirely
  at zero extra cost (GUI only)
- `--rewind <SECONDS>` -- keeps that many seconds of the machine's recent
  past (a saved state ten times a second, at most 512 MB) for the `rewind`
  hotkey. `0` (default) keeps nothing (GUI only); a machine that cannot save
  states cannot rewind

**Debugger families (GUI-only)**
- `--debugger debug-ui[:port=<N>]` -- browser debugger HTTP interface
  (`:port=9090` style inline option)
- `--debugger debug-log[:stdout][:file=<path>][:level=<trace|debug|info|warn|error>][:engine_level=<level>]`
  -- text diagnostics sink. `stdout` is a shorthand token (`output=stdout`);
  `file=...` overrides output to file when both are supplied. The first two
  bare tokens are positional shorthand for `output` then `level`, so
  `--debugger debug-log:.\output.log:debug` writes `output.log` at `debug`
  (a Windows drive prefix such as `C:\logs\out.log` stays one token). The
  third-party engine stack (wgpu/naga/winit/gamepad/audio) is held to
  `engine_level` (default `warn`) so `level=debug` shows the emulator's own
  diagnostics instead of tens of thousands of shader-compiler lines; set
  `engine_level=debug` to see them. Like every debugger it attaches to
  the GUI's emulation thread -- with `--headless` it is ignored (with a
  warning).
- `--debugger debug-gdb[:port=<N>]` -- GDB remote serial protocol stub: registers, memory, step, continue, breakpoints,
  watchpoints (`watch`, `rwatch`, `awatch`), and each CPU of the machine as a thread
- `--debugger debug-pipe[:name=<NAME>]` -- commands over a named pipe (a Unix socket elsewhere), one at a time with
  `rcdd ctl`; also works with `--headless` (`docs/debugging-dumps.md`)
- You can load several at once, e.g.:
  `--debugger debug-log:stdout:file=.\\output.log:level=debug --debugger debug-ui:port=9090`

**Diagnostics**
- `--debugger debug-log:...` controls runtime diagnostics (keyboard events,
  HALT transitions, audio/tape diagnostics, and the other INFO logs) without
  enabling console output in normal runs
- `--show-overlay` (alias `-so`) -- show a semi-transparent GUI debug
  overlay. Optional colon-delimited panel list, e.g. `--show-overlay
  cpu:mem:tape`:
  - `cpu` -- frame-rate/register/HALT (6502 view includes A, P with
    `NV-BDIZC` flags, PC, S, X, and Y)
  - `mem`/`memory` -- hex dump of a 16-byte window at PC, plus the
    machine's paging/bank summary (when it has one)
  - `disk` -- floppy controller phase + motor state (ZX Spectrum +2A/+3,
    CPC664/6128)
  - `tape` -- cassette motor state, playback progress (`pos/total`,
    percent), T-states until the next EAR-line edge, a numeric list of
    recent pulse widths in T-states (compare against the standard ROM
    protocol's known-good values: pilot ~2168T, sync ~667/735T, bit0
    ~855T, bit1 ~1710T -- this is the real signal for "is the tape
    decoding actual bits or garbage"), and a time-uniform ASCII EAR-bit
    waveform bar (ZX Spectrum, CPC)
  - `version` -- the retroclawd version line and the line of the family running this machine (version, build number, commit, date);
    the `version` hotkey (`shift+f9`) flips this panel at any time
  - `all` -- every panel

  A bare `--show-overlay` (no value) shows `cpu` only. A panel with
  nothing to report on the current machine (e.g. `disk`/`tape` on
  ZX81/C64) renders as `n/a` rather than being omitted or erroring.

Example: load and run a standalone test program instead of the ROM's own
boot code, then dump the first 16 bytes of RAM afterward:

```
rcd sinclair-zx81 --rom machines/sinclair/roms/zx81/zx81.rom --program program.bin --headless --dump-memory 0x4000:16
```

Example: boot a ROM for a while, then save what's on screen:

```
rcd sinclair-zx81 --rom machines/sinclair/roms/zx81/zx81.rom --headless --max-cycles 2000000 --dump-screen screen.png
rcd sinclair-zx-spectrum --rom machines/sinclair/roms/zx-spectrum/spec48.rom --headless --max-cycles 2000000 --dump-screen screen.png
```

Example: boot with both debugger UI + debug-log families:

```
rcd sinclair-zx-spectrum --rom machines/sinclair/roms/zx-spectrum/spec48.rom --debugger debug-ui:port=9090 --debugger debug-log:stdout
# then open http://127.0.0.1:9090/
```

Example: CPC with its own machine-declared options, RAM expansion, and an
expansion ROM slot:

```
rcd amstrad-cpc6128 --rom machines/amstrad/roms/cpc/cpc6128.rom --ram-banks 3 --rom-slot 7=amsdos.rom --tape-mode caprice
```


**Atari 8-bit (`atari-800`, `atari-800xl`, `atari-65xe`, `atari-130xe`)**

The Atari Family's 8-bit machines (`atari_8bit_adapter`, linked in beside the ST family's). Required `--rom-os` is 10240 bytes on 800, 16384 on XL/XE;
optional `--rom-basic` is 8192 bytes.
`--region pal|ntsc` and `--execution-mode fast|accurate` select real raster and
instruction-batched/per-bus-cycle Chip clocks. The Machine reuses the shared NMOS
6502 Core and MOS 6520 PIA, with ANTIC, GTIA and POKEY.

Explicit Altirra replacement ROMs boot to BASIC and execute `PRINT 12*34` as
`408` on every profile in both Regions/modes. XL/XE adds stock PORTB ROM/self-test
selection and independent 130XE CPU/ANTIC bank routing. Keyboard, digital
joysticks (four on 800, two on XL/XE), debugger and State are wired.
Raw/XEX Programs, writable ATR/XFD D1:/D2:, standard CAS playback and CAR
types 1/2/12/13/14 are supported. Real OS tests prove D2 writes/reads,
cartridge boot and cassette load/execution through CIO. Media uses PIA/POKEY
serial pins, not CPU loader traps. Game-config Media inference recognizes
CAS/XFD/CAR; Atari tape/disk dialogs filter CAS and ATR/XFD.

Accurate Acid800 scores 56/1/1 on 800 (only XL-only banking fails) and 57/0/1
on XL/XE. Fast mode scores 43/14/1 and 44/13/1. PAL/NTSC agree.
HSCROL feedback, phantom PM DMA, GTIA modes 9/10/11/pseudo-E and PIA control
history are implemented. Fast mode remains instruction-batched; passing the
diagnostics is not full hardware or game compatibility.
State v5 adds explicit profile/MMU/Media/control history and reads v1-v4 on
800 without changing their serialized layouts or the Family ABI.
Preserve old files for rollback.

Per-machine manifests compare against Atari800 (7.2.1 for pictures and memory, its libretro core 7.0.0 for typed input and
cassette boot, which the standalone program cannot do) and judge Acid800 by its own verdict lines (the reference fails 31 of
its tests): each reports 58 passed, 0 failed and 2 known gaps (fast mode's Acid800, instruction batching). Cassette boot
(`--tape` with START held at power-on) works. Original Atari firmware, general games, analogue output and all abnormal DMA
overlaps remain unverified. See `machines/atari/docs/atari800-gaps.md`.

**Commodore VIC-20 (`vic20`)**

The Commodore Family's VIC-20 (`vic20_adapter`, linked in like every machine) provides an NMOS 6502,
VIC-I video/sound, two VIAs, keyboard/joystick, PAL/NTSC, expansion RAM, raw/PRG
programs, debugger integration and save states. Required firmware flags are
`--rom-basic`, `--rom-kernal` and `--rom-char`. `--ram-expansion` selects
`none|3k|8k|16k|24k|32k|35k`.

`--execution-mode fast|accurate` clocks Chips after instructions or on each
CPU bus event, respectively. Both modes support PAL and NTSC. Sub-clock VIC-I
effects, interlace, paddles and light pen
remain unimplemented. **Real PAL/NTSC boots, BASIC typing, tone pitch, state
continuation and frame budgets pass in both modes.** Sixty-two scenarios pass,
with boot/input/program/cassette/disk/cartridge output and external Dead Test memory
compared against hash-pinned VICE 3.9 captures. There are no known scenario gaps;
this does not establish full hardware fidelity. `--tape` plays read-only VIC-20 TAP v0/v1
(platform 1, matching PAL/NTSC header), through the real KERNAL and VIA motor/sense/read pins.
Tape recording and analogue motor timing are not implemented.
`--true-drive --disk game.d64` connects the existing real 1541 at IEC device 8;
supply `--rom-1541` or use `--firmware auto`. Writable D64, disk export/writeback,
swapping and complete Drive save states work without a loader trap. Drive CPU
steps remain instruction-granular in both execution modes.
`--cartridge game.a0` accepts generic read-only ROMs: raw `.20/.40/.60/.a0/.b0`,
or load-address-prefixed `.prg/.bin/.rom`. Real KERNAL startup, attach/eject reset,
read-only mapping and ROM-identified Save states work. Overlapping RAM expansion
is rejected; banking, flash, cartridge RAM, VIC CRT and multi-file assembly are unsupported.
Calibrated single-voice RMS agrees within 1%;
see `machines/commodore/docs/vic20-gaps.md`. Do not apply the broader media
support claims for other machines to the VIC-20.

The Family also supplies a shared C16/Plus4 TAP-v2 parser/writer, consumed by
the `rctape` feature branch for inspection, structural validation and exact
half-wave normalization. This is a media prerequisite, not a C16/Plus4 Machine
or cassette playback implementation. See the Family README and tools manual
for supported headers, size limits and explicit-output behavior.

**Commodore 128 (`c128`)**
- `--mode c128|c64` (boot into C128 or C64 mode), `--display 40|80` (VIC-IIe or VDC screen), `--vic-accuracy
  line|cycle`, `--run` (auto-type `LOAD`/`RUN` for the attached media), `--drive-type 1541|1570|1571|1581`,
  `--true-drive` (a real drive CPU on the IEC bus), and the ROM options `--rom-kernal`, `--rom-basic`,
  `--rom-char`, `--rom-c64-kernal`, `--rom-c64-basic`. `rcd commodore-c128 --help` has the full list.

**Commodore execution modes (`c64`, `c128`)**

`--execution-mode accurate|fast` selects the per-bus-cycle (default since 2026-12-26,
PAL and NTSC) or the instruction-batched VIC-II/VIC-IIe engine. Accurate shows raster
effects and BA stalls as the chip does; fast needs less of the computer.
The C128 Z80 and 2 MHz CPU paths remain instruction-batched. Media traps and
true-drive emulation remain independent Options.

Set `execution_mode = "fast"` under `[machines.commodore-c64]` or `[machines.commodore-c128]`
in application configuration, or under `[options]` in a game configuration.
Normal CLI > game > application > Family precedence applies per Option key.
The older `vic_accuracy = "line"|"cycle"` key remains supported; contradictory
explicit old/new selections are errors, even across configuration layers.
A save state loads only in the mode it was made in: one from before 2026-12-26 usually needs `--execution-mode fast`.
See the Commodore Family README for fidelity limits and real-time media settings.

### Current debugger and family status

Debugger UI now supports reverse stepping, watches, conditional breakpoints, step-over, typed
register editing, `.POK` trainer import, machine-provided Bitmap Explorer palettes/defaults. Disassembly and the single-instruction assembler follow the CPU that runs (Z80 or
6502, the C128 switches with its running CPU), with symbol names (see **Debugger symbols**). Machines run through `adapter-api`'s typed protocol and are linked into the program (no
libraries are loaded). See the [GitHub issues](https://github.com/elpapimango/retroclawd/issues) for what is open and what is parked.

## Development

```
cargo test --workspace --features debug   # unit tests (with the feature: the debug hooks have tests)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

The app's own tests use `crates/adapters/test-adapter`, a do-nothing machine; each machine has its own unit
tests.

### How the machines are checked

Against outside facts, never against our own earlier output:

- **Scenario manifests** (`machines/<family>/<machine>.manifest.toml`, run by `rc-scenarios` from `rctools/` against
  `rcdd`): boot picture, typed input, media, audio pitch and duty, save states and frame timing, with goldens made by a
  reference emulator (pinned by hash, never committed). A known gap is written down with its reason and fails the run
  when it starts passing. `tools/check_all.sh` runs them all.
- **Reference emulators, as black boxes** (ZEsarUX, VICE, Caprice32, Hatari and ASE, Atari800, Genesis Plus GX and
  PicoDrive, FinalBurn Neo and MAME, the Beetle PC Engine cores), driven from `rctools/scripts/` (`libretro_run.py` is a
  minimal libretro frontend that also types and holds keys). Where two references disagree, the documentation and the
  second reference decide.
- **Probe programs** run in the emulator and the references: 68000 timing probes for the Atari ST, test discs for the
  Mega-CD (`machines/sega/scenarios/mcd/`, booted through the real BIOS), test cards for the PC Engine. Every hardware
  fact in a machine is a row of its family's `docs/hardware-facts.md`, tagged by its source.
- **CPU cores** (in retroclawd-core): Z80 against ZEXALL/ZEXDOC, the 6502 against Klaus Dormann's and Tom Seddon's
  suites, the 68000 against SingleStepTests.
- **Third-party diagnostics** the author recorded on real hardware (CPC Acid Tests Suite, Acid800, z80test and others),
  fetched by `tools/fetch_diagnostics.sh`, never committed.

See `CLAUDE.md` for the workspace's crate layout and architecture notes.

## License

rcd is free software under the **GNU General Public License v3.0 or later** (see `LICENSE`). Third-party
material keeps its own terms and is credited in `CREDITS.md`: the CRT shaders are ports of GPL-licensed libretro
shaders (see `CREDITS.md`). No ROM image or piece of commercial software is part of this repository or its
history; you need your own dumps (or `rcd --firmware auto` with a RomM server).

## Contributing / issues

Not accepted right now -- this is a personal work-in-progress project.
Pull requests and issues will be closed unreviewed.
