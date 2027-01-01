# CLAUDE.md

Guidance for Claude Code (claude.ai/code) working in this repo.

## Project status

Open items are [GitHub issues](https://github.com/elpapimango/retroclawd/issues), one each (since 2026-12-18); the open issues are the backlog.
The `TODO.md` files (root and per family) were removed on 2026-12-26: where this file or a note points at one, look for the issue (`git log -p -- "*TODO.md"` has the old lists).

- **Close open items before adding features** (owner). A new idea becomes an issue.
- **Labels:** the machine family or `general`; `new emulator`, `debug`, `bug`, `enhancement`, `speed`, `blocked` (a fact or an oracle is missing),
  `parked` (on hold until the owner says go, with the reason in the issue). `arcade` is for arcade hardware only. There is no `backlog` label.
- **Type and parent:** every issue has a type (Feature, Bug or Task) and a parent: a specific one where it fits (#278 arcade boards, #183 debugging
  dumps), else the family's "all issues" issue (#289-#299). Link "blocked by" where one issue has to come first.
- **Status:** `In progress` as soon as work on an issue starts, `In review` when its pull request is open, back to `Backlog` if work stops with the
  issue still open. The status shows this, not a label.
- A pull request that closes an item says `Closes #N`.

One repository, one cargo workspace, two executables. Since 2026-11-22 there are no adapter libraries, no C ABI and no
git submodules: every machine is a normal crate linked into the program. Neither executable loads anything from disk
to find its machines.

| Executable | What it is |
|---|---|
| `rcd` | The player: every machine, no debugging code at all. |
| `rcdd` | The same program built with the `debug` feature: debuggers (`debug-ui`, `debug-gdb`, `debug-pipe`, `debug-log`; to drive a machine from a shell: `rcdd <machine> --headless --debugger debug-pipe`, then `rcdd ctl RUN 300`, `ctl REGS`, `ctl HELP`; `tools/pipe_check.sh` checks it on every machine), `--show-overlay`, `--symbols`, port and memory watch points, instruction history and the diagnostic reports, memory, register and chip dumps (`--dump-registers`, `--dump-list`, `--dump-memory SPACE@START:LEN`) and the register write log (`--log-writes`): `docs/debugging-dumps.md`. Source-level debugging: `--source-info FILE.rcdbg` (what `rcasm --debug-info` and `rcb build` write) shows the source line at the PC, sets breakpoints by `file:line` (debug-ui `POST /api/breakpoint/source`) and steps by line (`step-line` / `next-line`, `/api/step-line` / `/api/next-line`); `apps/retroclawd/src/debug_source.rs`. A program the system loads where it likes (Atari ST `.PRG`: `base text gemdos` plus an `anchor` in the `.rcdbg`) is found in memory while paused (`--source-base ADDR` names it instead). |

Since 2027-01-01 (issue 358) there is also `retroclawd_libretro`, every machine of `rcd` as one libretro core without debugging code
(`apps/retroclawd-libretro/README.md`; check it with `tools/libretro_check.py`). It uses `crates/host` only, so launch, key and pad logic belongs there.

Build all three with `tools/build_all.sh` (`--tools` adds the assemblers and test tools; `--features home|console|arcade|<family>`
selects machines; `--dev` is a debug-profile build). `rcdd` is built in `target/<profile>-debug/` and copied next to `rcd`, so
the two never rebuild each other. `cargo test --workspace --features debug` runs every unit test (the debug hooks have tests);
`cargo test -p retroclawd` checks the app without them. `cargo clippy --workspace --all-targets -- -D warnings` is clean, with and without `--features debug` (2026-12-11). Cargo features pick the machines: `home` (`sinclair`, `amstrad`,
`commodore`, `atari`, `sharp`), `console` (`sega`, `snk`, `nec`), `arcade` (`snk`); default `all-machines`. The single-kind programs are `rcda` (arcade: SNK), `rcdc` (console: Sega, SNK, NEC) and `rcdh` (home computers):
`tools/build_all.sh --variant a|c|h` (cargo features `variant-arcade|console|home`; a variant has machines of its kind only,
whatever other machine features are on, and `--no-default-features` only saves compiling the others). They have no debug build.

Layout (every directory is a workspace member crate or holds them):

| Path | Holds |
|---|---|
| `shared/` | `adapter-api` (the machine protocol types and the `MachineAdapter` trait; nothing foreign-function; `typed_keys` for keyboards that type national characters), `ay-3-8910`, `ym2413`, `ym2151`, `ym2203`, `opn-fm` (the FM part of the YM2203 and the YM2610), `nec765`, `wd1770`, `mc6850`, `pia-6520`, `build-info`, the `huc6280` core and `disc` (CD images: cue/bin, ISO, CHD; Mega-CD and PC Engine CD). The `machine` trait crate, the `z80`, `mos6502`, `m68k` cores and the file formats (`dsk`, `zx-tape`, `d64`, `chd`, the snapshot crates...) moved to retroclawd-core (crates.io `rc-*`, imported under the short names) |
| `machines/sinclair` | ZX80, ZX81, ZX Spectrum 48K/128K/+2/+2A/+3 with its interfaces (disk, Microdrive, Multiface, DivIDE/DivMMC, printer, speech: `machines/sinclair/CLAUDE.md`), snapshot formats `.z80/.sna/.szx/.sp/.p/.o`, Sinclair keyboard |
| `machines/amstrad` | CPC464/664/6128, CPC+ / GX4000, `.cpr` cartridges, SNA snapshots, i8255 |
| `machines/commodore` | PET (`pet`, `pet-adapter`); VIC-20/VIC-I; C64, C128, 1541/1570/1571/1581, VIC-II, SID, CIAs, VIA, WD1770, VDC, CBM disk formats |
| `machines/atari` | Atari ST/STF/STFM/Mega ST/STE (`atari-st`) and the 8-bit Atari 800/XL/XE/130XE (`atari-8bit`) |
| `machines/snk` | SNK Neo Geo (`neogeo`): `snk-neo-geo` is the home console (AES, since 2026-12-29: fact N60, manifest `neogeo-aes`), `snk-neo-geo-mvs` the arcade board (the one `rcda` has) |
| `machines/sega` | Sega Mega Drive / Genesis, Mega-CD, 32X, Master System and Game Gear (`sms`, `sms-adapter`; the chips `sms-vdp` and `sn76489` are in `shared/crates/chips` since 2026-12-31) |
| `machines/sharp` | Sharp X68000 and X68030 (`x68000`), its chips and floppy formats |
| `machines/msx`, `machines/coleco` | MSX1 (`msx1`, `konami-scc`; tapes are `rc-msx-cas`) and ColecoVision; both use the shared `sms-vdp` |
| `machines/nintendo` | NES, SNES, Game Boy and Game Boy Color (`gameboy`, on `rc-sm83`) |
| `machines/nec` | NEC PC Engine / TurboGrafx-16 (HuCards): `huc6270`, `huc6260`, `huc6280-psg`, `pce-card`, `pcengine`; the HuC6280 core is `shared/crates/core/huc6280` |
| `apps/retroclawd` | The application (`rcd`, `rcdd`): GUI, headless runs, the debuggers. `src/adapters.rs` links the machine adapters (and embeds their `firmware.toml`) by cargo feature |
| `apps/retroclawd` front ends | Two, picked by cargo feature; `frontend-wgpu` is the default since 2026-12-20 (`gui/wgpu_front/`: `winit` window, `wgpu` 29 on DX12 / Metal / Vulkan, `cpal` sound, `gilrs` pads; the bundled WGSL shaders are preprocessed for plain wgpu in `gfx.rs`; text for toast, REC mark and the debug overlay from `font8x8`; `--present-mode auto\|fifo\|mailbox\|immediate`; `--run` auto-typing in `gui/autorun.rs`; the `variant-*` programs use it too). `frontend-bevy` is the original Bevy GUI, now opt-in: `cargo build --release -p retroclawd --no-default-features --features all-machines,frontend-bevy` (with both features on, Bevy is the one that runs). The shared routing (`keys`, `hotkeys`, `pads`, `paste`, `prompt`, `toast`, `shader`, `bezel`, `layout`, `audio_core`, `overlay_state`, `autorun`) builds with either |
| `apps/retroclawd-libretro` | The libretro core (`retroclawd_libretro.dll` and `.info`) |
| `crates/host` | `retroclawd-host` (lib `host`, 2026-12-19): everything a player does that is not drawing a window or playing sound: `host::input` (`KeyCode` with W3C names, `MouseButton`, `ButtonInput`), the emulation thread (`emu_thread`), `adapter_bridge`, `adapters` (the machines, by the same cargo features as the app: the app's features forward to `host/<feature>`), firmware, RomM, media sets, file dialogs, scripted runs, video recording, `util`, `version`, and with the `debug` feature the debuggers. No Bevy, winit, wgpu or audio library. `apps/retroclawd` keeps `lib.rs` (command line, settings), `overrides` and `gui/` (Bevy); `lib.rs` re-imports the host modules so `crate::emu_thread` etc. still resolve, and `gui/bevy_input.rs` is the only place Bevy input becomes host input. Tests: `cargo test -p retroclawd-host --features all-machines,debug` |
| `crates/` | App-only crates: `app-config`, `game-config`, `file-loader`, `pok`, and `adapters/test-adapter` (a do-nothing machine for the app's own unit tests) |
| `rctools/` | `rc-suite` (`rc-scenarios`, the integration suites) and `scripts/` (reference-emulator capture scripts). The command-line tools (`rcasm`, `rcdis`, `rcdisk`, `rcchd`, `rctape`, `rcsnap`, `rcld`) are the separate project [retroclawd-tools](https://github.com/elpapimango/retroclawd-tools); the CPU cores and file formats are [retroclawd-core](https://github.com/elpapimango/retroclawd-core). Both come from crates.io (`rc-*`) |
| `tools/` | Scripts: `build_all.sh`, `smoke_test.sh`, `check_all.sh`, `fetch_*.sh` |

A machine's crate set is `crates/machines/<machine>` (the emulation), `crates/chips/*`, `crates/formats/*` and
`crates/adapters/<machine>-adapter`: the last is the glue that answers the host's typed requests (`MachineAdapter`,
registered in `apps/retroclawd/src/adapters.rs`). The per-adapter `CLAUDE.md` files hold the detailed notes; the
pre-split status narrative is in `docs/project-status-before-split.md`.

**Firmware list (2026-12-01):** `docs/firmware-registry.toml` (generated, hashes only) and `docs/firmware.md` list every firmware file the machines
accept with MD5/SHA-1/SHA-256/CRC32, region, role (preferred, alternate, part), `tested` or `accepted`, and the RetroBIOS path where that
collection holds the file; `rctools/scripts/firmware_registry.py` builds both from the `firmware.toml` files, the `roms/` folders, the
firmware cache and RetroBIOS' `database.json`. `rcd firmware list|check` (`apps/retroclawd/src/firmware_list.rs`) embeds it. A unit test fails
when a `firmware.toml` hash is missing from the list: rerun the script after changing a manifest.

The scripts `tools/check_all.sh` (build, unit tests, smoke test, every scenario manifest, the rc-suite cases; `--acid`
adds the CPC acid suite) and `tools/smoke_test.sh` (boots every machine headless and compares the boot screens) run
against `rcd`; the scenario manifests and the rc-suite run against `rcdd` (they use trace and diagnostic options only
the debug build has: `RETROCLAWD_BIN=target/release/rcdd`).

Everything below that mentions "family" libraries, `RETROCLAWD_MACHINE_PLUGIN_DIRS`, `--debugger machine=`, submodules, pins
(`tools/bump_pin.sh`) or the separate `retroclawd-*` repositories describes the state before the merge: the machines are
now linked in, and those repositories are archived (history is kept in this one).

**Common execution policy:** `adapter_api::ExecutionMode` declares and parses the
ordinary `execution_mode` Option (`--execution-mode fast|accurate`). An adapter
must wire it to real fidelity differences before declaring it. C64/C128 map
accurate (default since 2026-12-26, PAL and NTSC) to the cycle engine and fast to the line engine;
media traps and true-drive remain independent. Both the common Option and the
legacy `vic_accuracy` Option omit a wire default so absence cannot override an
explicit selection through the other key. Contradictory selections are errors;
configuration precedence applies per key, not across aliases. Existing state
engine metadata preserves deterministic restoration. No ABI change is involved.

**VIC-20:** `vic20_adapter`: PAL and NTSC, fast and accurate, programs, tapes (played and recorded: `tape_record`), a 1541
(`--true-drive`), RAM, bank and flash cartridges (`cartridge_type`, `.crt` too), paddles and light pen (`mouse`), user port RS-232 (`serial`)
and a printer. Manifest `machines/commodore/vic20.manifest.toml` (goldens VICE 3.9); details, proof and limits:
`machines/commodore/docs/vic20-gaps.md` and `machines/commodore/CLAUDE.md`.

**C16/Plus4 media prerequisite:** `c64-tape::ted` in the Commodore Family owns
the TAP-v2 parser/writer used by `rctape`; there is no duplicate tools parser.
It keeps exact half-waves in slow TED timer clocks and rejects unsupported or
malformed headers, inconsistent sizes and oversized payloads. No C16/Plus4
Machine, Host media route or hardware cassette playback is implemented yet.

**Headless video (2026-12-11):** `rcd <machine> --headless --frames N --video-out FILE` (`.apng`, `.avi` with sound, `.mp4` through `ffmpeg`; `--video-from`, `--video-frames`, `--video-scale`): `apps/retroclawd/src/video_out.rs`. In the window the `record` hotkey (Shift+Print Screen) starts and stops an AVI of what is shown plus its sound in `videos/<machine>-<time>.avi` (`EmuCommand::ToggleRecording`; paused and fast-forward ticks are not recorded; a file is closed on quit; `--record-format mp4` records an MP4 instead, encoded by `ffmpeg` in the background when the recording stops; a "REC" mark, `gui/rec_mark.rs`, shows while it runs and is not in the file); the writer streams to disk, so its length need not be known.

## Keymaps and typed characters (2026-10-30)

`assets/keymaps/{uk,us,es,de,fr,sv,no,da}.toml` and `us-c64.toml` ship inside the program (`apps/retroclawd/src/builtin_keymaps.rs`, selected by
name with `--keymap de` or `[input] keymap`; a file of that name next to the config wins). Each selects the symbolic layout; a keymap may name a `country`
(`se` in `sv`, `de`, `es`, `fr`, `no`), which starts an Atari ST with that country's EmuTOS (`--country` and `[machines.<id>] country` beat it, `--rom`
is never replaced, NTSC keeps the region's image). The ST has no bindings in these files: after it is created it answers `GetKeyNames` with the
characters its ROM's key tables type (`atari-st-adapter`: `keytables.rs`, `virtualkeys.rs`), and the host uses those for typing. The symbolic layout turns the *typed character* into the machine key
whatever Shift/AltGr or physical key produced it, so the AltGr layer and the ISO key left of Z work wherever the adapter declares the character
(`KC_NUBS` binds that key by name); `ß Æ Œ` type two letters one frame apart (`Held::follow` in `gui/keys.rs`). The ZX Spectrum adapter types
`\ | { } ~ [ ]` and `(c)` as the ROM's extended-mode sequence in machine time (`extended.rs`, other key events wait behind it in order); the CPC
types `~` as Control+2. A `.prg` goes to the adapter as a ready-made program only on a 68000 machine (`program_goes_to_adapter`): the VIC-20 also
declares `Program` but wants the host to read the load address, and used to fail with "requires exactly one unsigned org Option". The VIC-20 has `--run` since 2026-12-11 (`vic20-adapter`: the program is loaded again at the prompt, a BASIC program is linked, the host types `RUN`; checked headless with a `POKE 36879` program: `--run --type 'RUN\n'`).

**National machines (2026-12-31, issue 340):** the C128 (`--country`), the Amigas (`--system-keymap`: the one Workbench loads) and the Spanish Spectrum 128
type national characters too; what works and what lacks ROMs: `docs/keymaps-national.md`.

**In `rcdd` since 2026-12-31:** hide and show the layers of the picture (hotkey `layers`, pipe `LAYERS`, `/api/layers`, `--at N:layers=`), and read and access
watchpoints on every machine (GDB `Z3`/`Z4`, pipe `WATCH addr [len] [r|w|rw]`): `docs/debugging-dumps.md`.

## Scenario manifests (2026-10-18)

Every machine has a `machines/<family>/<id>.manifest.toml` (zx81, zx-spectrum, zx-spectrum-128, zx-spectrum-2a3, cpc464/664/6128, c64,
c128) holding the playbook's standard scenarios as data, run by `rc-scenarios` (`rctools/`) against the **release** `rcdd`. References: ZEsarUX 13.0 and VICE 3.10 (the CPC Plus and GX4000 have none). Build the test media first
(`machines/<family>/scenarios/build.sh`, output in the git-ignored `software/scenarios/`), then:

```
RETROCLAWD_BIN=target/release/rcdd RC_ROMS=machines RC_GOLDENS=<folder with the goldens> rc-scenarios run machines/sinclair/zx81.manifest.toml
```

Goldens are never committed (a folder of your own, or RomM by hash); `rctools/scripts/capture_*.py` regenerate them. Known gaps
(`status = "known-gap"`, evidence under `machines/<family>/docs/`): none open. Closed 2026-10-19: the CPC diagnostics' CRTC/FDC lines
(compared with Caprice32 instead of ZEsarUX, whose FDC detection fails there; `rctools/scripts/capture_caprice_screen.py`), the C64's
fast loader now returns through the KERNAL's own SEARCHING/LOADING routines, and the C64 dead test's clock (the CIA TOD clock honours CRA
`TODIN`, so a PAL machine left at 60 Hz runs at 5/6 speed, as VICE and the hardware do). The S6 frame-length gaps were closed 2026-10-19: each machine reports its exact
frame through `Machine::frame_rate` / `MachineMetadata::frame_rate` (ZX81 312 x 207 T-states, its line corrected from 208 to 207; CPC
79872; C64/C128 one raster frame, 19656 PAL), and the host paces and budgets by it. A machine whose frame changes as it runs answers `MachineCommand::GetFrameRate` (asked once a frame by `adapter_bridge`; the PC Engine's frame ends just before its vertical blank, every 262 or 263 lines, as the reference's does, 2026-11-29); one that does not answer keeps the metadata's. A machine can also say in which instruction one of its frames ended (`MachineAdapter::step_frame`, `FnAdapter::step_frame`; `None` for the others): the host's frame then ends there, the clock budget doubled as a safety limit (the PC Engine does, fact M15). Details and the compare options are in `rctools/CLAUDE.md`.

## SNK Neo Geo (2026-10-31, updated 2026-11-27)

`machines/snk` builds the `neogeo` machine (linked in like every machine). Reference: FinalBurn Neo
v1.0.0.03 GIT2b0c1c0 through its libretro core (`RetroArch-Win64/cores/fbneo_libretro.dll`, the BIOS in the system folder), read as a black
box; the facts are rows of `machines/snk/docs/hardware-facts.md` (N1-N56 and the YM2610's Y1-Y12, the Neo Geo wiki found by search plus what the reference shows).
Run: `retroclawd neogeo --firmware auto --rom romm:7017` (`--rom` is a text option, a path or `romm:<id>`: the games are RomM platform 79 and a
`.zip` that holds no disc image is handed on whole by `media_set.rs`; the system set `neogeo.zip` is the file option `rom_bios`, RomM firmware 259, found
by `--firmware auto` or given as `--rom-bios neogeo.zip#*`, where `#*` is the file loader's selector for the whole archive). The real BIOS runs its self test (calendar
check, Z80 handshake), draws the NEO-GEO logo and starts the cartridge: Cyber-Lip's title and attract mode match FinalBurn Neo (S1), Fatal Fury
and Aero Fighters 2 show their screens. Sprites are shrunk with the system ROM's table and the YM2610 (`machines/snk/crates/chips/ym2610`: timers, SSG, FM, ADPCM-A and B) plays
the BIOS jingle and the games' music (FM with detune, the LFO and the exact OPN envelope generator with SSG-EG, facts Y12-Y13). Also in: the timer
interrupt (N41), the watchdog reset (N51), program banking (N47), Fatal Fury 2's protection chip (N45), NEO-CMC and the scrambled boards (N49, N53), the undecoded `$360000-$37FFFF` reading
the open bus (N55), save states (RCST schema 6, `crates/machines/neogeo/src/state.rs`), the backup RAM file (option `backup_ram`, `none`
to keep it in memory) and the memory card (options `memory_card FILE`, `memory_card_protect`; N56). YM2610 channel 3 special mode and CSM (Y14, 2026-11-29). The raster interrupt lines agree with MAME 0.289 (a second reference since 2026-11-30, `scenarios/probes/run_probe.py --mame`;
FinalBurn Neo's two extra blank-reload interrupts are its own, `machines/snk/docs/neogeo-gaps.md`). The calendar chip keeps time from the option `rtc_time` (fact N59).
Manifest `machines/snk/neogeo.manifest.toml`: 5 pass, no gap. Every official cartridge board is in since 2026-12-31 and the whole library was
compared with FinalBurn Neo (`machines/snk/scenarios/sweep.py`, `docs/neogeo-gaps.md`).

## Atari 8-bit support

`machines/atari` also builds `atari_8bit_adapter`, exposing
`atari-800`/`atari-800xl`/`atari-65xe`/`atari-130xe`.
`rom_os` is 10240 bytes on 800 or 16384 on XL/XE; optional `rom_basic` is
8192 bytes. All profiles have PAL/NTSC and
fast/accurate execution. Shared NMOS 6502 and `pia-6520` are reused; ANTIC,
GTIA and POKEY live in the Atari Family. No Host machine-specific code or ABI
change is needed. Explicit Altirra replacements boot and execute BASIC;
original Atari firmware is compared too since 2026-12-29 (`machines/atari/scenarios/original_os.py`: 78 cases equal the Atari800 core).

Per-profile manifests cover reference boot, raw/XEX/ATR/XFD/CAR execution,
tone pitch, State and raster timing. Native OS tests also prove D2 writes
and CAS load/execution through CIO. The sector peripherals use actual
PIA/POKEY pins. State v5 preserves profile/MMU/Media/control phases and reads
v1-v4 only on 800; preserve original files for rollback.
Accurate Acid800 reaches 56/1/1 on 800 (XL-only banking fails) and 57/0/1
on XL/XE. Since 2026-11-30 typed input (S2) and a cassette boot (S3-cas) are compared with the Atari800 libretro core
(`rctools/scripts/capture_atari8bit_libretro.py`; the standalone 7.2.1 takes no printable keys) and S7 is judged by Acid800's own
verdict lines (`machines/atari/scenarios/acid800_verdict.py`; the reference fails 31 tests itself); S4 is compared with the core by pitch and duty cycle
(its level is its own output scale). Manifests 58/0/2 each, the gaps being fast mode's S7 (instruction batching). Every other golden is reproducible with
`rctools/scripts/capture_atari8bit_goldens.py` (2026-10-30); general games are not proven.
Read the Family intakes and
`machines/atari/docs/atari800-gaps.md` before extending it. C16/Plus4 stay parked.

## Atari 5200, 2600, 7800 and Lynx (2026-12-25)

Machine ids `atari-5200` (a profile of the 8-bit adapter), `atari-2600`, `atari-7800`, `atari-lynx` (`atari-console-adapter`).
Crates: `chips/{tia,riot-6532,maria,mikey,suzy,cpu-65sc02}`, `machines/atari-{2600,7800,lynx}`. The Lynx needs its boot ROM
(`rom_bios`, `--firmware auto`). Manifests `machines/atari/atari-{5200,2600,7800,lynx}.manifest.toml` (media and goldens: `machines/atari/scenarios/consoles/prepare.py`),
sound against the reference cores with `sound.py` there (2026-12-29). Decisions and open differences: `docs/decisions/atari-consoles.md`.

## Atari ST (slice 1, 2026-10-20)
## Atari ST (Phase 1 done: slices 1-6, 2026-10-21)

Design `docs/superpowers/specs/2026-10-19-atari-st-design.md`, plans `docs/superpowers/plans/2026-10-19-atari-st-slice1.md`
`docs/superpowers/plans/2026-10-20-atari-st-slice2.md`, `docs/superpowers/plans/2026-10-21-atari-st-slices3-5.md` and
`docs/superpowers/plans/2026-10-21-atari-st-slice6.md`. Every hardware fact used is listed with its source in
`machines/atari/docs/hardware-facts.md` (`[D]` datasheet, `[H]` documentation, `[O]` observed in Hatari, `[H?]`
unresolved); an I/O address without a fact stops the machine instead of returning an invented value.
The 68000 is `rc-m68k`'s bus-cycle-exact engine `m68k::m68000` (retroclawd-core; the crate `mc68000` until 2026-12-08) (SingleStepTests 68000/v1: 996 322 of 1 000 060 cases exact, the rest an ASR carry
disagreement with the PRM and two bad upstream cases, an explicit list in `tests/singlestep.rs` with its sources in
`tests/singlestep-expected.md`; `scripts/fetch_singlesteptests.sh` fetches the suite, never committed).
`atari-st` maps the 192 KB TOS at `$FC0000` (mirrored at `$0-$7`), RAM through the memory controller (`$FF8001`, DRAM
row/column aliasing so TOS sizes every `--ram` like Hatari), the Shifter (`st-shifter`: video base, sync mode, palette,
resolution, a frame-based 640x400 picture), the MC68901 MFP (`mc68901`: GPIP, interrupt controller, timers; USART
registers only), HBL/VBL/MFP interrupts (levels 2/4/6) and the MFP's 2.4576 MHz clock as an exact ratio of the CPU
clock. Slices 3-5 (2026-10-21) added the YM2149 (the shared `ay-3-8910`'s YM variant: sound, port A drive select), the
keyboard and MIDI ACIAs (shared `mc6850`), the IKBD (`ikbd`: keys by the host's key names, mouse, `Joy1*`/`Joy2*`,
clock), and floppies: the DMA chip, the shared `wd1770` as a WD1772, two drives (`--drives`), `.st` images (`st-floppy`;
the host routes `.st` to the disk slot); writing to a disk stops the machine until Phase 2. Every I/O device is now
emulated. EmuTOS 1.4 boots to its desktop, boots an executable floppy, and sees keys; over 1500 frames its I/O
accesses agree with Hatari 2.6.1's (`--io-trace-file`, Hatari's `--trace io_all` format; `capture_hatari_trace.py
--kind io`, `--disk-a`, `--trace-extra`) under the comparison rules in `machines/atari/crates/machines/atari-st/tests/
common/mod.rs`. A stop has a bounded report (`--diag-file`, `--trace-file`). `--monitor mono` is refused until the
mono frame's line count is sourced.
Firmware: `--firmware auto` now also downloads from a `firmware.toml` `url` (zip SHA-1 `archive_sha1`, file `entry`,
both hashes checked) and caches it under `<cache>/firmware/<sha1>.bin`; lookup order cache, RomM, URL; `when = { region =
... }` matches `--region`. Reference emulator: Hatari 2.6.1 (black box; `rctools/scripts/capture_hatari_trace.py`).
Slice 6 (the Phase 1 exit): `machines/atari/atari-st.manifest.toml` (S1 desktop against Hatari's picture by
similarity, `rctools/scripts/capture_hatari_screen.py`; S2/S2J/S2M/S3 keys, joystick, mouse and a floppy made
by `rcdisk` (`.st`, FAT12, `rcdisk boot`) as exact goldens made by retroclawd, since headless Hatari takes no input;
S4 YM2149 tone; S6 frame length), media from `machines/atari/scenarios/build.sh`. `--at mouse_move=DX,DY` (split into
steps of at most 127) and `--at mouse_down|mouse_up=left|right|middle` drive the mouse in batch runs (`scripted.rs`).
`rc-scenarios` reports a scenario as `SKIP` when `--firmware auto` finds no EmuTOS (no cache, RomM or network).

**Phase 2 (2026-10-22, slices 7-12; plan `docs/superpowers/plans/2026-10-22-atari-st-phase2.md`, spec Status 2026-10-22).**
Floppies can be written (WD1772 write sector / write track decode into the image; `.msa` images; `write_protect`; dirty
export and `--disk-save` through the adapter), the machine has save states (`RCST` envelope: id, schema, TOS and accuracy
checks, CRC, 64 MiB cap, bincode payload; clean disks stay the user's file), the MFP USART (timer D) with RS-232 peers,
MIDI and Centronics ports (options `serial_out/in/loopback`, `midi_*`, `centronics_out`, `overwrite_outputs`: a sink never
replaces a file unasked), the full IKBD command set, a read-only cartridge at `$FA0000` (`--cartridge x.stc`, a write is a
bus error), a raster palette by line and a log of sync/resolution writes, and ACSI hard disks (`--acsi0 ... --acsi7` raw
images, AHDI/FAT16 made by `rcdisk hd`, EmuTOS shows drive C). A `.prg` given to `--program` goes to the adapter as
`MediaKind::Program` when the machine declares it (`program_goes_to_adapter`): the adapter builds a 720K floppy holding
`AUTO\NAME.PRG` (`st_floppy::boot`) and EmuTOS runs it. `rctools` gained the 68000 toolchain: `rcasm --cpu 68000`
(`-f gemdos` for a relocatable `.PRG`), `rcdis --cpu 68000`, `rcld` with `machine = "atari-st"`, `rc_common::prg` (the GEMDOS
executable format) and `rcdisk hd`. The manifest now has S3W, S5, S8P, S9S, S10 and S11 as well. Scenario media build: `machines/atari/scenarios/build.sh`.
**Phase 3 (2026-10-23, slices 13-17; plan `docs/superpowers/plans/2026-10-22-atari-st-phase3.md`, spec Status 2026-10-23).**
`--execution-mode accurate` follows every bus cycle: the 68000 (`m68k::m68000`, bus transactions now equal SingleStepTests', 996 322 of
1 000 060 cases, interrupt timing pinned to UM Table 8-14) takes 4-clock aligned cycles with wait states, devices are brought up
to date at the cycle of the access (`events.rs`, `waits.rs`), the Shifter keeps the clock of every palette/resolution/sync write
(`fetch.rs`: picture window and left/right/top/bottom borders; `render_exact`, `render_overscan`: the `borders = on` option's
832 x 552 canvas) and the mono monitor works (`--monitor mono`: 501 lines of 224 clocks). Every timing fact was observed with
a probe, a 68000 program in `machines/atari/timing/` that runs in Hatari 2.6.1 (a black box, memory dumped with the debugger's
`savebin` by `rctools/scripts/capture_hatari_mem.py`) and here; `machines/atari/docs/timing-oracle.md`,
`timing/README.md`, `docs/hardware-facts.md` "Timing (Phase 3)". The probes found a real defect (the FDC was not ticked until it
set Busy, so completion came at frame boundaries and EmuTOS lost a revolution per sector: boot 137 frames slower than Hatari;
fixed in the shared `wd1770`), the floppy rotation facts (6267-byte revolution, 116-byte index pulse, 614-byte sector pitch,
exact six-revolution spin-up), the IKBD answer delays and the register access costs. Fourteen probes stay `known-gap` in the
manifest with the measured difference (interrupt placement jitter, Hatari's lost lines, its instant USART and unchanged ACSI DMA
address); the exit table is in the spec. `accurate` runs the idle desktop at 12.8x real time and `fast` at 13.8x
(`docs/benchmarks.md`); both modes boot the three RomM games to the same frames. Pins: crates `cdc4417`.
Unfinished and unsourced items are the `[H?]` rows of `machines/atari/docs/hardware-facts.md` and TODO.md "Atari ST: Phase 2 done, Phase 3 next".

**Phase 4 (2026-10-23, slices 18-20; plan `docs/superpowers/plans/2026-10-23-atari-st-phase4.md`, spec Status 2026-10-23).** Two more machine ids in the Atari family, `atari-mega-st` (192K ROM at `$FC0000`, the Blitter, the RP5C15 clock at `$FFFC20`, options `rtc_time`/`rtc_mode`) and `atari-ste` (256K ROM at `$E00000`, the STE Shifter with 4096 colours, scroll, line offset and writable counter, DMA sound with the LMC1992 volume control and stereo output, enhanced joystick ports with `Joy1Pad*`/`Joy2Pad*` keys, the Blitter); `--firmware auto` finds EmuTOS 256K for the STE. The Blitter (`crates/chips/blitter`) is checked word for word against Hatari's P33 and P37-P40 dumps, shares the bus (HOG stalls the CPU, else turns of 64 bus cycles each since 2026-11-30, below) and raises GPIP 3's edge. The option `watch` (`$1000-$10FF:w,$400`) stops the machine at the first data access with a report; the host has `--acsi-save N=FILE` (at exit), `--at FRAME:save_acsi=N:FILE` and the unbound hotkey `save_hd` (ACSI 0), which write a copy mid-run and count its changes as saved. Manifests `machines/atari/atari-ste.manifest.toml` and `atari-mega-st.manifest.toml` (S16 and P31/P33/P37-P40 exact; P29/P30/P32/P34/P41 `known-gap` with their reasons). The fuzz targets ran 60 s each with no finding. Left open: see TODO.md "Atari ST: Phase 4".

**Known gaps closed (2026-11-30, PR #21).** 14 of the 20 known-gap probes are closed: Genesis P30B; ST P02 P04 P06 P09 P14 P17 P18 P19 P20 P21 P22; STE P30; Mega ST P32. Rules added: the E clock runs freely from power-on (`waits.rs` `E_OFFSET`), the handler's first instruction runs before another interrupt is taken (`StBus::interrupt_level`), a colour line's length (508/512) is set by the sync mode at its start, the 60 Hz fetch starts at 56 and ends at 370, the right-border window is 370-380, keyboard answer delays depend on the command (`ikbd::ReplyDelays`), the floppy turns in CPU clocks from the motor start, and the Blitter and CPU take turns of 64 bus cycles each ([D] BLiTTER manual, 15 June 1987; a hogging blit leaves the CPU one bus cycle between bursts of a frame). Hatari 2.6.1 varies from run to run (E-clock phase, the index angle at drive selection), so probes whose dump varies are judged by `compare = { mode = "envelope" }` against the range of 30 runs (`machines/atari/scenarios/envelope_goldens.py`). Manifests after PR #21: `atari-st` 45 passed / 3 known gaps, `atari-ste` 12 / 3, `atari-mega-st` 1 / 0, `genesis` 31 / 0.

**More gaps closed (2026-11-30, branch `close-last-gaps`).** P10, P12, P16 (ST) and P41 (STE). Hatari's `cpu_video_cycles` trace of the EmuTOS boot, compared instruction by instruction, showed that only RAM cycles wait for the 4-clock slot (ROM and I/O do not), a bus error takes 8 clocks more, and the GLUE comes out of reset at 60 Hz; with a drive selection restarting the floppy index (26 592 clocks into the hole) and a Read Sector ending 1024 clocks after its CRC (probe P51, `wd1770::set_read_sector_end_delay`), our boot follows Hatari's to within 60 clocks over 35 frames and every probe starts where Hatari's does. Also: DMA status bits 3-7 are the chip's last data byte, only a line begun at 60 Hz starts its fetch early, a frame that missed its picture still moves the counter within its lines, the STE DMA sound keeps its FIFO across a stop, the interrupt acknowledge counts as a CPU bus cycle for the Blitter. Manifests: `atari-st` 47 / 0, `atari-ste` 13 / 2, `atari-mega-st` 1 / 0. **Still open (2, STE):** P29 (1 of 1409 numbers; the floppy index restart angle, 24 036, also sets each probe's start against the scan lines) and P34 (11 of 525, a 0.6-loop-a-frame bias with the Blitter sharing the bus); details in TODO.md "Atari ST" and the manifest rows. A second reference, ASE 1.15 (`rctools/scripts/capture_ase_mem.py`, Windows, via its snapshots), is deterministic but far from Hatari on most timing probes: evidence only (`machines/atari/docs/timing-oracle.md`).

## Sega Mega Drive / Genesis (2026-10-24)

`machines/sega` (`elpapimango/retroclawd-sega`, public) builds `sega_adapter` with one machine id, `sega-genesis` (`genesis` until 2026-12-11; the old ids `genesis` and `segacd` still work as arguments and in settings files: `app_config::RENAMED_MACHINES`)
(NTSC/PAL/Japan from the ROM header, `--console-region` overrides). Design `docs/superpowers/specs/2026-10-24-sega-genesis-design.md`,
plan `docs/superpowers/plans/2026-10-24-sega-genesis.md`; every hardware fact is a row of `machines/sega/docs/hardware-facts.md`
(`[D]/[H]/[O]/[H?]`, sources in `docs/sources.md`). Two CPUs: the 68000 (`m68k::m68000`, `step()` returns master clocks, 53.69 MHz NTSC /
53.20 MHz PAL) and the Z80 (`z80`, run lazily to the 68000's clock by `Bus::catch_up`, always before the VDP is advanced); the profile
lists both (`cpus = main, z80`) and the debugger follows either through `OnCpu`. Chips in the family: `vdp` (planes, scroll, window,
sprites, shadow/highlight, FIFO, DMA with per-line rates, HV counter, HINT/VINT), `ym2612` (a Rust re-implementation of the
die-level pipeline, cycle-identical to the Nuked OPN2 reference harness on 80 random register scripts, both chip variants),
`sn76489`; format `md-cart` (headers, `.smd`, SRAM info). Cartridge: power-of-two mirroring (Sonic & Knuckles leaves its upper 2 MB
open), SSF2 mapper (> 4 MB or header `SEGA SSF`), battery SRAM (`sram_file`, saved when the guest locks it and on drop), TMSS boot ROM
(`--tmss auto|off|on`, `--rom-tmss`). Timing: bus refresh (2 of every 130 CPU cycles), Z80 access to the 68000's bus (3 Z80 clocks
wait, 10 CPU cycles lost by the 68000, waits for DMA), VDP DMA holds the 68000. Save states are `RCST` v2 (ROM CRC, region, chip,
full validation, fuzzed by `RC_SWEEP`). Interlace modes 1 and 2 (single field), serial EEPROM boards (EA, Sega, Acclaim) and the Sonic & Knuckles lock-on (`--lock-on`)
are done, and since 2026-10-29 so are Codemasters J-Cart pads, cheat codes (option `cheats`: Game Genie `XXXX-YYYY`, `AAAAAA:DDDD`; no lock-on cartridge ROM), weave interlace (`interlace_output=weave`), the Sega Mouse, 4-Way Play and Menacer (options `port1`/`port2`), the Sonic 2 lock-on chip mechanism (`lock_on_chip`, untested against a real dump), `--execution-mode fast|accurate` (fast drops refresh, Z80 cost and FIFO stalls; `docs/benchmarks.md`) and mid-line palette/backdrop changes (fact V34). The Game Genie and Action Replay also run as cartridges with their own programs (`--cheat-cart FILE`, 2026-12-30). Oracles for comparison are the libretro cores in a RetroArch install
(`rctools/scripts/libretro_run.py`; Genesis Plus GX is the main reference); `machines/sega/scenarios/` has the probes
(`probe.py`), the frame comparison against Genesis Plus GX (`compare_frames.py`, `batch_compare.py`) and `sweep.py` (every game of
`software/roms/` for N frames). Manifest: `machines/sega/genesis.manifest.toml` (`rc-scenarios`).

**Sega CD (2026-10-29, slices 1-2 of 9; spec `docs/superpowers/specs/2026-10-29-sega-cd-design.md`, plans `docs/superpowers/plans/2026-10-29-sega-cd.md` and `...-slice2.md`)**: machine id `segacd` in the same adapter, a Genesis with an `Expansion` (family-internal hook on the cartridge port, `genesis::Expansion`) that owns the Mega-CD: `crates/machines/segacd` (second `m68k::m68000` as the sub-CPU at 12.5 MHz from the master clock by an exact integer ratio, 512 KB program RAM with bank window and write protect, 256 KB word RAM in 2M mode with DMNA/RET hand-over, 8 KB backup RAM, the BIOS at `$000000` and the mode-1 windows `$400000/$420000/$600000`), `crates/chips/mcd-gate-array` (both register sets, mailboxes, stopwatch, timer, interrupt levels; forced-reset sequence), `crates/formats/disc` (cue/BIN/ISO reader, sector reads, TOC, test-disc builder; since 2026-11-28 in `shared/crates/formats/disc`, used by the PC Engine CD too). Facts C1-C16 and D1-D3 in `machines/sega/docs/hardware-facts.md` come from the scanned Mega-CD Hardware Manual (`MCD-HW`; Sega Retro's article pages need a browser, its image host does not). Options: `rom_bios` (131072 bytes, `--firmware auto` by console region through `firmware.toml`) and `disc` (a path to a `.cue`/`.iso`, opened at start-up; the drive is not emulated yet). The debugger has a third CPU `sub`. Slice 3a (2026-10-29, same day): the CD drive port (`mcd-gate-array/src/cdd.rs`: ten-nibble status and command packets, checksum, HOCK, a level 4 interrupt every 1/75 s, power-on all-zero packet then no-disc answers), the CD controller's register file (`cdc.rs`, LC8951 tables, no decoder yet) and the PCM chip's registers and wave RAM (`crates/chips/rf5c164`, nothing played) are in; the real US BIOS now runs its whole start-up through the drive handshake and stops at the graphics unit's registers (sub write `$FF8058`, slice 7), with a black picture (Genesis Plus GX shows the logo and PRESS THE START BUTTON at frame 3000). The graphics ASIC (`crates/chips/mcd-asic`: stamp map, trace vector, image buffer, font converter, priority modes; facts G1-G9; rotation sense unverified) is in ahead of its slice, and with the one-cycle-late VDP DMA from word RAM (fact C17) the real US BIOS draws its Sega CD screen (earth, logo, PRESS THE START BUTTON) like Genesis Plus GX (mean difference 0.5 per channel at frame 3000). Slice 3b (partly, 2026-10-29): the CD controller decodes blocks into its 16 KB buffer (headers, pointers, STAT3 clearing the decoder interrupt, level 5), transfers go to the host port or by DMA to program RAM, word RAM and the PCM chip (`mcd-gate-array/src/cdc.rs`), and `crates/machines/segacd/src/drive.rs` is a disc-backed drive (`--disc x.cue`, facts E11-E15: table of contents reports, seek, read, one block per 1/75 s, `Drive` trait in `cdd.rs`). **Disc boot works (2026-10-29, later):** the real BIOS now boots the Dragon's Lair disc to its title screen. What it needed besides the drive model: a head in the lead-in reports the first (data) track and RS8 bit 2, seeks last 12 periods, the controller sees the headers of the lead-in sectors the BIOS seeks into, the data/music bit 8 of `$FF8036`, a write to either byte address of the flag word sets that CPU's flags (facts C9, E15), the 1M/1M word RAM mode with its swap protocol and the cell image (`$220000`) and dot image (`$080000`) views (C8, C18, C19; the BIOS boots in 1M mode). Debug aids: `crates/machines/segacd/tests/bios.rs` (ignored; `RC_BIOS`, `RC_DISC`, `RC_CDDLOG=short`, `RC_IOLOG`/`RC_IOFILTER`/`RC_SUBWATCH`, `RC_MAINIO`, `RC_RAMWATCH`, `RC_DUMP_RAM`, `RC_TRACE`, `RC_LIST`/`RC_SUBLIST`), and `libretro_run.py` with Genesis Plus GX and `--ram-at` to compare the BIOS's RAM variables over time (RAM dumps are byte-swapped in pairs). Later the same day: sub-CPU addresses repeat every 1 MB and main word RAM every 256 KB (facts C20, C21), which let Silpheed reach its Sega logo and Shining Force CD and Lunar reach the BIOS prompt about unformatted backup RAM; the 8 KB backup RAM now persists in a file (option `backup_ram`, default `saves/segacd-backup.brm`, read at start, written at exit when changed). **Audio and backup RAM (2026-10-29, later):** the RF5C164 plays (`rf5c164`: 384 source clocks a sample, 5.11 address step, `$FF` loop byte, envelope and pan, facts P4-P6), the drive plays audio tracks (command 3 on an audio track, 588 stereo frames a period, fact E17) and `segacd/src/audio.rs` adds both to the Genesis output through the `Expansion::mix_audio` hook (C22); CD audio matches Genesis Plus GX (RMS 4469 against 4471 on a synthetic tone disc through the BIOS CD player). Lunar and Shining Force CD ask to format the backup RAM, then run (C23); the file is the `backup_ram` option. **Disc routing (2026-10-30):** a text machine option whose value is `romm:<id>` or a `.zip` (the `disc` option) is unpacked whole into `<cache>/unpacked/` by `apps/retroclawd/src/media_set.rs` (zip-slip safe, once per archive version, a marker file makes an interrupted unpacking redo, sets unused for 7 days are pruned) and replaced by the `.cue` (else `.gdi/.iso/.chd/.toc`) inside; a lone file from RomM passes through. Checked by booting Dragon's Lair from a zip. **CHD and save states (2026-10-30):** `--disc x.chd` works (CHD v5, `machines/sega/crates/formats/chd`, verified against the SHA-1 in the header of a 266 MB real file; GD-ROM and parent files are refused in words; a pregap type starting with `V` is stored in the track's frames, any other is silence, found against chdman 2026-10-30). That crate is a general CHD library now (all nine hunk codecs both ways, parents, a writer, in-place metadata edits) and `rcchd` in `rctools` is `chdman`'s work on top of it: createcd (cue/bin, iso, gdi) / createhd / createdvd / createraw, the extracts, copy, addmeta/delmeta/dumpmeta, checked against chdman 0.289 (its files read here, ours pass its verify with the same SHA-1s, uncompressed files byte-identical), and the Mega-CD has save states (`Expansion::save_state`, RCST schema 3: sub-CPU, RAM, gate array, CDC/CDD, PCM, graphics unit, drive position; BIOS and disc identity are checked; real BIOS plus Dragon's Lair, Silpheed and Lunar resume bit-exactly). `machines/sega/segacd.manifest.toml` (S1, S3 on three discs, S5, S4 and S6 against Genesis Plus GX: 11 pass, no gap). Final Fight CD (black screen) was a dropped CD controller transfer to word RAM in 1M mode (fact E18, fixed 2026-10-30; found by tracing a private build of Genesis Plus GX, see `machines/sega/CLAUDE.md` "Final Fight CD, solved"). A boot sweep of ten discs (2026-10-30) found Snatcher and Eternal Champions black too: two more bugs, the word RAM mode switch losing its contents (fact E19) and the table of contents report's track digit (fact E20), both fixed the same day; Earthworm Jim stopped on a read of `$FF800A` (the CDC DMA address reads back, fact E21, fixed the same day); all ten discs now boot. **Probe discs (2026-12-01, `machines/sega/scenarios/mcd/`, `run_mcd_probe.py`):** our own main and sub programs booted by the real BIOS run here, in Genesis Plus GX and in PicoDrive (the donor disc's header and security block come from the owner's discs and are never committed). They replaced the facts once read from Genesis Plus GX's source (C8, C11, C12, C16, E21, G5, G9, P6) with observations, and found two defects: in 1M mode only a main write of DMNA = 0 asks for a bank swap (a write of 1 does nothing), and the cartridge-boot windows at `$400000`/`$420000`/`$600000` are not mapped in a disc boot (they are open bus; they used to mirror the BIOS and RAM). Details in `machines/sega/CLAUDE.md`.
**Sega 32X (2026-12-24, issue 132):** machine id `sega-32x`, the Genesis with `crates/machines/sega32x` as its `Expansion`: two SH-2s (`rc-sh2`, retroclawd-core), SDRAM, two frame buffers, PWM. Run: `rcd sega-32x --firmware auto --rom game.32x` (three BIOS files are required). Facts X1-X50, decisions `docs/decisions/sega-32x.md`, notes `machines/sega/CLAUDE.md`, manifest `machines/sega/sega-32x.manifest.toml`, bench `docs/bench/sega-32x.md`. All 33 games tried reach their title or attract mode; references MAME 0.289 and PicoDrive 2.05 (black boxes). A Mega-CD with a 32X is not supported.

## Sega Master System and Game Gear (2026-12-11, branch `master-system`)

`machines/sega` also builds `sms-adapter` (crates `chips/sms-vdp`, `machines/sms`, `adapters/sms-adapter`; the PSG is the Genesis `sn76489`, the CPU `rc-z80`) with the ids `sega-master-system`, `sega-game-gear`, `sega-sg-1000` and `sega-sc-3000` (since 2026-12-18: the TMS9918A's four modes in `sms-vdp`, the SC-3000's keyboard on its 8255; facts T1-T9 and K1; both SG-1000 games on hand match Genesis Plus GX; the files in `software/roms/sms` named `(SC-3000)` are Master System programs, so the keyboard has no game to check it). Run: `rcd sega-master-system --rom game.sms` (a 512-byte copier header is removed, the Sega and Codemasters mappers are found by the header; no BIOS needed, `--bios on --rom-bios FILE` or `--firmware auto` use one; `console_region`, `tv`, `sram` options; Game Gear `--rom game.gg`). Start state without a BIOS: stack `$DFF0`, RAM byte 0 `$A8` (facts V1). Reference Genesis Plus GX 1.7.4 over 259 SMS games: 160 identical pictures at frames 120/400/900; the Game Gear numbers and the open timing items are in `machines/sega/docs/sms-facts.md`; decisions in `docs/decisions/master-system.md`; manifest `machines/sega/sms.manifest.toml` (not yet run through rc-scenarios); scripts `machines/sega/scenarios/sms/` (`compare_frames.py`, `sweep.sh`, `summarize.py`, `capture_sms_goldens.py`). The YM2413 is in since 2026-12-30 (`shared/crates/chips/ym2413`, option `fm`), and every game that differs from the reference is explained in `sms-facts.md` (233 of 259 SMS and 233 of 246 GG games identical). Not done: the 4 Pak mapper, the Sports Pad.

## NEC PC Engine / TurboGrafx-16 (2026-11-22, branch `pcengine`)

`machines/nec` builds `pcengine_adapter_impl` with two machine ids, `pcengine` (HuCards) and `pcengine-cd` (the CD-ROM² unit with a System Card). The CPU is a new core, `shared/crates/core/huc6280`
(65C02 plus the HuC6280's mapper, block transfers and T flag; own bus trait, 21-bit physical addresses); the video controller (`huc6270`), colour encoder
(`huc6260`) and sound generator (`huc6280-psg`) are chips in the family and the HuCard layouts are `pce-card`. `crates/machines/pcengine` holds the bus
(8 KB RAM, the card, the hardware page at bank `$FF`), the timer, interrupt registers and joypad port, the line scheduler (1365 master clocks a line; the frame
length comes from the video controller's registers) and the picture (512 x 243: the 3 border lines above the first active line plus 240, the reference's
window; 83 of 84 sampled games match the reference (2026-11-28; the other is a reference deviation), `machines/nec/docs/pcengine-gaps.md`). Run: `rcd pcengine --rom romm:7161` (any of the 417 HuCards on RomM platform 130; a `.zip` is unpacked by the file loader). Options: `console`
(`pce`/`tg16`), `multitap`, `supergrafx`, `backup_ram`. Facts: `machines/nec/docs/hardware-facts.md` (tags `[H]` documentation recalled, `[O]`/`[T]` observed); what is open:
`docs/pcengine-gaps.md` (since 2026-11-27 the backup unit, option `backup_ram`, and the SuperGrafx, option `supergrafx`). Since 2026-11-28 the CD-ROM² / Super CD-ROM² unit: machine `pcengine-cd` (`rcd pcengine-cd --firmware auto --disc game.chd`; options `system_card`, `console`, `backup_ram`; facts D1-D21; both of the owner's CD games match Beetle PCE Fast; manifest `machines/nec/pcengine-cd.manifest.toml` 14 pass, no gap (Zero Wing's title and demo too); the default console is `tg16`, bit 6 of the I/O port clear, fact M5). Reference: Beetle PCE Fast 1.31 (libretro), black box. Probe:
`cargo run --release -p pcengine --example probe` (env `ROM`, `FRAMES`, `OUT`, `PRESS`, `RC_TRACE`, `RC_TRACE_END`, `RAMOUT`, `AUDIOOUT`, `VRAMAT`);
`machines/nec/scenarios/sweep.py` boots a spread of the owner's games in the probe and the reference and compares the pictures (30 of 30 within 8 on 2026-12-01); since 2026-12-01 only sprite 0 collides (the `sprcoll` card, manifest `V10-sprcoll`, 18 scenarios pass; before it the flag was never raised), and the VRAM and sprite DMA durations are measured with the `dmatime` card but not modelled because Beetle PCE Fast and Beetle PCE disagree (`machines/nec/docs/pcengine-gaps.md`); Populous's save RAM is on hold (no such game on RomM); the Arcade Card (`arcade_card`) and changing discs are in since 2026-12-30;
`build.py` builds the test cards (tone, pad) and `capture_pce_goldens.py` the goldens for `machines/nec/pcengine.manifest.toml`.

## ColecoVision, MSX, PET and Game Boy (2026-12-31, issues 249, 201, 257, 250)

Ids `colecovision`, `msx`, `commodore-pet` (`--model 2001|3032|4032`), `commodore-cbm-8032`, `nintendo-game-boy`, `nintendo-game-boy-color`. Their adapters are thin: `shared/crates/machine-shell`
(`Emulated`, `Shell<M>`) does options, save states, battery files and sound, and is the start for the next small machine. No game was at hand: they were checked with our own test
programs against Gearcoleco, blueMSX, VICE and MAME (`docs/decisions/new-machines-2026-12.md`; facts in `machines/coleco/docs`, `machines/msx/docs`, `machines/nintendo/docs/gameboy-facts.md`,
`machines/commodore/docs/pet-facts.md`). Media: `machines/coleco/scenarios/build.sh`, `machines/nintendo/scenarios/gb/build.sh`, `machines/commodore/scenarios/pet/build.sh`; the manifests' goldens are our own
pictures, pinned by `rctools/scripts/pin_goldens.py` after `compare_shapes.py` found them equal to the reference's by shape. The Oric (226) waits for its ROM.

## Amiga 500 (2026-12-03, branch `amiga-recon`: slices 1-3 and the blitter)

`machines/amiga` builds the `amiga-500` machine (OCS PAL; 512 KiB chip, 1 MiB slow, 1 MiB fast by default). Design `docs/superpowers/specs/2026-12-03-amiga-design.md`, plan
`docs/superpowers/plans/2026-12-03-amiga-slices1-3.md`; facts in `machines/amiga/docs/hardware-facts.md` (HRM nodes online; PUAE observed through probes). Kickstart 1.3 boots to the insert-disk
screen and the picture equals PUAE's (`rc-scenarios run machines/amiga/amiga-500.manifest.toml`, 2 pass). Frame = 142 102 CPU clocks at 7 093 790 Hz. Open questions for the owner:
`machines/amiga/docs/questions.md`. Since 2026-12-05 (branch `amiga-a500-usable`): sprites, Paula audio and UART, floppies (`--disk x.adf` in DF0; ADF read and write, drive timing, MFM bit-identical to the reference; `.adz` (gzip) since 2026-12-18). Keyboard, mouse, joystick (`--keymap us-amiga` puts the joystick on the arrow keys), the RP5C01 clock (`rtc_time`), NTSC (`--region ntsc`, picture equal to the reference's) and Kickstart 2.04 booting (its picture waits for hires, Task 5). Since 2026-12-06: hires (4 pixels a colour clock), dual playfield, HAM, EHB, weaved interlace (574-line canvas), the `amiga-500plus` id (ECS ids, 1 MiB chip; DIWHIGH sets the window since 2026-12-06 (V19); BEAMCON0/SHRES stored only), Kickstart 2.04's screen equal to the reference's, save states (`RCST`, schema 6, disks included), fast mode (`execution_mode`, fact Z1), fuzz targets, a disk sweep of the RomM `amiga` platform (`machines/amiga/docs/sweep-a500.md`) and the exit table in `machines/amiga/CLAUDE.md`. 1.5x real time (`docs/benchmarks.md`). The A1200's 68EC020 has cache, execution and DMA-wait timing in `accurate` mode (2026-12-07, `machines/amiga/CLAUDE.md`). A500 chip bus contention is modelled since 2026-12-23 (#126). The `amiga-1200` id (AGA palette, eight planes, HAM8 paths, 68EC020) runs Kickstart 3.1 to the reference's insert-disk screen (boot 4 frames behind); FMODE bitplane fetch widths are in (fact A9: Workbench 3.0 equals the reference), 32 and 64-bit sprites are too (A10), scan doubling is not, see `machines/amiga/CLAUDE.md`.

## Amiga CD32 (2026-12-24, issue 131)

`amiga-cd32`, a machine id of the Amiga family: `rcd amiga-cd32 --firmware auto --disc game.chd` (`.cue`, `.iso`, `.chd`, `romm:<id>`; Kickstart 40.60 and the extended ROM are RomM firmware 388 and 390). Options `cd_speed`
(`drive|double`), `backup_ram`, `execution_mode`. Manifest `machines/amiga/amiga-cd32.manifest.toml`; details in `machines/amiga/CLAUDE.md`, decisions in `docs/decisions/amiga-cd32.md`. Not done: the MPEG cartridge, seek times.

## Sharp X68000 and X68030 (2026-12-24, branch `x68000-156`, issue 156)

`machines/sharp` builds `sharp-x68000` (68000 at 10 MHz, `--clock 16` for the XVI) and `sharp-x68030` (68EC030 at 25 MHz). Run: `rcd sharp-x68000 --firmware auto
--disk game.dim` (`.xdf`, `.dim`, `.d88`). References: MAME 0.289 and PX68k (libretro), black boxes; facts in `machines/sharp/docs/hardware-facts.md`, what is open in
`machines/sharp/docs/x68000-gaps.md`, state in `machines/sharp/STATUS.md`, notes for working on it in `machines/sharp/CLAUDE.md`. The X68030 runs Human68k 3 disks only.
No hard disk. The RP5C15 is the shared crate `rp5c15` since then (it was the Atari ST's).

## Arcade (2026-12-25, issue 278)

`machines/arcade` builds the `arcade` machine: `rcd arcade --rom <zip|romm:id>`, the game found by checksum. A crate per board,
games as data (`games/*.toml`), what was checked in `games/status.toml` / `docs/games.md`. First board: Capcom 1942 (five
games, pixel-equal to MAME 0.289 in the frames compared). Second: Capcom CPS1, the whole official library (issue #286, 2026-12-28;
from 4% slower to about 1.5 times MAME's speed, `docs/bench/arcade.md`; `ym2151` is shared now). Third: Capcom CPS2 with six games and their
clones (2026-12-27, issue #287; 15-32% faster than MAME). Fourth: the Irem M72 family (M72, M81, M82, M84, M85 in one crate), eight
games and their clones (2026-12-29). Fifth: `cave-68000`, the 68000 boards of DoDonPachi, Air Gallet, Hotdog Storm and Thunder Heroes
(2026-12-31). Feature `arcade-boards`, part of `arcade`. Notes:
`machines/arcade/CLAUDE.md`, decisions `docs/decisions/arcade.md`.
