# Amiga 500, usable: sprites, audio, floppy, input, picture modes, save states Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the `amiga-500` machine run games: sprites and collisions, Paula audio, floppy (ADF read and write), keyboard/mouse/joystick/clock/NTSC/Kickstart 2.04, the full OCS+ECS picture, then save states, fast mode and the manifest.

**Architecture:** Same shape as the code that exists: one chip crate per chip under `machines/amiga/crates/chips/` (`agnus`, `denise`, `paula`, `cia-8520`), glue in `crates/machines/amiga/src/` (`bus.rs` decodes, `custom.rs` is the register file and the per-colour-clock `chip_cycle`, `machine.rs` runs the CPU and advances the beam), host glue in `crates/plugins/amiga-machine-plugin`. Every behaviour is first a probe run in the PUAE reference (black box) and a fact row, then code; a register with no fact still stops the machine. Verification is the existing method: our own 68000 probe programs booted from an ADF in PUAE and in our machine, chip RAM compared byte for byte (`scenarios/run_probe.py`), pictures compared with `scenarios/compare_frame.py`.

**Tech Stack:** Rust workspace crates (`mc68000` core, `serde` state structs), `rcasm` for probe programs (68000), Python probe generators, PUAE through `rctools/scripts/capture_amiga_puae.py`.

**Spec:** `docs/superpowers/specs/2026-12-03-amiga-design.md` (sections 3, 4 slices 4-9, 5, 6, 7). This plan is that spec's slices 4 (sprites, collisions), 5, 6, 7, 8, 9 under the owner's wording "task 1-6" (2026-12-05). The A1200 tasks (AGA video, timing) get their own plan after this one, because they depend on its results.

## Global Constraints

