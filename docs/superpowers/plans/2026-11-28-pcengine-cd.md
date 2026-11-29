# PC Engine CD-ROM² / Super CD-ROM² Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `pcengine-cd` machine that boots the five System Cards and runs Hyper Dyne SideArms Special and Space Fantasy Zone from CHD, cue/bin or ISO, matching Beetle PCE Fast.

**Architecture:** The CD unit is a module `cd` inside the existing `pcengine` machine crate. It hangs on the hardware page (`$1800-$18FF`), the CD/Super RAM banks and the IRQ2 line through `Hw.cd: Option<Box<CdUnit>>`, so the HuCard path is unchanged when it is `None`. The disc reader moves from the Sega family to `shared/crates/formats/disc`. The NEC plugin gains a second profile, `pcengine-cd`.

**Tech Stack:** Rust 2024, `#![forbid(unsafe_code)]`, serde/bincode save states, `rc-chd` via the `disc` crate, Python scripts in `machines/nec/scenarios` and `rctools/scripts/libretro_run.py`, `rcld`/`rcasm` for HuC6280 test code.

**Spec:** `docs/superpowers/specs/2026-11-28-pcengine-cd-design.md`

## Global Constraints

- Clean room: Beetle PCE Fast / Beetle PCE are black boxes; no source, table or constant copied from any emulator.
- Every hardware fact coded is a row of `machines/nec/docs/hardware-facts.md`, letter **D** (D1, D2, ...), tagged `[H]` (named document) or `[O]` (measured on our own test disc in the reference). A claim from memory alone (`[H?]`) is never coded; an unsourced register access stops the machine with a bounded report.
- Never commit ROMs, System Cards, discs, goldens or test-disc images; never `git add -A` without checking.
- `#![forbid(unsafe_code)]` in every crate touched.
- No floating point in timing; audio resampling in integer or fixed-point steps.
- Commits end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.
- Branch `pcengine-cd` off `master`; one PR at the end unless the owner asks earlier. No merge without the owner's word.
- The HuCard sweep stays 83 of 84 and `pcengine.manifest.toml` 17/17; `segacd.manifest.toml` 11/11.
- Options of `pcengine-cd`: `disc` (required), `rom_syscard`, `system_card` = `1|2|3` (default `3`), `console` = `pce|tg16`, `backup_ram` (default `saves/pcengine-cd-backup.bin`), `multitap`.
- Firmware SHA-1s (RomM): syscard1 `a39a66da7de6ba94ab84d04eef7afeec7d4ee66a`, syscard2 `88da02e2503f7c32810f5d93a34849d470742b6d`, syscard2u `2bea3dac98f84b2f2f469fa77ea720b8770d598d`, syscard3 `79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c`, syscard3u `d02611d99921986147c753df14c7349b31d71950`.
- Test media: `D:\chd\Space Fantasy Zone (Japan).chd` (SHA-1 `16a3f305...`), `D:\chd\Hyper Dyne SideArms Special (Japan).chd` (`971cd805...`), or RomM 8780/8781 once the owner has replaced them. Reference runs press RUN at frame 400 (`400 start` / `410 -`).

## Review Focus

1. **A disc that is missing, unreadable, or not a CD image.** Expect a one-line error naming the file, never a panic. Test in Task 5.
2. **A Super CD-ROM² game run with `system_card=1` or `2`.** Expect the card's own refusal screen, as the reference shows; the machine must not stop. Ignored test in Task 7.
3. **`system_card=1` with `console=tg16`.** Expect an error naming the valid choices. Test in Task 5.
4. **A drive command naming a sector past the lead-out, or an unknown command byte.** Expect the drive to report an error status / sense, never a panic or a hang. Test in Task 7.
5. **Loading a save state made with another disc or another System Card.** Expect a refusal naming the mismatch. Test in Task 10.

---

### Task 1: Branch, design doc and the reference runner fixes

