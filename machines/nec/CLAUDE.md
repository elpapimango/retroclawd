# CLAUDE.md

The NEC family of retroclawd (`machines/nec`): the PC Engine / TurboGrafx-16 with HuCards (id `pcengine`) and with the CD-ROM² unit (id `pcengine-cd`). The machines are linked into the program
(`apps/retroclawd/src/families.rs`, cargo feature `nec`, part of `console`).

## Status (2026-11-22)

HuCards boot to their title screens: 83 of 84 games sampled across the owner's 417 files agree with Beetle PCE Fast, Mednafen's PC Engine core
(libretro), within a mean luminance difference of 8, most within 1 (`scenarios/sweep.py`; 68 before 2026-11-27); the 1 that does not (Neutopia II: the reference ignores slow mode) is in `docs/pcengine-gaps.md`. `pcengine.manifest.toml`: 18 scenarios pass, no gap (V10-sprcoll since 2026-12-01: the collision flag). Since 2026-11-27: the backup unit (2 KB at bank `$F7`, option `backup_ram`) and the
SuperGrafx (option `supergrafx`, checked with the `sgx` test card against Beetle PCE, the accurate core). Since 2026-11-28 the CD-ROM² / Super CD-ROM² unit: machine `pcengine-cd` (see below); its open points are in `docs/pcengine-gaps.md`.
What a reviewer should check first: `docs/review-notes.md`.

Run: `rcd pcengine --rom romm:7161` (Air Zonk) or `--rom game.pce`; no firmware needed. Options `console` (tg16, the default, or pce: the I/O port's bit 6, which US games refuse set; fact M5), `multitap`, `supergrafx` and `backup_ram` (FILE, default `saves/pcengine-backup.bin`; `none`, `off`).

CD games: `rcd pcengine-cd --firmware auto --disc game.chd` (or `.cue`/`.iso`, `romm:<id>`; RomM platform 134). Options `system_card` (1, 2, 3; default 3), `console`, `rom_syscard` (the System Card, found by `--firmware auto` from `firmware.toml` by `system_card` and `console`), `backup_ram` (default `saves/pcengine-cd-backup.bin`), `multitap`, `arcade_card` (2 MB, `cd/arcade.rs`; checked with `scenarios/arcade_probe.py`). `--disc list.m3u` names several discs: `next_disk`/`prev_disk` or `--at N:next_disc` change them. Press Run to start the disc. Manifest `pcengine-cd.manifest.toml` (media and goldens: `scenarios/capture_pcecd_goldens.py`).

## Crates

- `shared/crates/core/huc6280`: the CPU (new: the shared 6502 core is NMOS). `Bus` is physical (21 bits); the core owns the eight mapping registers.
- `crates/chips/huc6270` (video: BG, sprites, DMA, interrupts, line at a time), `huc6260` (palette, dot clock), `huc6280-psg` (6 wave channels).
- `crates/formats/pce-card`: header, bit order, bank mapping (power-of-two, 384 KB two-chip, 2.5 MB Street Fighter II' window).
- `crates/machines/pcengine`: bus, timer, interrupt registers, I/O port, line scheduler (master clocks), 512 x 243 picture, save state (`RCPC` 5; 2-4 still read), the backup unit, the SuperGrafx (`Sgx`), the CD unit (`src/cd/`: `mod.rs` registers, RAM, CD audio and fade; `drive.rs` the SCSI drive; `adpcm.rs`). The disc reader is `shared/crates/formats/disc`.
- CD test discs: `examples/mkdisc.rs` turns a game's IPL records plus our program (`scenarios/cards/cdregs.asm`, `cddrive.asm`, `cdadpcm.asm`, assembled with `rcasm` for `$4000`) into a cue/bin the System Card boots; `scenarios/cddrive_log.py` prints `cddrive`'s log. In the references use `--device 0=1` and hold RUN from frame 700 (Beetle PCE) or press it at 400 (Beetle PCE Fast). Probe env for CDs: `DISC`, `SYSCARD`, `SYSTEM_CARD`, `RC_CDLOG=n`, `CDCMDS=1` (drive commands with frames), `ADPCMLOG=1`, `ADPCMOUT=f.wav` (ADPCM alone), `ADPCMRAM=dir`; `CONSOLE=pce` (HuCards too) makes it a PC Engine.
- `crates/adapters/pcengine-adapter`: the host glue.

## Rules (same as the other families)

- The reference is a black box (libretro: pictures, RAM, audio, input), except for facts D25, D26 and A1-A4, read in its source; no code, tables or constants copied. Every hardware fact is a row of
  `docs/hardware-facts.md` with its source tag (`[H]` documentation recalled, `[O]`/`[T]` observed).
- Never commit ROMs, goldens or oracle cores. The owner's RomM holds the games (platform 130); `rcd romm games 130` lists them.
- `#![forbid(unsafe_code)]` in all the crates here.
- Commits end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.

## Tools

`cargo run --release -p pcengine --example probe` (env `ROM`, `FRAMES` (frames as the host and the reference count them: each ends just before the vertical blank, fact M15), `PRESS=frame[.line]:Key`, `OUT` PPM, `PRESS=frame:Key,...`, `SUPERGRAFX`, `RC_TRACE`, `RC_TRACE_END`, `RAMOUT`,
`BRAMOUT`, `VRAMOUT` (compare with `libretro_run.py --vram-at`), `AUDIOOUT` WAV, `VRAMAT`); `scenarios/sweep.py` (games in probe and reference, `--side-by-side DIR`), `audio_compare.py`, `build.py` (the test cards: HuC6280 sources in `scenarios/cards/` built with `rcld` from retroclawd-tools, `RCLD=...`; `--compare` checks them byte for byte against the old Python assembler in the same file), `capture_pce_goldens.py`.
Debugging recipe that found most defects: run the game in both, dump work RAM at the same frame (`libretro_run.py --ram-at`, probe `RAMOUT`) and
see which zero-page variables differ.
