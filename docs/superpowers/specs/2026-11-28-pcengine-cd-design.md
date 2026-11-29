# PC Engine CD-ROM² / Super CD-ROM²: design

Status: **draft for owner approval**. No implementation code written. Date: 2026-11-28.

Brief: run the owner's PC Engine CD games in retroclawd: CD-ROM² and Super CD-ROM², not the Arcade Card (owner decision
2026-11-28). A new machine id `pcengine-cd` beside `pcengine` (owner decision A1), and the disc reader moved from the Sega family
to `shared/` so both families use it (owner decision B1).

## Claim labels

As in the other designs: **[R]** repository or server fact read on 2026-11-28; **[O]** observed in a reference emulator;
**[H]** hardware fact from a named document; **[H?]** hardware claim from memory, never coded until a source is found; **[P]**
proposal. Every hardware fact used becomes a row of `machines/nec/docs/hardware-facts.md` (new letter **D** for the CD unit:
D1, D2, ...) with its tag and source. A register with no fact stops the machine with a bounded report, as the HuCard machine does.
Clean room: the reference emulators are black boxes; no source, table or comment is copied.

## 1. Why

The owner placed two CD games on RomM to play them in `rcd`, and wants the CD unit that the HuCard work left open
(`machines/nec/docs/pcengine-gaps.md`, "CD-ROM² and Super CD-ROM²").

## 2. Starting point [R]

- **Games**: RomM platform 134 (`turbografx-cd`): Hyper Dyne SideArms Special (Japan; CD-ROM²) and Space Fantasy Zone (Japan;
  Super CD-ROM²), each as a CHD (entries 8781, 8780) and as a cue + bin (8776/8779, 8777/8778; the server lists these but their
  files are missing from its library). The bins' SHA-1s are `adb1d199...` and `e0e16b69...`.