- Clean room: reference emulators are black boxes; no source, table or comment copied from any of them. A fact is `[O]` observed by a probe, `[H]` from a named document (the online Amiga Hardware Reference Manual, `http://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node0000.html`), `[H?]` never coded. Every fact is a row of `machines/amiga/docs/hardware-facts.md`. New fact id letters (existing ones: A C P G M T B K D R X): **S** sprites and collisions, **Y** audio, **F** floppy, **I** input, clock and Kickstart 2.04, **V** picture modes, **Z** states and modes.
- A register or address with no fact stops the machine with a bounded report (`stop_with`). Do not store-and-ignore a register that changes memory or the picture.
- Never commit ROMs, goldens, disks (ADFs of games) or reference cores. Probes and generators are committed; their output is under `target/`.
- Commit messages end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; PR bodies end with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`. Push, PR and merge only when the owner says so; admin merge only for the named PR.
- Chat terse; code, docs and commits written normally. Edit CRLF files CRLF-aware. `cargo fmt --all` and `cargo clippy -p <crate> --all-targets -- -D warnings` before each commit; `cargo test -p amiga -p agnus -p denise -p paula -p cia-8520` passes at the end of every task.
- Probe conventions (machines/amiga/CLAUDE.md): OS off (`INTENA`, `DMACON` = $7FFF), results to chip RAM from `$40000`, big probes `.org $30000` loaded from sector 2; `rcasm` wants `dc.l`, explicit `.s`/`.w` branches, labels that do not look like registers; Kickstart leaves CIA timers running (stop them first).
- Stock hardware: A500 512 KiB chip + 1 MiB slow + 1 MiB fast, PAL default, 68000 bus-cycle exact core.
- Not in this plan (owner can add): CPU wait states from chip DMA slot contention (the CPU still runs at full speed on the chip bus; consequence recorded as a known gap in the manifest), copy-protected disks, IPF/DMS, hard disks.

## Review Focus

- A sprite that wraps the 8-bit vertical start/stop (VSTART > VSTOP, line 255 to 256 boundary, the V8 bit in SPRxCTL) must not draw forever or vanish: probe with start 250 stop 262 and start 0.
- A disk DMA started with the motor off, with no disk, with `DSKLEN` written once, or with length 0 must not hang the machine or write memory; a write to a write-protected disk must not change the ADF.
- An ADF that is not 901120 bytes (truncated, 80-track 1.76 MB) is refused with a message naming the size, not read past its end.
- Audio channel with period below 124 (hardware minimum) or length 0 (65536 words) and DMA turned off mid-sample must neither panic nor produce a division by zero.
- A key pressed and released between two frames, or ten keys at once, must reach the keyboard buffer in order (the 8520 SP register is one byte; the keyboard handshake must not drop a code).
- Interlace: switching LACE on and off mid-frame, odd vertical window start, canvas height changing between frames (host must accept a frame size change).
- A save state taken mid-disk-DMA or mid-blit, loaded into a fresh machine, continues identically.

---

### Task 1: Sprites and collisions

Owner's task 1 (spec slice 4's remainder). Sprites are DMA'd in on fixed colour-clock slots, drawn by Denise with priority against the playfields, and CLXDAT reports collisions.

**Files:**
- Create: `machines/amiga/crates/chips/agnus/src/sprite.rs` (sprite DMA sequencer)
- Create: `machines/amiga/crates/chips/denise/src/sprite.rs` (sprite shifters, attach, priority, collision)
- Modify: `agnus/src/lib.rs`, `denise/src/lib.rs` (modules, `Denise::colour_clock` combines playfield and sprites), `machines/amiga/src/bus.rs` (fields `sprites: SpriteDma`), `custom.rs` (registers `$120-$17E`, `$98` CLXCON, `$0E` CLXDAT, sprite slots in `chip_cycle`, remove the sprite stop in the shadow list)
- Create: `machines/amiga/scenarios/probes/p28_sprite_regs.s`, `p29_sprite_dma.s`, generator `scenarios/gen_sprite_probe.py`
- Test: `agnus/tests/sprite.rs`, `denise/tests/sprite.rs`, `machines/amiga/tests/sprites_vs_puae.rs`
- Modify: `machines/amiga/docs/hardware-facts.md` (rows S1...)

**Interfaces:**
- Produces: `agnus::sprite::SpriteDma` with `new()`, `write_pt(n: usize, hi: bool, v: u16)`, `start_frame()`, `slot(&mut self, vpos: u16, hpos: u16, enabled: bool, read: impl FnMut(u32) -> u16) -> Option<SpriteWord>` and `pub struct SpriteWord { pub sprite: u8, pub kind: SpriteWordKind, pub word: u16 }` (`kind`: `Pos`, `Ctl`, `DataA`, `DataB`).
- Produces: `denise::sprite::Sprites` with `write_pos(n, v)`, `write_ctl(n, v)`, `write_data(n, v)`, `write_datb(n, v)`, `armed(n) -> bool`, `pixel(&mut self, hpos_lores: i32) -> SpritePixel`, `clxcon: u16`, `clxdat_read(&mut self) -> u16` (reading clears the bits, as the reference does if probe S2 says so).
- Consumes: existing `Bus` fields, `ChipView`.

- [ ] **Step 1: Probe the register file and the sequencer in PUAE.** Write `p28_sprite_regs.s` (CPU writes `SPR0POS/CTL/DATA/DATB`, no DMA, bitplanes off, COLOR17-19 set; stores `CLXDAT` and `VPOSR` after each step; also writes SPRxCTL with the attach bit and V8/E8 bits) and `gen_sprite_probe.py` generating `p29_sprite_dma.s` (a sprite list in chip RAM: header, N data lines, terminator; sprite DMA on through DMACON bit 5; reads back the sprite pointers `SPRxPTH/L` after the frame, which show where the DMA stopped). Run both with `run_probe.py --model A500 --ks kick34005.A500` and record: the slot of each sprite word (the pointer after exactly one line at known `VHPOSR`), vertical compare (VSTART inclusive, VSTOP exclusive, with V8), when the list restarts (pointers reload at vertical blank), what a disarmed sprite shows. Expected: PUAE output captured in `target/amiga/p28*.puae.ram`. Write the facts as rows S1-S8 (`[O]`, probe named) before any code.
- [ ] **Step 2: Write the failing unit tests** `agnus/tests/sprite.rs`: `fn a_sprite_list_is_read_two_words_per_line_between_vstart_and_vstop()` (a list in a fake `ChipBus`; assert the words returned per line and the pointer after VSTOP), `fn the_pointers_reload_at_the_start_of_the_frame()`, `fn a_disabled_dma_reads_nothing_and_keeps_the_pointer()`, `fn vstart_greater_than_vstop_never_arms()`. Same for `denise/tests/sprite.rs`: `fn a_sprite_draws_16_pixels_at_its_horizontal_position()` (two-bit colour from DATA/DATB, colours 17-19 for sprite 0), `fn attached_pair_makes_four_bit_colours_from_16_up()`, `fn sprite_priority_follows_bplcon2()` (PF1/PF2 priority values 0-4), `fn collisions_set_the_clxdat_bits_selected_by_clxcon()` (sprite-sprite pairs 0-1, 2-3, 4-5, 6-7, sprite-playfield with plane enable and match bits). Run: `cargo test -p agnus -p denise` → FAIL (modules missing).
- [ ] **Step 3: Implement `agnus::sprite::SpriteDma`** per the S facts (slots, vertical compare, reload). One-line approach: a per-sprite state machine (`Idle`, `WaitStart`, `Data`, `Done`) advanced when the beam reaches the sprite's slot; slots are a fixed table from the facts.
- [ ] **Step 4: Implement `denise::sprite::Sprites`** and hook `Denise::colour_clock` so the playfield index and the sprite index are combined by BPLCON2 priority; `custom.rs`: route `$120-$17E`, `$98`, `$0E` and call `sprites.slot` in `chip_cycle` (inside the existing DMA enable check, `DMACON` bit `SPRITE`); CPU writes to `SPRxPOS/CTL/DATA` take effect immediately (fact from step 1).
- [ ] **Step 5: Run unit tests, then the machine test.** `machines/amiga/tests/sprites_vs_puae.rs` runs `p28`, `p29` and compares chip RAM with the stored PUAE dump the way `blitter_vs_puae.rs` does (skip with a message when the dump or `RC_KICKSTART` is missing). Expected: `cargo test -p agnus -p denise -p amiga` PASS. Compare a picture: `capture_amiga_puae.py ... --adf target/amiga/p29_sprite_dma.adf --png`, probe example `FRAMEOUT` → `compare_frame.py ours.ppm golden.png` reports 0 pixels differ.
- [ ] **Step 6: Kickstart 1.3 still equals PUAE** (S1 scenario) and the mouse pointer sprite is now drawn on the insert-disk screen only if the OS enables it (compare the frame; fix any regression). Commit: `amiga: sprites and collisions (facts S1-S8, probes p28-p29)`.

---

### Task 2: Paula audio

Owner's task 2 (spec slice 5). Four DMA channels, period, volume, pairing to left/right, attach modes (volume and period modulation), the audio interrupts and the A500's LED filter.

**Files:**
- Create: `machines/amiga/crates/chips/paula/src/audio.rs`
- Modify: `paula/src/lib.rs` (`pub mod audio`), `machines/amiga/src/bus.rs` (field `audio: paula::audio::Audio`), `custom.rs` (registers `$A0-$DA`, `$30-$32` UART, `ADKCON` use, audio slots in `chip_cycle`, remove them from the shadow list), `machine.rs` (`drain_audio(&mut self) -> Vec<i16>`), plugin `lib.rs` (`DrainAudio`, capability `Audio`)
- Create: `scenarios/probes/p30_audio_dma.s`, `p31_audio_tone.s`, `scenarios/gen_audio_probe.py`; tone analysis `scenarios/audio_features.py` (RMS and dominant tone, standard library only)
- Test: `paula/tests/audio.rs`, `machines/amiga/tests/audio_tone.rs`
- Modify: `hardware-facts.md` rows Y1...

**Interfaces:**
- Produces: `paula::audio::Audio` with `write_ptr(ch, hi, v)`, `write_len(ch, v)`, `write_per(ch, v)`, `write_vol(ch, v)`, `write_dat(ch, v)`, `set_dma(mask: u16)`, `set_adkcon(v: u16)`, `colour_clock(&mut self, read: impl FnMut(u32) -> u16) -> AudioEvents` (`events.irq: [bool; 4]`), `sample(&self) -> (i32, i32)` (left, right before filtering), `pub struct AudioEvents`.
- Produces: `Amiga::drain_audio(&mut self) -> Vec<i16>` (interleaved stereo at `machine::AUDIO_SAMPLE_RATE`, produced by averaging the per-colour-clock output over each output sample).
- Consumes: `Interrupts::raise(bit::AUD0..)`, chip RAM view.

- [ ] **Step 1: Probe PUAE.** `p30_audio_dma.s`: sets a channel's period/length/volume with DMA on, records the interrupt-request bit timing (`INTREQR` polled against `VHPOSR`) and `AUDxDAT` reads (write-only; record what they return), pointer after N periods, the length reload at wrap, manual (non-DMA) mode via writes to `AUDxDAT`, the attach modes (`ADKCON` bits 0-7). `p31_audio_tone.s`: a square tone in each channel at period 124, 200, 400 with volume 64, 32 and a 64-word table; run `capture_amiga_puae.py ... --audio-out` (add the flag in `libretro_run.py` use if the script lacks it; the PCE scripts already capture audio) and extract features with `audio_features.py`. Facts Y1-Y10: colour clocks per sample (period), first sample timing, the DMA request slots (the four channels' slot positions on the line, from the manual's DMA slot table and confirmed by pointer progress), interrupt timing, volume curve (64 levels, 0-63 steps, 64 = 63?), channel pairing (0,3 left; 1,2 right), what the LED filter does to a tone (`CIA-A PA1` clear = on) and its cut-off (measured from a sweep, an RC low-pass, stated as a measured one-pole figure).
- [ ] **Step 2: Write failing tests** `paula/tests/audio.rs`: `a_channel_plays_its_samples_at_the_period_rate()`, `the_length_register_reloads_the_pointer_at_the_end_of_the_block()` (and raises the interrupt), `length_zero_means_65536_words()`, `a_period_below_the_minimum_is_clamped()`, `volume_scales_the_sample_and_64_equals_full_scale_per_the_facts()`, `channels_0_and_3_go_left_1_and_2_right()`, `attached_channels_modulate_volume_and_period()`, `dma_off_in_the_middle_stops_the_channel_without_a_panic()`. Run: `cargo test -p paula` → FAIL.
- [ ] **Step 3: Implement `paula::audio`** per the Y facts (one state machine per channel: `Idle`, `FirstWord`, `Playing`; per-colour-clock counters; the reload of pointer/length latches at the facts' moments).
- [ ] **Step 4: Wire into `chip_cycle` and the machine.** The DMA word fetch uses the audio slots (4 slots on the line; they are fixed, take the table from the facts). `Amiga::drain_audio` resamples with a box filter over each output sample interval (accumulate per colour clock, divide at the boundary; no allocations in the hot path beyond the output vector). The plugin answers `DrainAudio` with `AudioPcm { channels: 2, sample_rate: AUDIO_SAMPLE_RATE, samples }`.
- [ ] **Step 5: Tone test.** `machines/amiga/tests/audio_tone.rs`: runs `p31`, computes RMS and dominant frequency with the same function as `audio_features.py`'s rule (implemented in the test), asserts both within the manifest's tolerance of the PUAE numbers recorded in the fact row (RMS within 2 %, tone within 1 %), and that the LED filter attenuates a 10 kHz tone like the measured figure.
- [ ] **Step 5b: UART** `SERDAT`/`SERPER`/`SERDATR` (`$30`, `$32`, `$18`): probe `p30b_uart.s` in PUAE (loopback is not wired; record the transmit-buffer-empty interrupt timing for a given `SERPER`, `SERDATR` bits, what `SERDAT` does with 9 data bits, the receive path with nothing connected); failing test `fn a_serial_byte_clears_tbe_after_the_period_the_serper_gives()`, `fn serdatr_reads_rxd_high_with_nothing_connected()`; implement `paula::serial::Uart`; the registers leave the shadow list; no host serial peer in this plan (option to log the bytes to a file, `serial_out`, like the Atari ST's, is the only sink and never overwrites without the owner's `overwrite_outputs`).
- [ ] **Step 6: Commit** `amiga: Paula audio (facts Y1-Y10, probes p30-p31)`.

---

### Task 3: Floppy

Owner's task 3 (spec slice 6). Read, MFM encode/decode, DMA, drive control, disk change, write, up to four drives, ADF/ADZ media through the host.

**Files:**
- Create: `machines/amiga/crates/machines/amiga/src/adf.rs` (ADF image, MFM track model), `src/diskdma.rs` (Paula's disk DMA and `DSKBYTR`, sync), modify `drive.rs` (per-drive state: inserted image, write protect, disk change flip-flop, index pulse, head position in the track, motor spin-up)
- Modify: `bus.rs` (fields), `custom.rs` (`$20-$26`, `$1A`, `$7E` `DSKSYNC`, `$9E` ADKCON bits for disk, replace the `disk_len` stub), `machine.rs` (`insert_disk(unit, bytes) -> Result<(), String>`, `eject(unit)`, `take_disk(unit) -> Option<Vec<u8>>` for dirty export), CIA-B FLAG (index) and CIA-A PA2-PA5 (already) in `bus.rs`
- Modify: plugin: options `floppy0`-`floppy3` (File), media kind for a disk dropped on the window, dirty export like the Atari ST's `--disk-save` (copy its pattern from `machines/atari/crates/plugins/atari-st-machine-plugin`, read it first)
- Create probes `p32_disk_read.s`, `p33_disk_write.s`, `p34_disk_timing.s`; `scenarios/make_test_adf.py` (a boot ADF with a bootblock that loads a hunk made by `rcasm`; `make_probe_adf.py` already makes boot disks)
- Test: `src/adf.rs` unit tests, `tests/disk.rs`

**Interfaces:**
- Produces: `adf::Adf { pub fn from_bytes(bytes: Vec<u8>) -> Result<Adf, String>; pub fn mfm_track(&self, cyl: u8, side: u8) -> Vec<u16>; pub fn write_track(&mut self, cyl: u8, side: u8, words: &[u16]) -> Result<WriteReport, String>; pub fn bytes(&self) -> &[u8]; pub dirty: bool }`, `pub struct WriteReport { pub sectors_written: u8, pub sectors_bad: u8 }`.
- Produces: `Drives::insert(unit: usize, adf: Adf)`, `Drives::eject(unit)`, `Drives::read_word(&mut self, unit, track_word_pos) -> u16`, `Drives::index_pulse(&self) -> bool`.
- Produces: `Amiga::insert_disk(&mut self, unit: usize, bytes: Vec<u8>) -> Result<(), String>` (refuses anything but 901120 bytes, naming the size; `.adz` is unzipped by the plugin).

- [ ] **Step 1: Probe PUAE** (disk in DF0): `p32_disk_read.s` reads track 0 with `DSKSYNC=$4489`, WORDSYNC, `DSKLEN` twice with DMAEN, polls `DSKBLK` and `INTREQR`, records the first 64 words of the buffer, the `DSKBYTR` values (bit 15 data ready, bit 14 DMA enable, bit 13 write, bit 12 word equals sync) across a few reads, and the number of colour clocks from the second `DSKLEN` write to the `DSKBLK` interrupt for lengths 1, 2, 100, `$1900` (this gives the word rate; expected near one word per 113 colour clocks, to be measured); `p34_disk_timing.s` measures the index pulse period (CIA-B FLAG, `ICR` bit 4) and time from motor on to /RDY (CIA-A PA5); `p33_disk_write.s` writes a track from a buffer with `DSKLEN` bit 14 (write) and reads it back. Facts F1-F14: MFM format (sector header, `$4489` sync words, odd/even bit split, checksum, gap), track length in words (index to index), rotation 200 ms, word rate, spin-up time, `DSKBYTR` bit semantics, what `DSKLEN` written once does, disk change behaviour (the /CHNG line clears after a step with a disk inserted), write-protect, what happens with the motor off.
- [ ] **Step 2: Failing tests** in `adf.rs`: `fn an_adf_of_the_wrong_size_is_refused_with_its_size()`, `fn mfm_track_has_11_sectors_each_starting_with_two_4489_syncs()`, `fn decoding_an_encoded_track_gives_the_adf_back()` (property: for 5 random disks, encode then decode equals the image), `fn a_bad_header_checksum_is_counted_not_written()`. In `tests/disk.rs`: `fn dskbytr_reports_sync_and_data_ready()`, `fn dma_with_one_dsklen_write_does_not_start()`, `fn length_zero_does_not_hang_or_write()`, `fn a_write_to_a_write_protected_disk_changes_nothing()`, `fn eject_sets_disk_change_and_a_step_clears_it_with_a_disk()`. Run `cargo test -p amiga` → FAIL.
- [ ] **Step 3: Implement `adf.rs`** (encode/decode per the F facts; tracks encoded lazily and cached until written).
- [ ] **Step 4: Implement `diskdma.rs` and `drive.rs` changes**: DMA proceeds one word per `WORD_CLOCKS` colour clocks (value from the fact, a constant with the row id in its comment) from the rotating track position; the position follows the beam clock so the index pulse period matches F facts; sync detection with WORDSYNC; `DSKBLK` interrupt at the end; write DMA decodes through `Adf::write_track` at the end of the DMA.
- [ ] **Step 5: Wire the registers and CIA lines**, replace the `disk_len` stub and the `DSKBYTR` constant; remove the disk lines from the stop list. Run `p32`/`p33`/`p34` against PUAE with `--ours` (the probe example takes `ADF`, already used): chip RAM equal for the data and within the facts' tolerance for the timings (put the tolerance in the test).
- [ ] **Step 6: Boot a real Kickstart from a disk.** `make_test_adf.py` makes a bootable ADF (boot block loads a hunk made by `rcasm -f hunk`... if `rcasm` lacks hunk output use the tools' existing `rcdisk`/`rc-amiga` crates to write OFS) that prints through `graphics.library`-free code (writes colour bars via the copper). Add to `machines/amiga/amiga-500.manifest.toml` a scenario `S3-boot-adf` (frames from a run, golden from PUAE, pinned by hash, compare with the S1 rule).
- [ ] **Step 7: Host options and media.** Plugin options `floppy0..3`; `.adz` unzipped (the workspace has flate support; search `flate2` or the `chd` crate's deflate before adding a dependency, ask before adding one); dirty export through the same hook the Atari ST uses; `eject`/`insert` commands answer `MachineResponse::Ack`. Unit test in the plugin crate: option parse of a wrong-size file gives the size in the error.
- [ ] **Step 8: One RomM game boots.** Ask the owner for the id of one boot-to-title game (or take the first entry of RomM platform `amiga` id 8 with a title screen); run it headless with `--floppy0`, 3000 frames; compare the screenshot with PUAE's (similarity). A mismatch gets a fact and a fix, or a known-gap row with evidence. Commit: `amiga: floppy, ADF read/write, drive control (facts F1-F14, probes p32-p34)`.

---

### Task 4: Input, clock, NTSC, Kickstart 2.04, memory check

Owner's task 4 (spec slice 7).

**Files:**
- Create: `src/keyboard.rs` (CIA-A serial keyboard protocol), `src/rtc.rs` (RP5C01 at `$DC0000`), `assets/keymaps/us-amiga.toml` plus the builtin-keymap registration in `apps/retroclawd/src/builtin_keymaps.rs`, `scenarios/probes/p35_keyboard.s`, `p36_mouse_joy.s`, `p37_rtc.s`, `p38_ntsc_beam.s`
- Modify: `bus.rs`, `custom.rs` (`$0A JOY0DAT`, `$0C JOY1DAT`, `$12/$14 POT0DAT/POT1DAT`, `$16 POTGOR`, `$34 POTGO`, `$36 JOYTEST`), `machine.rs` (`key_event`, `mouse_move`, `mouse_button`, `joystick`, `set_rtc_time`), `agnus/src/beam.rs` (NTSC lines/clock, already `Region`), `config.rs`, plugin (`KeyEvent`, `MouseMotion`, `MouseButton`, `AxisEvent`, options `region`, `rtc_time`, `kickstart` selection; profile `key_names`; `--region ntsc`), `firmware.toml` (2.04 entry, regenerate `docs/firmware-registry.toml` with `rctools/scripts/firmware_registry.py`)
- Test: `tests/input.rs`, `tests/rtc.rs`, `tests/ntsc.rs`

**Interfaces:**
- Produces: `Keyboard { pub fn push(&mut self, code: u8, down: bool); pub fn next_byte(&mut self, handshake: bool) -> Option<u8> }` (queue of at most 10 codes as a fixed ring; overflow drops the newest and sets nothing, per the fact), `Amiga::key_event(&mut self, raw: u8, down: bool)`, `Amiga::mouse_move(&mut self, dx: i32, dy: i32)`, `Amiga::mouse_button(&mut self, button: u8, down: bool)`, `Amiga::joystick(&mut self, port: u8, bits: JoyBits)`, `Amiga::set_rtc_time(&mut self, unix: i64)`.
- Consumes: `Cia::write`/`Cia::read` serial registers (`SDR`, `CRA` bit 6), Task 1 sprites (the mouse pointer).

- [ ] **Step 1: Probe PUAE** keyboard (the power-up code sequence on the serial line, the handshake pulse length, key code encoding `~code` rotated left, up/down bit 7, the reset warning, buffer overflow `$FA`, the self-test), mouse (counter wrap, `JOY0DAT` format, left button on `PA6`, right on `POTGOR` bit 10, middle bit 8), joystick (`JOY1DAT` bits and the XOR decode, fire on `PA7`), RTC registers and the "no clock" read of Kickstart 1.3 (how `battclock.resource` reads absent hardware), NTSC beam (262/263 lines, 227 colour clocks, 7.159090 MHz = 14.31818/2 for the CPU, frame length in clocks), Kickstart 2.04 reaching its screen (fact I1-I20). Input is injected in PUAE by libretro joypad/keyboard calls (`libretro_run.py` input options) or inferred from a program that reads the registers; where the reference cannot be driven, the probe records only the protocol side (what our program reads when idle) and the keyboard protocol is covered by facts `[H]` from the manual (`Keyboard` chapter) with the known gap noted.
- [ ] **Step 2: Failing tests** `tests/input.rs`: `a_key_goes_to_sdr_and_raises_the_ports_interrupt()`, `ten_keys_at_once_arrive_in_order()` (assert the order and that none is lost until the buffer limit from the facts), `no_handshake_holds_the_next_code()`, `mouse_motion_wraps_the_8_bit_counters_and_reads_like_the_probe()`, `a_joystick_direction_decodes_through_the_xor_rule()`, `the_right_button_reads_in_potgor_bit_10()`; `tests/rtc.rs`: `the_clock_reads_back_the_set_time()`, `the_clock_is_absent_unless_the_option_is_given_or_the_facts_say_otherwise()`; `tests/ntsc.rs`: `an_ntsc_frame_is_262_or_263_lines_and_the_cpu_clock_is_7159090()`. Run → FAIL.
- [ ] **Step 3: Implement keyboard, mouse, joystick, RTC** per the I facts; routes: `JOY0DAT`/`JOY1DAT` counters, CIA-A `PRA` input mixing (the existing `set_port_inputs` call in `bus.rs`), `POTGOR` (the existing `potgor()` plus the buttons), `$DC0000` decode as `Target::Rtc`.
- [ ] **Step 4: NTSC** : `Region::Ntsc` in `Beam` already exists in `agnus`; add the clock, the frame clocks to the plugin metadata (`frame_rate`), `--region ntsc` accepted (remove the "only PAL" error), canvas geometry for NTSC from the facts (the reference's canvas, fact D-style row V... in this task: row I).
- [ ] **Step 5: Kickstart 2.04**: boot it (`--firmware auto` entry; `firmware.toml` row; registry regeneration; the existing unit test that fails on a missing hash proves it). Run to the 2.04 screen at 400 frames; compare with PUAE (S1 rule). Every stop with "no fact row yet" becomes a probe and a fact; do not store-and-ignore. Memory check: the `amiga-500` memory list printed by 2.04's ROM (the `AvailMem` display on the screen is not shown; use a probe reading `ExecBase->MemList` via `$4` and compare with PUAE: `p39_memlist.s`).
- [ ] **Step 6: Host wiring**: plugin key names for the raw code table (`profile.key_names`), `us-amiga.toml` keymap (US positions, shifted keys by the symbolic layout as `us-c64.toml` does, read it first), joystick `Joy1*`/`Joy2*` keys, mouse capture. A scripted run `--at 300:key_down=A` types into a program (a probe program echoing the raw code to chip RAM is the S2 scenario).
- [ ] **Step 7: Commit** `amiga: keyboard, mouse, joystick, RTC, NTSC, Kickstart 2.04 (facts I1-I20, probes p35-p39)`.

---

### Task 5: Picture modes, ECS

Owner's task 5 (spec slice 8). Today hires is drawn as doubled lores, dual playfield (`DBLPF`) and HAM are not implemented, EHB exists, interlace and ECS registers are not handled. Facts V1...

**Files:**
- Modify: `denise/src/lib.rs` (true hires pixel stream at 2 pixels per colour clock... per the V facts, dual playfield with priority and the two colour sets, HAM, EHB check, BPLCON2 PF2PRI, scroll for hires), split a new `denise/src/playfield.rs` if the file passes 500 lines
- Modify: `agnus/src/bitplane.rs` (hires fetch groups already exist; interlace: modulo lines, `LOF` and `VPOSR` bit 15 toggling, the extra line), `agnus/src/beam.rs` (long and short frames), `custom.rs` (`$1E4 DIWHIGH`, `$1C0-$1DE` ECS beam registers on `amiga-500plus`, `$1DC BEAMCON0`, `BPLCON0` bits LACE, SHRES), `config.rs` (`Model::A500Plus`? or a flag `ecs: bool`, `chip_kib` 512 or 1024 on ECS), `machine.rs` (canvas up to 720x568 when interlaced; `frame_size()`), plugin (`amiga-500plus` id, `interlace_output` option `weave|field` as the Genesis does, canvas changes)
- Create probes `p40_hires.s`, `p41_dualpf.s`, `p42_ham.s`, `p43_ehb.s`, `p44_interlace.s`, `p45_ecs.s`, generator `scenarios/gen_picture_probe.py` (bitplane data patterns), `scenarios/compare_frame.py` gets `--ppm-size` check if sizes differ
- Test: `denise/tests/modes.rs`, `tests/picture_vs_puae.rs`

**Interfaces:**
- Produces: `Amiga::frame_size(&self) -> (usize, usize)` (the canvas can change between frames; the plugin's `RenderFrame` already carries width and height), `Config::a500_plus(kickstart)` (ECS Agnus and Denise, 1 MiB chip), plugin machine id `amiga-500plus`.
- Consumes: Task 1 sprite pixel for priority; `Denise::colour_clock` signature may change to return per-pixel `(playfield_index, sprite_index)` internally.

- [ ] **Step 1: Probe PUAE** with pictures: each probe sets a copper-less static screen (bitplane data patterns from the generator: gradients, diagonal lines, single-pixel columns), runs in PUAE with `--png` and ours with `FRAMEOUT`. Facts V1-V16: hires pixel positions (the shift-register start relative to DDFSTRT, 4 hires pixels per colour clock), dual playfield colour mapping (PF1 colours 0-7, PF2 8-15) and priority, `PF2PRI`, HAM control bits and the modify rule, EHB halving, interlace field timing (`LOF`, which field draws which lines, PAL 625 lines), ECS `DIWHIGH` and BEAMCON0 PAL/NTSC bit, 1 MiB chip decode (fact on mirror), `SHRES` (if the A500+ ECS Denise supports it and PUAE shows it, else record as not supported). Write the rows before code.
- [ ] **Step 2: Failing tests** `denise/tests/modes.rs`: `hires_places_four_pixels_per_colour_clock_from_the_ddf_start()`, `dual_playfield_maps_odd_planes_to_playfield_one_and_even_to_two()`, `playfield_two_in_front_when_pf2pri_is_set()`, `ham_modifies_one_channel_per_pixel_and_holds_the_rest()` (HAM6 control codes 00 base colour, 01 blue, 10 red, 11 green), `ehb_halves_the_base_colour_for_index_32_to_63()`, `scroll_works_in_hires_with_the_fact_s_step()`. Machine-level: `tests/picture_vs_puae.rs` runs each probe and calls the comparison rule (max difference per channel, count of differing pixels 0). Run → FAIL.
- [ ] **Step 3: Implement Denise modes** (hires stream; dual playfield; HAM; keep EHB; sprites in front/behind per BPLCON2 already from Task 1) and Agnus interlace; `Amiga::frame` produces a 720x(287 or 574) canvas; weave option interleaves the two fields (a full-height canvas) or `field` option draws only the current field.
- [ ] **Step 4: ECS**: `Config::a500_plus`, `amiga-500plus` id in the plugin, `DIWHIGH` and `BEAMCON0` per the V facts; the chip RAM size `chip_ram` option accepts 1024 on the plus only (`validate_with` message names the model).
- [ ] **Step 5: Kickstart screens and a sweep**: S1 for 1.3 and 2.04 still equal PUAE (regression), then run each ADF of the RomM `amiga` platform for 1500 frames headless, compare with PUAE's screenshot at the same frame by similarity; write the results (pass/known gap/needs more than stock hardware) into `machines/amiga/docs/sweep-a500.md`; do not weaken a tolerance; each difference becomes a probe and a fact or a known gap with evidence.
- [ ] **Step 6: Commit** `amiga: hires, dual playfield, HAM, EHB, interlace, ECS and amiga-500plus (facts V1-V16, probes p40-p45)`.

---

### Task 6: Save states, fast mode, fuzz, manifest

Owner's task 6 (spec slice 9). The A500 exit table.

**Files:**
- Create: `crates/machines/amiga/src/state.rs` (RCST envelope: id, schema, Kickstart and chip identity checks, CRC, 64 MiB cap, bincode payload, pattern of `machines/atari/crates/machines/atari-st/src/state.rs`, read it first), `fuzz/` targets (pattern of the Atari ST fuzz targets), `scenarios/sweep.py` (boot all RomM ADFs; pattern of `machines/nec/scenarios/sweep.py`), `scenarios/build.sh` (test media), `scenarios/capture_amiga_goldens.py` wrapper if `capture_amiga_puae.py` lacks the options
- Modify: `bus.rs`/`machine.rs` (`Serialize`/`Deserialize` on every field, `save_state() -> Vec<u8>`, `load_state(&[u8]) -> Result<(), String>`), the plugin (`SaveState`, `LoadState` commands, option `execution_mode` through `plugin_api::ExecutionMode::option`, like the Atari 8-bit plugin), `machines/amiga/amiga-500.manifest.toml`, `docs/benchmarks.md`, `machines/amiga/CLAUDE.md` and the root `CLAUDE.md` Amiga section, `docs/firmware.md` if needed
- Test: `tests/state.rs`, `tests/fast_mode.rs`

**Interfaces:**
- Produces: `Amiga::save_state(&self) -> Vec<u8>`, `Amiga::load_state(&mut self, bytes: &[u8]) -> Result<(), String>` (checks magic, schema, Kickstart SHA-1, chip size, CRC; refuses with a message naming the mismatch), `Config::execution: Execution { Accurate, Fast }`.
- Fast mode definition (a proposal, recorded in the facts as Z1): blits complete at once, floppy DMA completes at the DMA start (the word rate is not simulated), audio is unchanged. Everything else is unchanged; an audio or timing-sensitive disk may therefore differ, and `accurate` is the default.

- [ ] **Step 1: Failing tests** `tests/state.rs`: `a_state_round_trip_continues_identically()` (run 120 frames, save, run 60 more and keep the chip RAM CRC and frame CRC; fresh machine, load, run 60, compare), `a_state_taken_in_the_middle_of_a_disk_dma_and_a_blit_resumes()`, `a_state_of_another_kickstart_is_refused_by_name()`, `a_corrupt_state_is_refused_not_a_panic()` (flip each of 50 random bytes; the loader returns `Err` or a state that passes the CRC only when untouched), `reset_returns_to_the_power_on_state()`; `tests/fast_mode.rs`: `both_modes_boot_kickstart_13_to_the_same_screen()`. Run → FAIL.
- [ ] **Step 2: Implement state** (derive `Serialize`/`Deserialize` on the structs that lack them: `Bus`, `Drives`, `Adf` (the image is part of the state; a clean disk stays the user's file as the Atari ST does: store a hash and require the same image on load; read how `st-floppy` does it), `Keyboard`, `Audio`, `Sprites`, plus the CPU registers through the core's own state accessor: check `mc68000::Cpu` for `Serialize` and add a `CpuState` snapshot in `retroclawd-core` only if missing, and then report it as a core change to the owner before touching that repository).
- [ ] **Step 3: Fast mode and options** per the Z1 definition; plugin option `execution_mode`; metadata declares both.
- [ ] **Step 4: Fuzz and sweep**: fuzz targets (`state_load`, `adf_from_bytes`, `custom_write_sequence`) run 60 s each with no finding (record the commands and results in the commit message); `sweep.py` over the RomM ADFs reports per disk: boots to a stable picture or not, panics (none allowed), time per frame.
- [ ] **Step 5: Manifest** `amiga-500.manifest.toml` scenarios with goldens pinned by hash from PUAE or ours as the playbook says: S1 (1.3 and 2.04, similarity), S2 (typed input reaches a probe program, exact), S3 (boot ADF, screenshot), S4 (audio tone, RMS and tone), S5 (state round trip), S6 (frame length PAL and NTSC), S7 (none: no hardware test ROM shipped; the free Amiga Test Kit only after its licence is read, a separate decision), plus the probes p-series as `memory` scenarios. Benchmarks in `docs/benchmarks.md` (accurate and fast, real-time multiple). Run `rc-scenarios run machines/amiga/amiga-500.manifest.toml`: all pass or are `known-gap` with evidence.
- [ ] **Step 6: Docs and the exit table**: update `machines/amiga/CLAUDE.md`, the root `CLAUDE.md` Amiga section, `questions.md` (what the owner must check), and the spec's Status line; list what is known-gap. Commit: `amiga: save states, fast mode, fuzz, sweep, manifest; A500 exit table`.

---

## Self-review

- Spec coverage (slices 4-9): sprites and collisions (Task 1), Paula audio including the UART? the UART (spec slice 5) is Task 2 step 5b. Interlace/weave and `amiga-500plus` are in Task 5. `region` is in Task 4. Four drives are in Task 3 (options `floppy0..3`; probes use DF0 and, where PUAE allows, DF1).
- Task order: 1 (sprites) before 4 (mouse pointer) and 5 (priority); 3 (floppy) before 4's Kickstart 2.04 disk screen and 5's sweep; 6 last, because state covers every earlier field.
- Types: `SpriteDma::slot` and `Sprites::pixel` are used in Task 1 only; Task 5 consumes `Sprites::pixel`'s index. `Audio::colour_clock` and `Amiga::drain_audio` are named once. `Amiga::insert_disk` consistent in Tasks 3 and 6.

