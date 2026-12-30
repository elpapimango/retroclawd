# Nintendo family (NES and SNES)

`machines/nintendo` holds two machines, each with a machine crate and a family crate linked into the program by the `nintendo`
cargo feature (part of `console`): `nes` (`crates/machines/nes`, `crates/adapters/nes-adapter`) and `snes`
(`crates/machines/snes`, `crates/adapters/snes-adapter`). Decisions and their reasons: `docs/decisions/nes-snes.md`. Current
results, open items and bench: `STATUS.md`, `docs/bench/nes-snes.md`. Hashes of the media the tests use: `media.toml`.

Clean room: written from public documentation (nesdev, Fullsnes, SNES dev wiki, datasheets) and test ROMs. Mesen (NES) and
bsnes (SNES) are black boxes driven through libretro by `tests/refharness`; their source was never read. Where they disagree
with a test ROM or the hardware documentation, the test ROM or documentation decides.

## NES (`nes`)

- 2A03 is `rc-mos6502`'s `Cpu::ricoh_2a03()` (decimal mode off). The machine ticks per CPU bus cycle: each cycle runs 3 PPU dots
  and 1 APU cycle, dummy cycles are real accesses. `PRE` (PPU dots before the access, 2) was fitted to the blargg ppu_vbl_nmi suite.
- TV system (2026-12-22): `--tv auto|ntsc|pal`; auto reads the NES 2.0 timing byte only, so European iNES files need `--tv pal`.
  PAL: 312 lines, 3.2 dots a CPU cycle (one more every fifth cycle), no short odd frame, its own noise, DMC and frame counter
  numbers, a black border, red and green emphasis swapped. Not done: the PAL palette (NTSC's colours are used), Dendy, and the
  2A07's DMA and OAM-write differences. Mr. Gimmick matches Mesen in 2567 of 2600 frames with input (NTSC: 790).
- Save states (2026-12-11, `state.rs`): `RCST` envelope, bincode payload, cartridge CRC check, fuzz test; the PRG/CHR ROM is not saved.
- Mapper 5 (MMC5, `mmc5.rs`, 2026-12-22): written from Disch's mapper notes (nesdev.org refused the page). Castlevania III
  matches Mesen in 5395 of 5400 frames with input, through blocks 1-01 and 1-02 only; five frames at the end of 1-02 differ by
  about 300 pixels (not traced). No other MMC5 game was tried. Vertical split screen and the extra sound (two pulses and the
  sample channel) are in since 2026-12-22, checked only with our probe (`scenarios/nes/mmc5_build.py`): with the split off
  the picture equals Mesen's; with it on, Mesen draws the two tiles fetched at the end of the line before one row behind, and
  after scrolling some rows change 8 lines later than ours (kept as ours: the notes do not say, no split game to judge by).
  Pulse pitches equal Mesen's, their level is about 1.2 times it (ours is the 2A03 pulse's); Mesen gave no output for the
  sample channel, so it is unchecked.
- Mappers 21-26 and 85 (Konami VRC2, VRC4, VRC6, VRC7: `vrc.rs`) and 19 (Namco 163: `n163.rs`), 2026-12-29, with the VRC6's and the 163's
  sound. No game with them was at hand (Japanese only), so they are judged by our own cartridges (`scenarios/nes/vrc_n163_build.py`)
  against Mesen: pictures equal but for the lines of an interrupt, where 2-4 pixels of a tile differ; sound level within 4%, equal pitches.
  Not done: the VRC7's FM sound.
- Mappers 0-4, 7, 9, 10, 11, 34, 66, 69, 71, 79, 87 (`cart.rs`; games of 7, 9, 11, 34, 66, 69, 71 and 79 were compared with Mesen on 2026-12-22, 10 and 87 have unit tests only; new `Chip` variants go at the end of the enum so old save states keep their numbers); MMC3 counts A12 rises from the PPU's address bus. Battery RAM: file `saves/nes-<hash>.sav`.
- The 512-colour palette is data observed from Mesen with `scenarios/nes/palette.asm` (built with rcasm/rcld).

## SNES (`snes`)

- `System` is the 65C816 bus (`w65c816::Bus`): every access adds its region's master clocks (6, 8 or 12), DMA runs after the
  instruction that starts it, HDMA at the start of H-blank. `Snes::step` runs one instruction and tracks the 1364-clock lines
  (`stage`: line start, H-blank at clock 1096, line end); the frame ends when vertical blank begins.
- `ppu.rs` draws a line at H-blank from the register state then (modes 0-7, pseudo hi-res, sprites, windows, colour math,
  mosaic, offset-per-tile). Every line is kept 512 wide; `picture()` gives 256 when no line was hi-res, and an interlaced
  frame weaves its fields. The adapter doubles a frame that is hi-res in one direction only, to keep its shape. `dsp.rs` is the S-DSP (BRR, envelopes, noise, pitch modulation, echo with FIR); its Gaussian
  interpolation uses the documented 512-entry table (`GAUSS`, Fullsnes). `apu.rs` has the SPC700's 64 KB, ports, timers and the documented 64-byte IPL.
- Cartridge chips (`chip.rs`): DSP-1 (`upd7725.rs`, runs the chip's own firmware: option `rom_dsp`, `dsp1b.rom`), Super FX
  (`rc-gsu`) and SA-1 (`rc-sa1`), both retroclawd-core crates since 2026-12-24: this machine's own code, moved there (a change
  to a saved field is a new version of the crate and a new `SCHEMA` here); no DSP-2/3/4, S-DD1, SPC7110, CX4 or OBC1. General DMA moves with the beam and loses a
  channel to HDMA. Save states (2026-12-11, `state.rs`, schema 2 since the chips): `RCST` envelope, bincode payload, ROM CRC check, fuzz test; the ROM and the host's buttons are not saved.
- Dev examples in `crates/machines/snes/examples/` (`regs`, `where`, `pcs`, `spctrace`, `spchist`, `ports`, `inidisp`, `snes-probe`, `dump`) print
  register state, the loops a game is stuck in, sound-CPU traces and port traffic. `Snes::record_spc` and `Apu::trace_ports` feed them.
- Debugger spaces: `main`, `wram`, `vram`, `cgram`, `oam`, `apuram`; second CPU `spc` (registers, memory, disassembly).

## Running the comparisons

```
. software/env.sh        # RC_LIBRETRO_CORES, RC_FIRMWARE_DIR, RC_ROMS_DIR (git-ignored helper, see decisions log)
ORACLE_ROMS="nestest.nes;..." cargo test --release -p nes  --test oracle -- --nocapture
ORACLE_ROMS="<abs path>.sfc" cargo test --release -p snes --test oracle -- --nocapture   # ORACLE_DUMP=<abs dir> ORACLE_AT=<frame>
AUDIO_ROMS="..."             cargo test --release -p snes --test audio  -- --nocapture
cargo test --release -p nes --test blargg -- --nocapture   # fails on any blargg ROM but cpu_timing_test6
```
Paths given to the harness must be Windows-style (`pwd -W` in Git Bash).
With `ORACLE_INPUT`, give the NES test one game per run: Mesen carries something over from game to game in one process, and the
later games then seem to ignore the buttons. `ORACLE_TV=pal` runs both as PAL machines and leaves the border out of the
comparison (Mesen does not draw it).