- **The CHDs on RomM do not work yet**: they were made with chdman's layout, which puts the data track 75 frames early for
  these cues (both a `PREGAP` and an `INDEX 00`). Beetle PCE Fast shows LOAD ERROR for them [O]. rcchd's corrected layout
  (retroclawd-tools PR #2) boots in the reference with the same frames as the cue [O]. The corrected files are in `D:\chd`
  (2026-11-28) and replace RomM entries 8780 and 8781; until they do, slices 3-5 use those local files.
- **Firmware**: on RomM, platform 130: `syscard1.pce` (`a39a66da...`), `syscard2.pce` (`88da02e2...`), `syscard2u.pce`
  (`2bea3dac...`), `syscard3.pce` (`79f5ff55...`), `syscard3u.pce` (`d02611d9...`), all 262144 bytes, and `gecard.pce` (Games
  Express, not in scope). Platform 134 holds copies of `syscard3` plus `Super CD 3.1.pce` (`7b3fa6c2...`).
- **Reference**: Beetle PCE Fast (`mednafen_pce_fast_libretro.dll`) and Beetle PCE (`mednafen_pce_libretro.dll`, the accurate
  core) in the RetroArch install, both with the System Cards in its system folder. With System Card 3 and RUN pressed at frame
  400, Beetle PCE Fast reaches SideArms' title screen by frame 2400 and Space Fantasy Zone's high-score screen by 1500 [O].
  `rctools/scripts/libretro_run.py` needed a fix to load a CD: both cores log during loading without checking for a log
  interface, so it now always gives one (printed with `RC_TRACE_ENV`). Options not given are still left unset: giving them
  the declared defaults would change the HuCard picture from 243 to 240 lines, which the sweep is calibrated on.
- **Code**: the HuCard machine (`machines/nec/crates/machines/pcengine`, one `lib.rs`): bus with banks `$00-$7F` card,
  `$F7` backup RAM, `$F8-$FB` RAM, `$FF` hardware page, whose offset `$1800-$1BFF` (page 6) today serves only the backup unit's
  unlock at `$1807`. The disc reader `machines/sega/crates/formats/disc` (cue/bin, ISO, CHD through `rc-chd`; TOC, raw and user
  sector reads) is used by `segacd` and the Sega plugin only. A `disc` text option holding `romm:<id>` or a `.zip` is already
  resolved to a local image by the host (`apps/retroclawd/src/media_set.rs`).

## 3. Decisions

- **[P] Machine id `pcengine-cd`** in the existing NEC plugin, a second profile. It reuses the `pcengine` machine crate: the CD
  unit is a new module or crate (`crates/machines/pcengine-cd` or `pcengine/src/cd/`, the builder's call) that hangs on the hardware
  page and the card banks through a family-internal hook, not an ABI change. The `pcengine` id and its 84-game sweep stay as they are.
- **[P] Options** (`pcengine-cd`): `disc` (text: a `.chd`, `.cue` or `.iso` path or `romm:<id>`; required), `rom_syscard` (file,
  the System Card, found by `--firmware auto`), `system_card` (`1`, `2`, `3`; default `3`: which card `--firmware auto` looks for
  and how much RAM the machine has), `console` (`pce`, `tg16`: as on `pcengine`; with `--firmware auto`, `tg16` picks the `u`
  cards), `backup_ram` (as on `pcengine`, but its own default file `saves/pcengine-cd-backup.bin`, so HuCard saves stay apart: owner
  decision 2026-11-28), `multitap`.
- **[P] RAM by card**: cards 1 and 2 give the CD-ROM² unit's 64 KB; card 3 adds the Super System Card's 192 KB [H?] (banks to be
  sourced). A Super CD-ROM² game with card 1 or 2 shows the card's own refusal screen, as the hardware does; the machine does
  not stop it.
- **[P] Firmware** in `machines/nec/firmware.toml` by SHA-1 from the RomM list above, `when = { system_card, console }`.
  The five cards are `syscard1`, `syscard2`, `syscard2u`, `syscard3`, `syscard3u`; `system_card=1` with `console=tg16` is an
  error naming the choices (there is no US card 1). Any other 262144-byte card given by `--rom-syscard` (such as `Super CD
  3.1.pce`) is accepted with a warning naming the known hashes.
- **[P] Sources rule**: a fact may come from documentation ([H]) or from a measurement on our own test disc in the reference
  ([O]), the way the HuCard facts M11, M14 and C6 were found; a claim from memory alone ([H?]) is never coded.
- **[P] Work layout**: one branch `pcengine-cd` off master, a commit (or more) per slice; it carries the `libretro_run.py`
  fixes. One PR at the end, or earlier at the owner's word.
- **[P] Disc reader to `shared/crates/formats/disc`**, unchanged API; `segacd` and the Sega plugin re-point their dependency.
  The Mega-CD manifest (11 scenarios) passes before and after. Its cue reader already puts a `PREGAP` as silent sectors in
  front of the stored `INDEX 00` frames, which is the right placement; slice 1 only adds a unit test with the SFZ cue's shape,
  so no Mega-CD disc moves. CHDs are read through their own metadata: one made by the corrected rcchd (stored pregap, `PGTYPE V...`)
  reads right; one in chdman's layout for these cues is not repaired (the owner replaces those files).
- **[P] Audio**: the PSG, CD audio (44.1 kHz stereo from the disc) and ADPCM are mixed into the machine's existing output
  rate, in integer or fixed-point steps (no floating-point timing).
- **[P] Timing**: one master clock as today (1365 per line). The drive (seek, sector rate, command phases) and ADPCM are
  advanced to the CPU's clock before every access to `$1800-$18FF`, the way the HuCard machine already advances the timer and
  video. Single-speed delivery at 75 sectors a second [H?]; seek times measured against the reference with test discs.
- **[P] Save states**: the `pcengine` state (`RCPC`) gains the CD unit, RAM, ADPCM and drive position under a new version;
  card and disc identity are checked on load (CRC of the card, the disc's TOC).

## 4. Hardware scope

| Block | Needed for | Target |
|---|---|---|
| System Card as the HuCard in banks `$00-$3F`; CD RAM 64 KB; Super System Card 192 KB | boot | exact map |
| CD interface registers in the hardware page (`$1800-$180F`, the card signature `$18C0-$18C7` [H?]) | everything | a fact row per register and bit |
| Drive: SCSI-like bus phases, commands (test unit ready, request sense, read, audio start/end/pause, read subchannel, read TOC) [H?] | loading, music | command level, then timing |
| Interrupts from the CD unit (on the IRQ2 line [H?]): data ready, transfer done, ADPCM half/end | games' loaders | exact sources |
| CD audio: play, repeat, pause, fade (`$180F` [H?]), the sample readout registers | music | sample level |
| ADPCM: 64 KB RAM, address and length registers, DMA from the drive, MSM5205 4-bit decoding, rate | voice, effects | sample level |
| Backup RAM 2 KB | saves | as the `pcengine` backup unit |
| Disc: CHD, cue/bin, ISO; TOC, data and audio tracks, pregaps | all games | exact sectors |

Not in scope: the Arcade Card, Games Express, LD-ROM², the Duo's differences (none known that a game sees [H?]).

## 5. Facts to source first (all [H?] now)

The register map of `$1800-$18FF` with every bit; the bus phase sequence the System Card drives; each command's parameter and
reply bytes; the TOC reply format (BCD or binary); interrupt sources and their mask and acknowledge bits; the RAM banks of the
CD-ROM² and Super System Card; the card signature; ADPCM registers, DMA, rate formula and the MSM5205 step table; CD audio fade
rates; drive seek and command timing. Sources to look for: NEC/Hudson developer documentation as collected on the web (the
"CD-ROM² system" hardware manuals and BIOS call lists), the OKI MSM5205 data sheet, documentation by the homebrew community
(the pcengine-fx forum, HuC/PCEAS CD library docs), ECMA-130 for sectors. Where documentation and the reference disagree,
the documented behaviour is coded and the disagreement goes in the gaps file (as with Neutopia II and slow mode).

## 6. Verification

1. Unit tests per block against the facts; the disc crate with generated images (as on the Sega side).
2. **Test discs**: small CHD/ISO images built by our tools (`disc` builder plus `rcld`/`rcasm` for HuC6280 code loaded by the
   System Card's boot sector) that measure command timing, interrupts, ADPCM and CD audio in the probe and in Beetle PCE Fast,
   as the HuCard test cards did (`timerpoll`, `vdcwait`). A disagreement between the two Beetle cores is settled by documentation.
3. **Pictures**: both games and each System Card (1, 2, 3; `pce` and `tg16`) against Beetle PCE Fast at fixed frames with
   scripted RUN presses, by the sweep's rule (mean difference within 8). `scenarios/sweep.py` gains a CD list.
4. **Sound**: CD audio and ADPCM against the reference by RMS and spectrum (`scenarios/audio_compare.py`).
5. **Manifest** `machines/nec/pcengine-cd.manifest.toml`: card boot screens, both games' screens, input, CD audio, ADPCM, save
   state round trip, backup RAM. Goldens made by the reference, never committed.

## 7. Slices

1. **Shared disc reader**: move the crate, the `PREGAP` + `INDEX 00` placement, the `libretro_run.py` fixes. Mega-CD manifest
   passes.
2. **Machine and boot**: the `pcengine-cd` profile and options, firmware lookup, System Card mapping, CD/Super RAM, the
   register file with documented reset values and an idle drive. Exit: each System Card shows its title screen and "PUSH RUN
   BUTTON" like the reference.
3. **Drive and data**: bus phases, commands, TOC, reads into RAM, interrupts. Exit: both games load and reach their title
   screens.
4. **CD audio**: play, pause, subchannel, fade. Exit: the games' music plays and matches by RMS.
5. **ADPCM**. Exit: the games' voices and effects play and match.
6. **Timing and finish**: seek and command timing from test discs, save states, manifest, docs (`hardware-facts.md`,
   `pcengine-gaps.md`, `machines/nec/CLAUDE.md`, root `CLAUDE.md`), memory note.

## 8. Exit criteria

- All five System Cards boot to their title screens; both games reach their title screens, take input and play their attract
  mode within the sweep's threshold of Beetle PCE Fast at the chosen frames.
- CD audio and ADPCM agree with the reference by RMS; save states round-trip; backup RAM persists.
- `cargo test --workspace --features debug`, the `pcengine` (17), `segacd` (11) and new `pcengine-cd` manifests pass, and the
  HuCard sweep is unchanged (83 of 84).

## 9. Non-goals and risks

Non-goals: Arcade Card, Games Express card, LD-ROM², disc swapping mid-run (one disc per run; a game asking for another disc
is a known gap), CD+G.

Risks:
- **Two games only**: everything is checked against two discs plus test discs. Mitigation: the test discs cover each command
  and interrupt, not just what the two games use.
- **Facts**: much of the CD unit is known from emulator authors' notes rather than NEC manuals. Mitigation: every row tagged,
  [H?] never coded; disagreements recorded.
- **Copyright**: System Cards and discs stay on RomM; test discs are our own and also not committed (built by script).
