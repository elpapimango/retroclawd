# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

The Atari family of [retroclawd](https://github.com/elpapimango/retroclawd), a submodule of
the application at `machines/atari`. The ST design is `docs/superpowers/specs/2026-10-19-atari-st-design.md` and the
current plan `docs/superpowers/plans/2026-10-19-atari-st-slice1.md`, both in the application repository: read
them first.
The Atari ST family of [retroclawd](https://github.com/elpapimango/retroclawd) as a machine family, a submodule of
the application at `machines/atari`. The design is `docs/superpowers/specs/2026-10-19-atari-st-design.md` and the
current plan `docs/superpowers/plans/2026-10-21-atari-st-slice6.md`, both in the application repository: read
them first. Every hardware fact in code is listed in `docs/hardware-facts.md` with its source and a label
(`[D]` datasheet, `[H]` documentation, `[O]` observed in Hatari as a black box, `[H?]` unresolved); an I/O address
with no fact stops the machine (`io.rs`) instead of returning an invented value.

Rules from the design that apply to every change:
- **No hardware fact from memory.** A fact used in code is checked against a source (datasheet, Atari's hardware
  documentation, a reliable transcription) and cited in a comment (URL and section). Where sources disagree, both
  are cited and the choice explained. Hatari and other emulators are references, never copied.
- Machine time comes only from the scheduler (`u64` CPU cycles); no wall clock, no floats in timing.
- Big-endian access is always explicit; no pointer casts, no native-layout serialization.
- `#![forbid(unsafe_code)]` in every Core, Chip and Machine crate; all input (ROMs, disk images, states) is untrusted.
  Family crates use only the established guarded C ABI boundary for unsafe code.

## Commands

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`
- Depends on `retroclawd-crates` by git revision (`tools/bump_pin.sh` in the application moves it). For testing
  against a local checkout, a git-ignored `.cargo/config.toml` with
  `[patch."https://github.com/elpapimango/retroclawd-crates"]` path entries; never commit it.

## Layout

```
crates/chips/mc68901/                MC68901 MFP: GPIP, interrupt controller, timers, USART (timer D clocked)
crates/chips/st-shifter/             Shifter registers and the frame render (fetch.rs: picture window and borders; overscan.rs: the
                                     832 x 552 canvas)
crates/chips/ikbd/                   the keyboard controller, behavioural, from Atari's ikbd protocol document
crates/formats/st-floppy/            .st and .msa images: geometry, sectors, MFM tracks for the WD1772, written-track decode, boot.rs
                                     (a 720K floppy around a GEMDOS program)
crates/machines/atari-st/            the machine: config, bus, I/O decode (io.rs), events.rs (time and events: `accurate` mode's
                                     per-cycle clock), waits.rs (wait-state, E-clock and DMA constants with their probes), MMU, MFP clock,
                                     scheduler, PSG
                                     (psg.rs), ACIAs + serial peers (acia.rs), DMA + FDC (dma.rs), drives (drive.rs),
                                     I/O log (Hatari format), diagnostics, Machine impl, state.rs (RCST save states), serial.rs
                                     (file/echo peers for RS-232 and MIDI), acsi.rs (hard disks behind the DMA chip)
crates/adapters/atari-st-adapter/  profile, options, commands (lib `atari_st_adapter_impl`)
crates/plugin-dlls/atari-st/         the cdylib (`atari_st_adapter`), only `export_adapter!`
timing/                              the probes (68000 programs run in Hatari and here), build.sh, README.md
firmware.toml                        EmuTOS by URL and hash
crates/chips/{antic,gtia,pokey}/     initial Atari 8-bit Chips, no Host or Core dependency
crates/machines/atari-8bit/          800/800XL/65XE/130XE, MMU, shared NMOS 6502 and pia-6520
crates/adapters/atari-8bit-adapter/  four profiles, input, Media, debug contract, guarded ABI
crates/plugin-dlls/atari-8bit/       thin export only
```

## Atari 8-bit

Read `atari-800.intake.toml` and `docs/atari800-gaps.md` before changing the
8-bit Machine; do not infer its hardware from the ST. Sources: Altirra Hardware
Reference 2026-01-02 chapters 2/4/5/6/14 and pinned Atari800 7.2.1.
Each `atari-*.manifest.toml` records both Regions and modes. S2 (typed BASIC) and S3-cas (cassette boot, START held at
power-on) come from the Atari800 libretro core (`rctools/scripts/capture_atari8bit_libretro.py`, SIO acceleration off), S7 is
Acid800's own verdict (`scenarios/acid800_verdict.py`), S4-reference the core's pitch and duty cycle; fast mode's S7 remains a gap.
`atari-media` owns strict ATR/XFD, CAS, CAR/raw cartridge and XEX formats without
a Machine dependency. The Machine owns ordered INITAD/RUNAD, two writable sector
peripherals and motor-gated cassette playback on actual PIA/POKEY pins.

The 800 has 48 KiB RAM and a 10 KiB OS at `$D800`; XL/XE have 64/128 KiB RAM
and a 16 KiB OS. `mmu` resolves CPU and ANTIC separately from driven PORTB
pins; writes into mapped ROM do not reach underlying RAM. Accurate
mode clocks every Core bus cycle and stalls only reads; fast mode batches.
ANTIC owns VBI/DLI/reset NMI; the Host's frame interrupt request is a no-op.
Atari 800 warm reset is RNMI; XL/XE reset CPU, PIA and ANTIC's resettable latches
without erasing RAM, raster or GTIA/POKEY state. Save state validates ROM,
Region, mode and Chip state before mutation. Joystick input levels are held
separately from PIA output/readback so DDR writes cannot lose another port.
Version 5 adds explicit profile/MMU, D2/write transactions, cartridge banks,
tape phase, DMA/GTIA video and PIA control extensions. Preserve original
serialized Core/Chip and v1-v4 layouts. Legacy States load only on 800;
v1 requires both disks ejected. Preserve old files for rollback.

Private replacement-ROM test:
`ATARI800_OS`, `ATARIXL_OS`, `ATARI800_BASIC`, `ATARI800_DISK` (Acid800 ATR), `ATARI800_OUTPUT` then
`cargo test --release -p atari-8bit --test firmware -- --ignored`.
It boots/types/resets all profiles in both Regions/modes, checks future and
in-flight State, D2 writes through OS SIOV, five CAR mappers through OS boot,
and CAS load/execution through OS CIO. Refer to the gap document for current
diagnostic results and limitations; fixture tests are not reference goldens.
Build fixtures with existing `rcasm`, `rcld` and `rcdisk`; never commit ROMs,
third-party diagnostics, generated Media, goldens or reference binaries.
Shared chips used from `retroclawd-crates`: `ay-3-8910` (YM2149 variant), `mc6850`, `wd1770`.

## Tests that need files

The EmuTOS tests (`crates/machines/atari-st/tests/emutos.rs`) need `RC_EMUTOS` (a path to `etos192uk.img`, or the
`--firmware auto` cache) and, for the Hatari comparisons, `RC_GOLDENS` with `atari-st/emutos14-uk-trace.txt` and
`atari-st/emutos14-uk-io-{256k,512k,1m,2m,2.5m,4m}.txt` from `rctools/scripts/capture_hatari_trace.py`
(`--kind io --memsize 256|0|1|2|2560|4 --vbls 50`), plus `emutos14-uk-io-1m-1500.txt` (`--memsize 1 --vbls 1500`) and
`emutos14-uk-io-1m-boot.txt` (the same with `--disk-a` and the boot floppy the test `boot_floppy_is_executable`
writes to `RC_DUMP_BOOT_FLOPPY`). Without them they print where they looked and pass. The comparison rules (polling,
masks for timing-dependent and documented-conflict values, per-location streams, sets and ordered sequences) are
documented and unit-tested in `tests/common/mod.rs` and `tests/polls.rs`. `RC_SCREENSHOT_DIR` makes the desktop test
write its 1500-frame picture.
`tests/romm_games.rs` needs `RC_ROMM_GAMES`, a folder of the unzipped `.st` disk games from the owner's RomM (platform
`atari-st`; `retroclawd romm games atari-st`): each boots without a stop, gives the same frame on two runs, and is not
modified by being read. Never committed; without the variable the tests pass and say so.

## Phase 2 notes

- Hardware facts of Phase 2 (USART, ACSI, cartridge, raster, GEMDOS programs) are in `docs/hardware-facts.md` with their
  sources; the ACSI application notes (1985) and the Atari Compendium chapters 2 and 4 are the primary ones, by SHA-256.
- Scenarios: `scenarios/build.sh` needs `rctools` built (`rcdisk`, `rcld`); `hello.s` and `hello.layout.toml` make
  `hello.prg`, `rcdisk hd` makes `hd.img`. `RC_SWEEP=<n>` multiplies the hostile-input loops of the tests (`msa`).
- `tests/prg.rs` runs a hand-made GEMDOS program from `AUTO\PROG.PRG` (EmuTOS needed; `RC_DUMP_AUTO_FLOPPY=<file>` writes the
  floppy it builds). A program from AUTO runs in user mode: it must not write below `$800`.
- The fuzz targets (`crates/machines/atari-st/fuzz`, `crates/formats/st-floppy/fuzz`) need `cargo +nightly fuzz`; not run here.

## Phase 3 notes (2026-10-23)

- `--execution-mode accurate` follows every bus cycle (`StBus::begin_cycle/end_cycle`, `waits.rs`): a device sees a read 3 clocks and
  a write 0 clocks into its 4-clock cycle, the bus is aligned to 4 clocks, the MFP, PSG, FDC data register and `$FF8606` writes
  cost 4 more, the ACIAs wait for the E clock (+8), an interrupt acknowledge likewise, a 16-byte floppy DMA burst holds the
  CPU for 32 clocks. The VBL request comes 64 clocks into a frame. `fast` mode keeps its byte-exact states (`tests/fast_identity.rs`,
  `RC_RECORD_IDENTITY=1` re-records the table after an intended change); both modes share the device facts (floppy rotation, IKBD
  answer delays), so those changes re-record it.
- The Shifter records palette, resolution and sync writes with their clock (`PaletteChange.cycle`, `SyncWrite`); `Fetch`
  turns them into the picture window and the left/right/top/bottom borders; `render_exact` draws mid-line palette changes;
  `borders = on` (accurate only) draws the 832 x 552 canvas (`render_overscan`); the mono monitor is 501 lines of 224 clocks.
- Every timing fact has a probe in `timing/` (`timing/README.md`, `docs/timing-oracle.md`), a test in
  `tests/timing_probes.rs` and, where the dump is compared byte for byte, a manifest scenario; the ones that differ from Hatari
  are `known-gap`s with the reason. `RC_GOLDENS` holds Hatari's dumps (never committed). `docs/benchmarks.md`: `fast` 13.8x and
  `accurate` 12.8x real time on the idle desktop.
- States: `accuracy` in the header is a bit set (1 accurate, 2 borders, 4 mono); a state loads only into the same canvas and
  mode. `mfp_clock` is schema 2.
- Fuzz targets (`crates/*/fuzz`, `crates/machines/atari-st/fuzz/accurate_regs.rs`) compile but need `cargo +nightly fuzz`; the
  stable `tests/hostile_video.rs` covers the same ground (`RC_SWEEP=<n>`).


## Phase 4 notes (2026-10-23)

- Chipsets: `Chipset::{St, MegaSt, Ste}` (`AtariSt::with_chipset`; `new` is the ST); the family has three profiles. ST states stay byte-identical: the
  chipset part (`ChipsetExt`: STE video registers and `SteRegs`) is appended to the payload for the other two only, the header's accuracy byte
  has the chipset in bits 3-4.
- New code: `crates/chips/blitter` (register file and word engine over `BlitBus`), `src/ste.rs` (STE registers, pads, Blitter timing state),
  `src/dmasound.rs` (DMA sound, LMC1992), `src/rtc.rs` (RP5C15), `src/watch.rs`; the Blitter's turns with the CPU are `StBus::start_blit/blit_burst/
  blit_tick` (`bus.rs`); the DMA sound is brought up to date by `run_dma` (only while playing at MFP catch-ups, always at its registers and when
  audio is drained).
- Probes P27-P41 (`timing/README.md`); goldens in `RC_GOLDENS/atari-ste/timing/` and `atari-megast/timing/` (`capture_hatari_mem.py --machine ste|megast`).
  `timing/scan_p31.py` and `scan_p32.py` find which addresses of an area answer. Fuzz: `cargo +nightly fuzz run <target>` needs the MSVC ASan
  runtime directory on PATH on Windows; corpora, artifacts and `fuzz/target` are git-ignored.
- Tests: `tests/blitter.rs`, `blitter_timing.rs`, `ste_sound.rs`, `ste_ports.rs`, `rtc.rs`, `watch.rs`, `phase4_models.rs`, and the Hatari comparisons
  in `timing_probes.rs` (p27-p41; the DMA counter and P34 loops compare within a tolerance, their manifest rows are `known-gap`).

## Phase 5 notes (2026-10-23, the Phase 4 leftovers)

- Scenarios S17 (16 STE greys), S17S (the pixel scroll, accurate mode), S19 (a blitted picture) are pixel-for-pixel Hatari's
  (`timing/p42-p44`, goldens `atari-ste/S-p4N.png`), S18 (the DMA tone: a stereo `--dump-audio`, `channel` and
  `other_channel_below_rms` in rc-suite's `audio`) passes. `atari-ste.manifest.toml` is 11 passed, 4 known gaps.
- Two real defects found by them: the family's metadata said the STE's audio was mono (the host labelled the stereo stream
  with it: wrong pitch, fixed: `audio_channels`/`audio_sample_rate` come from `Machine::audio_format`), and the `fast` render ignored the
  STE's pixel scroll and line offset (`Shifter::ste_line_extra`; the line offset byte is unsigned, as in Hatari).
- The USART has parity, framing and break flags (`mc68901::RxFault`, `AtariSt::rs232_receive_fault`, `rs232_end_break`; [D] MC68901 §6.2.2-6.2.3,
  checked 2026-10-24: a break sets B and not FE, B clears when the break has ended and the RSR was read, a break into a full buffer is no overrun).
  No peer produces them yet.
- The RomM games boot on the Mega ST and the STE in both modes (`tests/romm_games.rs`).
- Since: the second look at the 13 known-gap probes (2026-10-23, none closed), the host ACSI save action and the RP5C15 and
  LMC1992 data sheets (below) are done. Not done: P35 and Hatari's other wake-up states (P04 differs from ws3 by 2-4 clocks of
  counter in ws2/ws4 and everywhere in ws1: each needs its own fit, with no hardware source).

## National keyboards (2026-12-28, issue 340)

- `--country` (us uk de fr es it se fi sg no nl ca, and since 2026-12-29 cz gr hu pl ro ru tr, whose characters are those of the image's own font, `charset.rs`; the Greek and Russian ROMs have a second layout, which the typed-character keys switch to with Alternate + left Shift as needed) picks the EmuTOS image (`firmware.toml` `when = { country = .. }`); the keymap names it otherwise.
- Typing: `keytables.rs` finds the ROM's tables (EmuTOS' struct of pointers; a ROM without it gives plain and Shift only), `virtualkeys.rs`
  names a key `Char00E5` for each character and presses the scancodes with Shift, Alternate or a dead key; `GetKeyNames` lists them first.
- Checks: `RC_TOS_DIR=<EmuTOS images> cargo test -p atari-st-adapter -- --ignored` (every image types ASCII);
  `scenarios/keyboard/run.sh` types into a running EmuTOS and reads GEMDOS back (`se`, `de`, `fr`).

## Data sheets added 2026-10-24

- The RP5C15 (`docs/RP5C15.pdf` in the application repository) and LMC1992/3 (`docs/LMC1993.pdf`) data sheets are in; the PDFs are
  never committed, `docs/hardware-facts.md` cites them by SHA-256. RTC: Timer EN holds the clock (and keeps the part of the second),
  ADJ, the reset register's alarm and divider bits, the leap year counter as a counter, the bank 1 map and the bits each register has;
  the mode register's bit 1 reads 0. LMC1992: the stream is at least 11 bits (address `%10` first, the last nine the function and data),
  a fader has five data bits, and it **powers up silent** (minimum volume and faders), so a program that wants to be heard sets them
  (`scenarios/ste_tone.s` and `tests/ste_sound.rs` do; TOS does at boot). Bass and treble are first-order shelves (`src/tone.rs`,
  `tests/tone.rs`): the sheet's turnover and inflection frequencies and its +-12 dB at 50 Hz / 15 kHz agree on one model, the board's
  capacitors are assumed to be the sheet's standard circuit.

## Resolution switches along a line (2026-10-24, P35)

- A colour line is drawn whole in one resolution: the register's value 464 clocks into it (`Shifter::line_resolution`, `RES_SAMPLE_CLOCK`;
  Hatari 2.6.1 draws no part of a line in another resolution). Probes P35 and P45 (`timing/gen_p35.py`), scenarios S20 and S21 (pictures
  against Hatari's, similarity with colour mapping; P35 equal on every line, P45 but two lines at an edge where Hatari's own timing differs
  from run to run). `fast` mode still draws the frame in the register's last value. The per-line record is not part of a save state.
- Also 2026-10-24: STE DAC output filters (`src/dac.rs`: 4 poles at 40 % of the sample rate and 2 poles at 16 kHz, Butterworth by
  choice), ACSI opcodes `$05`/`$06`/`$0D`/`$15` accepted (nothing changes, `Transfer::Discard` for MODE SELECT's list). Tried and
  reverted: the sync mode reset of 0 (60 Hz) breaks the Hatari boot-phase comparisons (see `hardware-facts.md`).
- Not modelled: a switch to high resolution inside the picture (Hatari cuts the line short), lost lines (P10).

## Known gaps after PR #21 (2026-11-30)

- Closed: ST P02 P04 P06 P09 P14 P17 P18 P19 P20 P21 P22, STE P30, Mega ST P32. Manifests `atari-st` 45 / 3 known gaps, `atari-ste`
  12 / 3, `atari-mega-st` 1 / 0. Rules and their facts: `docs/hardware-facts.md` "Timing (Phase 3)" (E clock free-running, interrupt
  after an acknowledge, line length by the sync mode at its start, 60 Hz fetch 56-370, right border 370-380, keyboard answer delays by
  command, Blitter turns of 64 bus cycles).
- Hatari 2.6.1 varies from run to run (E-clock phase; drive A's index re-set at a varying angle at each selection). A probe whose dump
  varies is compared with `mode = "envelope"`: every number within the range of 30 Hatari runs plus the golden (`scenarios/envelope_goldens.py
  --key-fields` drops runs whose record layout differs; low/high goldens in `RC_GOLDENS`, never committed). The P34 loops and the DMA counter
  are judged this way too (no fixed tolerance any more).
- Open (each an effect inside Hatari; needs a new probe aimed at it): P10 (frame 120, Hatari loses a line), P12 (frame 53, Hatari fetches
  part of a line after a missed picture start), P16 (DMA status bits 3-7 undefined, Hatari's index angle at drive selection; restarting
  our index at selection breaks P02/P09/P14/P17/P18), P29 and P41 (Hatari's DMA sound keeps state across a stop and a restart; a FIFO
  carry only took P29 from 180 to 174 outliers), P34 (loop counts 1-3 off with the Blitter sharing the bus).
- CI runs debug builds: a test bounded by host time must bound machine time, not CPU steps (a hogging blit gives the CPU one bus cycle
  a frame).

## Closed after PR #21 (2026-11-30, branch `close-last-gaps`)

- P10, P12, P16, P41 closed; the ST manifest has no known gap (47 passed), the STE 13 / 2 (P29, P34).
- The boot follows Hatari's instruction by instruction: only RAM cycles wait for the 4-clock slot, ROM code and I/O registers do not;
  a bus error costs 8 clocks more; the GLUE comes out of reset at 60 Hz (`Shifter::reset_sync`). Bare-metal tests that measure the
  RAM rule run their program from RAM (`tests/common::rom_running_in_ram`), those that assume 50 Hz select it.
- Floppy: selecting a drive restarts its index (`drive.rs` `INDEX_RESTART_ANGLE` 24 036, Hatari's restart is anywhere in the hole;
  the value also sets every probe's start against the scan lines, so a change moves P29 and the E-clock probes: rescan them);
  a Read Sector ends 1024 clocks after its CRC (`dma.rs` `READ_SECTOR_END_DELAY`, probe P51); the DMA status bits 3-7 are the last
  byte on the chip's bus (`Dma::bus`, state schema 4).
- STE DMA sound (`dmasound.rs`): the FIFO survives a stop and plays out at the old rate; the counter shows the fetch at the start and
  40 clocks into each line (`COUNTER_UPDATE`, from the Shifter's line start); first frame 16 clocks in; read-ahead `8 + 2 floor(c/2)`.
- Envelope goldens: `envelope_goldens.py` now passes the scenario's monitor (the old P14 runs were colour captures, kept in
  `goldens/hatari-runs/P14-colour-wrong/`); P29 is judged against 60 runs, P17 and P48 by 30-run envelopes.
- How the boot comparison was made (for the next time): `capture_hatari_trace.py --kind pc --trace-extra cpu_video_cycles` gives
  Hatari's cycle per instruction (the field before ` : ` is the global cycle); a temporary per-instruction print of ours, aligned by
  PC with a resync after interrupts, shows each instruction whose time differs.
- ASE 1.15 as a second reference: `rctools/scripts/capture_ase_mem.py` (F11 snapshot, RAM from its `MEM ` chunk); a sweep of every
  memory probe is in `docs/timing-oracle.md`. Deterministic, but far from Hatari on most timing probes; used as evidence only.