**Files:**
- Modify: `rctools/scripts/libretro_run.py` (a silent log interface, printed with `RC_TRACE_ENV`; the declared-defaults change is dropped, see the ledger)
- Add: `docs/superpowers/specs/2026-11-28-pcengine-cd-design.md`, this plan

- [ ] **Step 1:** `git stash` the script change, `git checkout master && git pull && git checkout -b pcengine-cd`, `git stash pop`.
- [ ] **Step 2:** Verify: `python rctools/scripts/libretro_run.py <RA>/cores/mednafen_pce_fast_libretro.dll "D:/chd/Space Fantasy Zone (Japan).chd" --system-dir <RA>/system --input run.txt --frames 1500 --out-frame sfz.png` exits 0, and the picture is the game's high-score screen (not LOAD ERROR). Also check that a HuCard run (`romm:7161` file from the cache) still gives the same picture as before.
- [ ] **Step 3:** Commit: `rctools: libretro_run loads CD images (log interface, declared option defaults); PC Engine CD design and plan`.

### Task 2: The disc reader moves to `shared/`

**Files:**
- Move: `machines/sega/crates/formats/disc` → `shared/crates/formats/disc` (`git mv`)
- Modify: root `Cargo.toml` (workspace member path), `machines/sega/crates/machines/segacd/Cargo.toml:16`, `machines/sega/crates/plugins/sega-machine-plugin/Cargo.toml:18` (`path = "../../../../../shared/crates/formats/disc"`), root `CLAUDE.md` layout row for `shared/`, `machines/sega/CLAUDE.md` crate list
- Test: `shared/crates/formats/disc/src/disc.rs` tests

**Interfaces:**
- Produces: crate `disc` (unchanged API): `Disc::open(&Path) -> Result<Disc, DiscError>`, `tracks()`, `lead_out()`, `Disc::msf(lba)`, `read_raw(lba, &mut [u8; 2352])`, `read_user(lba, &mut [u8; 2048])`; `Track { pregap_lba, .. }`.

- [ ] **Step 1: Write the failing test** `a_pregap_command_before_index_00_puts_the_track_after_both` in `disc.rs`: a generated bin of 400 frames and the cue `TRACK 01 AUDIO / INDEX 01 00:00:00 / TRACK 02 MODE1/2352 / PREGAP 00:02:00 / INDEX 00 00:01:00 / INDEX 01 00:02:00 / TRACK 03 AUDIO / PREGAP 00:02:00 / INDEX 01 00:04:00`. Assert track 2's start LBA is `150 + 150 = 300` frames after track 1's start (75 file frames of track 1 + 150 PREGAP + 75 INDEX 00 frames), its `pregap_lba` is 75, and `read_raw` at track 2's start returns the file's frame 150. (It may already pass; the design found the reader places this right. If it passes, keep it as the guard.)
- [ ] **Step 2:** `git mv`, fix the three paths, `cargo build --workspace --features debug`.
- [ ] **Step 3:** Run `cargo test -p disc -p segacd -p sega-machine-plugin`: PASS.
- [ ] **Step 4:** Run the Mega-CD manifest (`RETROCLAWD_BIN=target/release/rcdd ... rc-scenarios run machines/sega/segacd.manifest.toml`): 11 pass.
- [ ] **Step 5:** Commit `disc: move the CD image reader to shared/ for the PC Engine CD`.

### Task 3: Source the boot facts

**Files:**
- Modify: `machines/nec/docs/hardware-facts.md` (new section "CD unit", rows D1...)
- Create: `machines/nec/scenarios/cards/cdregs.asm` + `.toml` (a HuCard test card that reads `$1800-$18FF` and the RAM banks with no disc and stores what it reads in RAM)

What has to be sourced before Task 4: the System Card's banks (`$00-$3F` as a HuCard); the CD-ROM² RAM (64 KB) and Super System Card RAM (192 KB) bank numbers; the register map of `$1800-$180F` and the signature at `$18C0-$18C7` with read values after reset; the joypad port bits that say a CD unit is attached (`io_read` bits 4-5 today read "none"); which interrupt line the CD unit uses and its mask/status bits; the backup RAM unlock (`$1807`) and lock (`$1803` read) in the CD unit.

- [ ] **Step 1:** Search the sources the spec names (NEC/Hudson CD-ROM² hardware documents, the homebrew community's CD hardware notes, the MSM5205 data sheet). Record each fact with its source as an `[H]` row.
- [ ] **Step 2:** Facts left without a document: run the `cdregs` card in Beetle PCE Fast and Beetle PCE with a System Card plugged in as the CD unit's host (`libretro_run.py ... --ram-at`), record what both read as `[O]` rows. Where the two cores disagree, the row says so, and documentation decides.
- [ ] **Step 3:** Commit `nec docs: CD unit facts for the boot (D1-Dn) and the cdregs card`.

### Task 4: The CD unit on the bus

**Files:**
- Create: `machines/nec/crates/machines/pcengine/src/cd/mod.rs`
- Modify: `machines/nec/crates/machines/pcengine/src/lib.rs` (`Hw.cd`, `SysBus` read/write for the RAM banks, `hw_read`/`hw_write` page 6, `io_read` attach bits, `irq_request` IRQ2, `advance` calls `cd.run`), `machines/nec/crates/machines/pcengine/Cargo.toml` (`disc = { path = "../../../../../shared/crates/formats/disc" }`)

**Interfaces:**
- Produces:
  - `pub enum SystemCard { One, Two, Three }` with `pub fn from_option(s: &str) -> Result<Self, String>` and `pub fn extra_ram(self) -> usize` (0 for One/Two, 192 KB for Three per Task 3's fact).
  - `pub struct CdUnit` (Serialize/Deserialize, disc field `#[serde(skip)]`): `pub fn new(disc: disc::Disc, card: SystemCard) -> Self`, `pub fn read(&mut self, offset: u16) -> u8`, `pub fn write(&mut self, offset: u16, v: u8)`, `pub fn irq(&self) -> bool`, `pub fn run(&mut self, master: u32)`, `pub fn ram(&mut self, bank: u8) -> Option<&mut [u8]>` (the 8 KB of a CD or Super RAM bank).
  - `PcEngine::from_cd(syscard: Vec<u8>, disc: disc::Disc, console: Console, card: SystemCard) -> Result<Self, String>`.
  - `pub fn cd(&self) -> Option<&CdUnit>`.

- [ ] **Step 1: Write the failing tests** in `cd/mod.rs`, from Task 3's rows: `the_cd_ram_banks_hold_what_is_written` (write/read every bank Task 3 lists; banks outside read `$FF`), `the_super_ram_is_there_only_with_card_3`, `the_registers_read_their_reset_values` (table from the D rows), `the_joypad_port_reports_the_cd_unit`, `a_register_without_a_fact_stops_the_machine` (the bounded-report path the HuCard machine uses).
- [ ] **Step 2:** Run `cargo test -p pcengine cd::`: FAIL (module missing).
- [ ] **Step 3:** Implement `cd/mod.rs` and the `lib.rs` hooks. The drive is idle (always "not busy", no data); `run` only counts clocks.
- [ ] **Step 4:** Run `cargo test -p pcengine`: all pass, including the HuCard tests.
- [ ] **Step 5:** Extend `examples/probe.rs`: env `DISC` (path) and `SYSCARD` (path), `SYSTEM_CARD` (1/2/3); with `DISC` set it builds `from_cd`.
- [ ] **Step 6:** Ignored test `the_system_card_shows_its_title` (env `RC_SYSCARD`, `RC_DISC`): 300 frames, compare with a reference picture given by env `RC_SYSCARD_REF` by the sweep rule (mean difference ≤ 8). Run it for syscard3: PASS.
- [ ] **Step 7:** Run the HuCard sweep (`python machines/nec/scenarios/sweep.py --step 5`): 83 of 84 unchanged.
- [ ] **Step 8:** Commit `pcengine: the CD unit's RAM and registers on the bus; the System Card boots`.

### Task 5: The `pcengine-cd` profile, options and firmware

**Files:**
- Modify: `machines/nec/crates/plugins/pcengine-machine-plugin/src/lib.rs` (second profile, `create_machine` branch on `machine_id`), `machines/nec/firmware.toml` (five `[[rom]]` entries, `machines = ["pcengine-cd"]`, `option = "rom_syscard"`, `when = { system_card = "...", console = "..." }`), possibly `apps/retroclawd/src/firmware.rs` (see Step 4)

**Interfaces:**
- Consumes: `PcEngine::from_cd`, `SystemCard::from_option`, `disc::Disc::open`.
- Produces: machine id `pcengine-cd`; `const CD_MACHINE_ID: &str = "pcengine-cd"`; default backup file `saves/pcengine-cd-backup.bin`.

- [ ] **Step 1: Write the failing tests** in the plugin: `the_cd_profile_names_its_options` (keys `disc` required, `rom_syscard`, `system_card` default `3`, `console`, `backup_ram`, `multitap`), `card_1_on_a_turbografx_is_refused` (error text contains `system_card` and `1` and `tg16`), `a_missing_disc_is_named_in_the_error` (path in the message), `a_file_that_is_not_a_cd_image_is_refused` (a 100-byte `.iso`: error, no panic), `an_unknown_system_card_is_accepted_with_a_warning` (262144 zero bytes: machine created, warning names the known hashes), `a_card_of_the_wrong_size_is_refused`.
- [ ] **Step 2:** Run `cargo test -p pcengine-machine-plugin-impl`: FAIL.
- [ ] **Step 3:** Implement the profile and `create_machine` for `pcengine-cd`; backup RAM as on `pcengine` with the new default file.
- [ ] **Step 4:** Firmware: add the entries. Test in `apps/retroclawd/src/firmware.rs` `the_system_card_follows_system_card_and_console`: with no `system_card` given and `console=pce`, syscard3 is picked; `tg16` gives syscard3u; `system_card=2, console=tg16` gives syscard2u. If `when` does not see a declared option default today (it reads only given values), make `applies` fill declared defaults from the profile, and test that the Sega/Commodore `when` cases are unchanged.
- [ ] **Step 5:** Run `cargo test --workspace --features debug`: PASS. `rcd romm match pcengine-cd` lists the cards as found.
- [ ] **Step 6:** Manual check: `rcd pcengine-cd --firmware auto --disc "D:/chd/Space Fantasy Zone (Japan).chd"` shows the System Card 3 title in the window.
- [ ] **Step 7:** Commit `nec plugin: the pcengine-cd machine (disc, System Card, options, firmware)`.

### Task 6: Source the drive facts and build test discs

**Files:**
- Modify: `machines/nec/docs/hardware-facts.md` (D rows for the drive)
- Create: `machines/nec/scenarios/cddisc.py` (builds a test CD: a data track with the System Card's boot sector format and our HuC6280 program, plus one or two audio tracks of generated tones, written by the `disc` crate's builder through a small example `shared/crates/formats/disc/examples/build_disc.rs`, or by writing a cue/bin directly), `machines/nec/scenarios/cards/cddrive.asm` (the program on that disc: issues each command, records phases, reply bytes, status and the CPU clocks between them into RAM)

Facts to source: the bus phase sequence and the bits of `$1800`; each command's bytes and reply (test unit ready, request sense, read, audio start, audio end, pause, read subchannel, read TOC and its sub-functions, BCD or binary); the data register and auto-acknowledge (`$1801`, `$1808`); interrupt sources and acknowledge (`$1802`, `$1803`); the boot sector the System Card reads (where, which bytes it checks, where it loads the program).

- [ ] **Step 1:** Source from documents as `[H]` rows.
- [ ] **Step 2:** Build the test disc; run it in Beetle PCE Fast and Beetle PCE with System Card 3 (`--ram-at`); record what is not documented as `[O]` rows, with the two cores' agreement noted.
- [ ] **Step 3:** Commit `nec docs: CD drive facts and the cddrive test disc` (the script and source only; never the image).

### Task 7: The drive: commands, data and interrupts

**Files:**
- Create: `machines/nec/crates/machines/pcengine/src/cd/drive.rs`
- Modify: `cd/mod.rs`

**Interfaces:**
- Produces: `pub struct Drive` (serde; owns the phase state and the sector buffer): `pub fn new() -> Self`, `pub fn select(&mut self)`, `pub fn bus_status(&self) -> u8`, `pub fn write_data(&mut self, v: u8, disc: &mut disc::Disc)`, `pub fn read_data(&mut self) -> u8`, `pub fn ack(&mut self)`, `pub fn run(&mut self, master: u32, disc: &mut disc::Disc)`, `pub fn irq_bits(&self) -> u8`, `pub fn reset(&mut self)`.

- [ ] **Step 1: Write the failing tests** in `drive.rs`, against a generated disc (the `disc` builder) and the D rows: one test per command (`test_unit_ready_reports_good_status`, `request_sense_after_an_error_gives_its_code`, `read_delivers_the_sectors_in_order`, `the_toc_reply_gives_first_last_track_and_lead_out`, `the_toc_reply_gives_each_track_start`), `a_read_past_the_lead_out_reports_an_error` and `an_unknown_command_reports_an_error` (Review Focus 4), `the_data_ready_interrupt_follows_its_mask`.
- [ ] **Step 2:** Run `cargo test -p pcengine cd::drive`: FAIL.
- [ ] **Step 3:** Implement `Drive`; sector delivery at the nominal rate from the D rows (timing refined in Task 10).
- [ ] **Step 4:** Run the tests: PASS. Run the `cddrive` test disc in the probe and compare its RAM with the reference's: same reply bytes and phase order (clock counts may differ until Task 10).
- [ ] **Step 5:** Both games: probe with RUN at 400 against reference frames 900, 1500, 2400 (`D:\chd`); exit when each reaches its title screen (SideArms' title, SFZ's high-score screen) within the sweep rule. Debug by the RAM recipe (`--ram-at` vs `RAMOUT`).
- [ ] **Step 6:** Ignored test `a_super_cd_game_on_card_2_shows_the_card_s_refusal` (Review Focus 2): SFZ with `SYSTEM_CARD=2`, 1500 frames; picture matches the reference's with syscard2; the machine is still running.
- [ ] **Step 7:** Commit `pcengine-cd: the CD drive (commands, reads, interrupts); both games reach their titles`.

### Task 8: CD audio

**Files:**
- Create: `cd/cdda.rs`
- Modify: `cd/mod.rs`, `cd/drive.rs` (audio commands), `lib.rs` (`drain_audio` mixes the PSG with the CD unit's output)

**Interfaces:**
- Produces: `pub struct CdAudio`: `pub fn play(&mut self, from_lba: u32, to_lba: u32, mode: PlayMode)`, `pub fn pause(&mut self)`, `pub fn run(&mut self, master: u32, disc: &mut disc::Disc)`, `pub fn mix_into(&mut self, out: &mut Vec<f32>)` (at `SAMPLE_RATE`), `pub fn sample_readout(&self) -> (u8, u8)` for `$1805/$1806`, `pub fn set_fade(&mut self, v: u8)`; `pub enum PlayMode { Once, Repeat, ThenInterrupt }` (variants as Task 6's facts name them).

- [ ] **Step 1: Write the failing tests**: `a_played_track_gives_its_samples` (a generated 1 kHz tone track: zero crossings at 1 kHz after resampling to `SAMPLE_RATE`), `repeat_mode_starts_again_at_the_start`, `pause_stops_the_samples`, `the_fade_lowers_the_level` (rate from the D row), `the_subchannel_reply_gives_the_play_position`.
- [ ] **Step 2:** Run: FAIL. **Step 3:** Implement (integer resampler 44100 → `SAMPLE_RATE`). **Step 4:** Run: PASS.
- [ ] **Step 5:** Both games: `AUDIOOUT` from the probe and `--out-audio` from the reference over the same frames, `scenarios/audio_compare.py`: RMS within 5% of the reference's; spectrum correlation recorded in the gaps file.
- [ ] **Step 6:** Commit `pcengine-cd: CD audio (play, repeat, pause, subchannel, fade)`.

### Task 9: ADPCM

**Files:**
- Create: `cd/adpcm.rs`
- Modify: `cd/mod.rs` (registers `$1808-$180E`, DMA from the drive, half/end interrupts), facts D rows (MSM5205 from its data sheet)

**Interfaces:**
- Produces: `pub struct Adpcm`: `pub fn read(&mut self, reg: u8) -> u8`, `pub fn write(&mut self, reg: u8, v: u8)`, `pub fn dma_byte(&mut self, v: u8)`, `pub fn run(&mut self, master: u32)`, `pub fn irq_bits(&self) -> u8`, `pub fn mix_into(&mut self, out: &mut Vec<f32>)`.

- [ ] **Step 1: Write the failing tests**: `the_decoder_follows_the_data_sheet_steps` (a short nibble sequence against values worked out by hand from the MSM5205 step rules), `the_rate_register_sets_the_sample_rate`, `the_ram_is_written_and_read_through_the_address_registers`, `dma_from_the_drive_fills_the_ram`, `the_half_and_end_interrupts_fire_at_their_addresses`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** A test-disc program plays a known ADPCM clip in the probe and the reference: RMS within 5%; both games' voices compared the same way.
- [ ] **Step 6:** Commit `pcengine-cd: ADPCM (RAM, DMA, MSM5205 decoding, interrupts)`.

### Task 10: Timing, save states, manifest and docs

**Files:**
- Modify: `cd/drive.rs` (seek and command timing from `[O]` rows), `lib.rs` (`STATE_MAGIC` `RCPC\x03`, `SaveState` gains the CD unit and a disc identity), `machines/nec/scenarios/sweep.py` (CD list: both games, RUN at 400, frames 900/1500/2400), `machines/nec/scenarios/capture_pce_goldens.py` (CD goldens)
- Create: `machines/nec/pcengine-cd.manifest.toml`
- Docs: `machines/nec/docs/pcengine-gaps.md`, `machines/nec/CLAUDE.md`, root `CLAUDE.md` NEC section, `docs/review-notes.md` if it has a NEC part; memory note `pce-neogeo-status.md`.

**Interfaces:**
- Consumes: everything above. Produces: state format `RCPC\x03`; disc identity = a hash of the TOC (track starts, types, lead-out) plus the System Card's CRC.

- [ ] **Step 1:** Extend `cddrive` to time seeks over short, medium and long distances and each command's phases; run in the reference; fit the drive's timing to the `[O]` rows (one row per measured quantity). Test: the probe's clock counts match the reference's within the measurement's spread.
- [ ] **Step 2: Write the failing tests** `a_cd_state_round_trips` (run 600 frames, save, run 60 more and keep the picture; load, run 60, same picture), `a_state_from_another_disc_is_refused` and `a_state_from_another_system_card_is_refused` (Review Focus 5), `an_rcpc2_hucard_state_still_loads`.
- [ ] **Step 3:** FAIL; implement; PASS.
- [ ] **Step 4:** Manifest scenarios: each System Card's title (five), each game's title, input (a menu move on SideArms' title), CD audio RMS, ADPCM RMS, state round trip, backup RAM written at exit to `--backup-ram FILE`. Goldens from the reference in a folder of the owner's, never committed. Run: all pass, or a `known-gap` with evidence.
- [ ] **Step 5:** Full checks: `cargo test --workspace --features debug`; `pcengine` 17/17, `segacd` 11/11, `pcengine-cd` manifest; HuCard sweep 83/84; CD sweep within the threshold.
- [ ] **Step 6:** Docs as listed; commit `pcengine-cd: drive timing, save states, manifest and docs`; push the branch. Do not open the PR until the owner asks.
