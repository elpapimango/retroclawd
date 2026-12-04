# Amiga 500, slices 1 to 3 ("reset to the insert-disk screen") Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A new family `machines/amiga` with the machine `amiga-500` (OCS, 68000, 512 KiB chip + 1 MiB slow + 1 MiB fast) that runs the real
Kickstart 1.3 from reset to its insert-disk screen, and whose picture equals the PUAE reference core's.

**Architecture:** One cycle-based machine crate (`amiga`) owns the bus, the beam/DMA scheduler and the 68000 (`rc-mc68000`, bus-cycle exact). Chips are
separate crates: `cia-8520` (two instances), `paula` (interrupt and DMA-enable registers now, audio and disk later), `agnus` (beam counter, DMA slot
table, copper), `denise` (OCS bitplanes, colours). A plugin crate `amiga-machine-plugin` answers the host, copying the structure of
`machines/nec/crates/plugins/pcengine-machine-plugin` (instance registry behind a mutex, `plugin_api::guard`, `FnPlugin`). Every hardware fact is a row of
`machines/amiga/docs/hardware-facts.md`, found by a probe program run in PUAE (`[O]`) or read from a cited page (`[H]`), before it is coded.

**Tech Stack:** Rust 2024, `rc-mc68000` 0.1 (`M68kBus`, `Cpu::step` returns clocks), `rc-machine`, `plugin-api`, `rc-amiga` (ADF writer for probe disks), `rcasm
--cpu 68000` for probes, Python 3 (stdlib) for capture scripts, the PUAE libretro core through `rctools/scripts/libretro_run.py`.

**Spec:** `docs/superpowers/specs/2026-12-03-amiga-design.md` (sections 3, 4 slices 1-3, 5 and 8 govern this plan).

## Global Constraints

- No Amiga code in the host beyond the family list in `apps/retroclawd/src/families.rs`, its cargo feature and the firmware embed; no plugin ABI change.
- `#![forbid(unsafe_code)]` in every new crate; licence `GPL-3.0-or-later`; edition 2024.
- Machine time comes from the scheduler only: no wall clock, no floats in authoritative timing. Master unit: the 28.37516 MHz PAL crystal ticks
  ("colour clocks" are 2 of them; the 68000 runs on every 4); NTSC 28.63636 MHz. A bus access is addressed explicitly big-endian.
- **A register or address with no fact row stops the machine** with a bounded report (`--diag-file`), never an invented value.
- **Clean room:** PUAE, Amiberry and any other core are black boxes: run them, read their output; copy no source, table or comment. A hardware
  document's *facts* are cited (page and what it says), not pasted as text.
- Firmware: Kickstart 1.3 `891e9a547772fe0c6c19b610baf8bc4ea7fcb785` (RomM firmware 280, 262144 bytes), 2.04 `c5839f5cb98a7a8947065c3ed2f14f5f42e334a1` (281).
  Never committed; fetched with `--firmware auto`. Goldens never committed (a folder of your own, or RomM by hash).
- Defaults: `--region pal`, `--accuracy`/`--execution-mode accurate`, chip 512 KiB, slow 1 MiB, fast 1 MiB.
- Commits: each ends with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; push only when the owner says so.
- After every task `cargo clippy --workspace --all-targets -- -D warnings` is clean (it is clean on master) and `cargo test -p <touched crates>` passes.

## Review Focus

The spec implies these inputs; no task's happy-path test covers them, so each is pinned by the named task:

1. **OVL overlay:** reads at `$000000` return the ROM until CIA-A port A bit 0 (OVL) is cleared as an *output*, then chip RAM; a write to `$000000`
   while OVL is set must not reach RAM (Task 5).
2. **Odd addresses and byte writes to word-wide custom registers:** a byte write to a custom register or an odd 16-bit access has a defined result;
   an undefined one stops the machine with a report (Task 6).
3. **Writes to the read-only side of a register pair** (`DMACON` vs `DMACONR`, `INTENA` vs `INTENAR`, set/clear bit 15 semantics) (Task 4).
4. **Unmapped regions** (`$D80000`-`$DBFFFF` partly, `$E00000`, expansion `$E80000` when no board answers): the autoconfig window reads as no-board, the
   rest stops the machine with a report (Task 6).
5. **Memory options out of range or overlapping** (slow RAM above 1.75 MiB, fast RAM not a power-of-two multiple, chip above what Agnus decodes)
   are refused with a message naming them (Task 6).
6. **Kickstart images of the wrong size or hash** (a 512 KiB ROM given where 256 KiB is expected, a truncated file): refused, not mapped (Task 6).
7. **Frame canvas changes mid-run** (a copper list that changes `DIWSTRT/DIWSTOP` or resolution): the picture keeps the declared canvas (Task 12).

---

## Task 1: Scaffold the family and wire it in

**Files:**
- Create: `machines/amiga/{LICENSE,README.md,CLAUDE.md,CREDITS.md,firmware.toml}`, `machines/amiga/docs/{hardware-facts.md,sources.md}`
- Create: crates `machines/amiga/crates/chips/{cia-8520,paula,agnus,denise}`, `machines/amiga/crates/machines/amiga`, `machines/amiga/crates/plugins/amiga-machine-plugin`
  (each with `Cargo.toml` and a `src/lib.rs` holding only the crate doc comment)
- Modify: root `Cargo.toml` (workspace members; `[profile.release.package.amiga]` like `atari-st`), `apps/retroclawd/Cargo.toml` (optional dep, feature
  `amiga`, added to `home` and to `debug` forwarding), `apps/retroclawd/src/families.rs` (register the plugin, embed `machines/amiga/firmware.toml`)

**Interfaces:**
- Produces: workspace members named `cia-8520`, `paula`, `agnus`, `denise`, `amiga`, `amiga-machine-plugin` (lib name `amiga_machine_plugin_impl`); cargo feature `amiga`.
- `firmware.toml` entries (format of `machines/atari/firmware.toml`): `machines = ["amiga-500"]`, `option = "rom_kickstart"`, label "Kickstart 1.3 (A500)",
  `sha1 = ["891e9a54...", "c5839f5c...", "11f9e62c..."]` in that preference order (1.3, 2.04, 1.2), with the 256 KiB and 512 KiB sizes in the labels.

- [ ] **Step 1: Write the failing test** in `apps/retroclawd/src/firmware_list.rs` tests: `every_amiga_hash_is_in_the_list` is the existing registry-completeness test,
  which fails once `machines/amiga/firmware.toml` exists and is embedded but `docs/firmware-registry.toml` has no such hashes.
- [ ] **Step 2: Run** `cargo test -p retroclawd firmware_list` Expected: FAIL naming the three Amiga SHA-1s.
- [ ] **Step 3: Create the family** from the file list above; `hardware-facts.md` starts with the claim-label legend of the Sega CD file and an empty table
  `| id | fact | label | source |`; `sources.md` lists https://amiga.resource.cx/ and the PUAE core with the options pinned in Task 2.
- [ ] **Step 4: Wire the workspace, the feature and `families.rs`** by copying the `atari` entries (`#[cfg(feature = "amiga")]` for the plugin push and the firmware embed).
- [ ] **Step 5: Regenerate the registry:** `python rctools/scripts/firmware_registry.py` (it completes the three hashes from `target/romm_fw.txt`/the RomM cache) then
  `python rctools/scripts/firmware_registry.py --check` Expected: exit 0.
- [ ] **Step 6: Run** `cargo build -p retroclawd` and `cargo test -p retroclawd firmware_list` Expected: PASS; `rcd firmware list --machine amiga-500` shows the three files.
- [ ] **Step 7: Commit** "amiga: the family skeleton, firmware list entries".

## Task 2: The PUAE capture script (the oracle) and the first facts

**Files:**
- Create: `rctools/scripts/capture_amiga_puae.py`, `machines/amiga/scenarios/README.md`
- Modify: `machines/amiga/docs/hardware-facts.md`, `docs/firmware-wanted.md` (a line pointing at the script)

**Interfaces:**
- Produces: `capture_amiga_puae.py MODEL KICKSTART [--frames N] [--adf FILE] [--out-frame F.png] [--out-ram R.bin] [--region pal|ntsc] [--goldens DIR]` wrapping
  `libretro_run.py` with every option pinned: `puae_model`, `puae_kickstart`, `puae_video_standard`, `puae_chipmem_size` (512 KiB), `puae_bogomem_size` (1 MiB), `puae_fastmem_size` (1 MiB) (the
  stock A500 of the spec; the exact option values are read from `libretro_run.py --list-options`), `puae_cpu_compatibility=exact`, `puae_immediate_blits=waiting`, `puae_collision_level=playfields`, `puae_crop=disabled`,
  `puae_video_resolution`/`puae_video_vresolution` fixed; prints the SHA-256 of each file it writes. The pinned list is printed with `--print-options` and copied into `sources.md`.

- [ ] **Step 1: Write** the script (stdlib only), modelled on `capture_atari8bit_libretro.py`; its docstring lists each option and why.
- [ ] **Step 2: Run** `python capture_amiga_puae.py amiga-500 kick34005.A500 --frames 400 --out-frame target/amiga/a.png --out-ram target/amiga/a.ram` twice
  Expected: both runs print identical SHA-256s (the determinism recorded 2026-12-03). If they differ, find the option that varies and pin it.
- [ ] **Step 3: Record facts** in `hardware-facts.md`: A1 the ROM sizes and hashes, A2 PUAE's A500 memory map as observed by `--out-ram` length (524288 chip bytes visible), A3 the
  insert-disk picture size. Labels `[O]`, source "PUAE puae_libretro.dll, capture_amiga_puae.py".
- [ ] **Step 4: Commit** "amiga: capture script for the PUAE reference, first observed facts".

## Task 3: Probe disk toolchain (own programs run in PUAE and here)

**Files:**
- Create: `machines/amiga/scenarios/make_probe_adf.py`, `machines/amiga/scenarios/probes/p00_exec.s`, `machines/amiga/scenarios/run_probe.py`

**Interfaces:**
- Produces: `make_probe_adf.py CODE.bin OUT.adf` writing an 880 KiB ADF whose boot block (`DOS\0`, checksum, root block pointer 880, the code at offset 12) holds a
  68000 program; the checksum is the boot block's (sum with carry, complemented). `run_probe.py PROBE.s --frames N` assembles with `rcasm --cpu 68000 -f bin`, builds the ADF, runs
  PUAE (through Task 2's script) and, once the machine exists (Task 8), our `rcd` too, comparing the dumped chip RAM byte for byte.
- A probe's convention: it disables the OS (`move.w #$7FFF,$DFF09A` and `$DFF096`), runs, writes results to chip RAM from `$40000` and then loops on a `$DFF180` colour change.

- [ ] **Step 1: Write the failing test** `rctools/scripts/test_make_probe_adf.py`: a known 12-byte program yields a boot block whose 256 longwords sum (with carry) to `0xFFFFFFFF`.
- [ ] **Step 2: Run** `python -m unittest rctools/scripts/test_make_probe_adf.py` Expected: FAIL (no module).
- [ ] **Step 3: Implement** `make_probe_adf.py`; `p00_exec.s` only proves the toolchain: it writes `$DEADBEEF` to `$40000` and `$DFF006` (VHPOSR) to `$40004`.
- [ ] **Step 4: Run** the unit test (PASS), then `run_probe.py p00_exec.s --frames 200 --puae-only` Expected: the PUAE RAM dump holds `DEADBEEF` at `$40000`.
- [ ] **Step 5: Commit** "amiga: probe disk toolchain".

## Task 4: Paula's interrupt registers and the 8520 CIA

**Files:**
- Create: `machines/amiga/crates/chips/paula/src/{lib.rs,intreq.rs}`, `machines/amiga/crates/chips/cia-8520/src/{lib.rs,timer.rs,tod.rs,serial.rs}`
- Test: `crates/chips/paula/tests/intreq.rs`, `crates/chips/cia-8520/tests/{timers.rs,tod.rs,serial.rs}`

**Interfaces:**
- `paula::Interrupts { pub fn write_intena(&mut self, v: u16); pub fn write_intreq(&mut self, v: u16); pub fn intena(&self) -> u16; pub fn intreq(&self) -> u16;
  pub fn raise(&mut self, bit: u8); pub fn level(&self) -> u8 }` : bit 15 of a write is set/clear; `level()` is the 68000 IPL (1 to 6) from the enabled and requested bits and INTEN (bit 14).
- `cia_8520::Cia { pub fn new() -> Self; pub fn read(&mut self, reg: u8) -> u8; pub fn write(&mut self, reg: u8, v: u8); pub fn tick(&mut self, e_clocks: u32);
  pub fn tod_pulse(&mut self); pub fn irq(&self) -> bool; pub fn port_a(&self, external: u8) -> u8; pub fn port_b(&self, external: u8) -> u8; pub fn set_cnt(&mut self, level: bool); pub fn sp(&self) -> bool }`
  with the 16 registers (`PRA PRB DDRA DDRB TALO TAHI TBLO TBHI TODLO TODMID TODHI - SDR ICR CRA CRB`), timers A and B (one-shot and continuous, CNT and underflow counting),
  the 24-bit TOD counter with alarm and latch-on-read, the serial register, and the ICR with the set/clear write and clear-on-read.

- [ ] **Step 1: Source facts** `C1..C12` in `hardware-facts.md` (register map, ICR semantics, TOD alarm and latch, serial shift, timer start/stop and reload) from the 8520 documentation
  cited by page (`[H]`), and any behaviour the page does not settle by a probe `p01_cia.s` run in PUAE (`[O]`). Expected: no coded behaviour without a row.
- [ ] **Step 2: Write the failing tests**, one per fact: `timer_a_counts_e_clocks_and_underflows`, `one_shot_stops_after_underflow`, `icr_write_sets_and_clears_by_bit7`,
  `icr_read_clears_and_returns_flags`, `tod_latches_on_high_read_until_low_read`, `tod_alarm_sets_icr_bit2`, `serial_shifts_eight_bits_on_cnt`;
  Paula: `intena_write_bit15_sets_and_clears`, `level_follows_highest_enabled_requested_bit`, `master_enable_bit14_gates_all`.
- [ ] **Step 3: Run** `cargo test -p cia-8520 -p paula` Expected: FAIL.
- [ ] **Step 4: Implement** both crates to the interfaces above (no clock knowledge: the machine feeds E clocks and TOD pulses).
- [ ] **Step 5: Run** `cargo test -p cia-8520 -p paula` and clippy Expected: PASS, clean.
- [ ] **Step 6: Commit** "amiga: 8520 CIA and Paula's interrupt registers".

## Task 5: The bus: memory map, OVL overlay, Gary decoding

**Files:**
- Create: `machines/amiga/crates/machines/amiga/src/{lib.rs,config.rs,bus.rs,memory.rs,gary.rs,diag.rs}`
- Test: `crates/machines/amiga/tests/bus.rs`

**Interfaces:**
- `amiga::Config { pub kickstart: Vec<u8>, pub chip_kib: u32, pub slow_kib: u32, pub fast_kib: u32, pub region: Region }` with `Config::validate(&self) -> Result<(), String>` (Task 6 adds the rules).
- `amiga::Bus` implementing `mc68000::M68kBus` (`read`/`write`/`iack`/`sync`): chip RAM at `$000000`; Zorro II fast RAM at `$200000`; CIA-A and CIA-B in the `$BFxxxx` window on the byte lanes the
  facts `G` give; slow RAM `$C00000`; custom registers `$DFF000-$DFFFFF`; RTC `$DC0000`; ROM at `$F80000` (256 KiB image mirrored at `$FC0000`; 512 KiB filling
  `$F80000-$FFFFFF`); the overlay.
- Produces a `Region` enum `{ Pal, Ntsc }`.

- [ ] **Step 1: Source facts** `G1..G10` (the memory map rows, mirrors, which CIA answers on which byte lane, the overlay, the ROM mirror) by `[H]` page citations and the probe `p02_map.s`
  (reads of chosen addresses stored to RAM, run in PUAE).
- [ ] **Step 2: Write the failing tests:** `overlay_maps_rom_at_zero_until_ovl_output_cleared`, `write_to_zero_while_overlay_is_ignored`, `rom_256k_mirrors_at_fc0000`,
  `chip_ram_wraps_at_its_size`, `cia_registers_answer_on_the_byte_lane_of_fact_G4`, `fast_ram_is_absent_until_autoconfig_assigns_it` (Task 6 turns the last one on),
  `unmapped_read_stops_the_machine_with_a_report`.
- [ ] **Step 3: Run** `cargo test -p amiga --test bus` Expected: FAIL.
- [ ] **Step 4: Implement** the bus; 16-bit data path with byte lanes as facts G-rows say; a custom-register access is dispatched to `custom_read(offset)`/`custom_write(offset, value)`
  stubs that stop the machine for any offset without a fact (the registers Kickstart needs arrive in Tasks 4 and 7 to 12).
- [ ] **Step 5: Run** the test and clippy Expected: PASS, clean.
- [ ] **Step 6: Commit** "amiga: bus, memory map and the overlay".

## Task 6: Configuration, memory options and autoconfig

**Files:**
- Modify: `machines/amiga/crates/machines/amiga/src/config.rs`, `bus.rs`; Create: `autoconfig.rs`, `tests/config.rs`, `tests/autoconfig.rs`

**Interfaces:**
- `Config::validate`: chip 512 or 1024 or 2048 KiB (OCS: 512 only until slice 8), slow 0 to 1792 KiB in 256 KiB steps, fast 0 to 8192 KiB (the exact steps and the chip limit
  come from facts `M1..M4`; a size the autoconfig protocol cannot express is refused); ROM size 262144 or 524288 and a known SHA-1 (the three of `firmware.toml`) else `Err("unknown Kickstart ...")`.
- `autoconfig::Zorro2Ram { size_kib }`: a board at `$E80000` that answers the 4-bit-nibble configuration registers, takes the base address from the write to `$E80048/$E8004A`, and then
  maps the fast RAM at that base; with no board left the window reads as empty (the value is fact `M5`).

- [ ] **Step 1: Source facts** `M1..M6` (memory limits per chipset, the autoconfig register layout and the AUTO-CONFIG assignment protocol) by `[H]` citation; confirm the fast-RAM base Kickstart
  1.3 assigns by `p03_autoconfig.s` read in PUAE (`[O]`).
- [ ] **Step 2: Write the failing tests:** `chip_1024_is_refused_on_ocs`, `slow_over_1792_refused`, `unknown_kickstart_hash_refused_with_its_sha1`, `truncated_kickstart_refused`,
  `autoconfig_reports_size_and_manufacturer_nibbles`, `fast_ram_appears_after_base_write`, `second_read_of_window_after_assignment_shows_no_board`.
- [ ] **Step 3: Run** `cargo test -p amiga` Expected: FAIL. **Step 4:** implement. **Step 5:** run, PASS.
- [ ] **Step 6: Commit** "amiga: memory options and Zorro II autoconfig".

## Task 7: The 68000 on the bus, and the first Kickstart run (slice 1)

**Files:**
- Create: `machines/amiga/crates/machines/amiga/src/{machine.rs,scheduler.rs}`, `tests/boot.rs`, `examples/probe.rs`

**Interfaces:**
- `amiga::Amiga { pub fn new(cfg: Config) -> Result<Self, String>; pub fn step(&mut self) -> u32; pub fn run_frame(&mut self); pub fn chip_ram(&self) -> &[u8]; pub fn pc(&self) -> u32;
  pub fn stopped(&self) -> Option<&str>; pub fn take_stop_report(&mut self) -> Option<String> }`. `step` runs one 68000 instruction through `mc68000::Cpu::step(&mut bus)`, adds its clocks
  (in 7.09 MHz clocks, times four for crystal ticks) to the scheduler, and advances the CIAs' E clock (one tenth of the CPU clock) and the TOD pulse (from the vertical sync once Agnus exists,
  until then 50 Hz as a stub flagged in a fact row `T1`).
- `examples/probe.rs`: env `KS` (Kickstart path), `FRAMES`, `RAMOUT`, prints the stop report.

- [ ] **Step 1: Write the failing test** `tests/boot.rs` (ignored without `RC_KICKSTART`): `kickstart_13_builds_execbase`: run 120 frames; the longword at `$4` points into RAM, its `LN_NAME` string
  reads `exec.library`, `LIB_VERSION` is 34 (fact from PUAE's `--out-ram`: the same fields compared), and `SysBase`'s checksum field matches (the sum of its words is `0xFFFF`).
- [ ] **Step 2: Run** `RC_KICKSTART=<path> cargo test -p amiga --test boot -- --ignored` Expected: FAIL (the machine stops at the first unmapped custom register).
- [ ] **Step 3: Implement** `machine.rs` and `scheduler.rs`; then loop: run the example, read the stop report, add the fact row for the register it names (by probe or page), implement it in the stubs of Task 5,
  repeat until the test passes. Each added register gets one unit test. Expected final: PASS.
- [ ] **Step 4: Run** `cargo test -p amiga` and clippy. **Step 5: Commit** "amiga: Kickstart 1.3 builds ExecBase (slice 1)".

## Task 8: Agnus: the beam counter and DMA slot table (slice 2, part 1)

**Files:**
- Create: `machines/amiga/crates/chips/agnus/src/{lib.rs,beam.rs,slots.rs}`; Modify: `machines/amiga/crates/machines/amiga/src/{bus.rs,scheduler.rs}`
- Test: `crates/chips/agnus/tests/{beam.rs,slots.rs}`, `crates/machines/amiga/tests/beam_vs_puae.rs`; Create: `machines/amiga/scenarios/probes/p10_beam.s`

**Interfaces:**
- `agnus::Beam { pub fn new(region: Region) -> Self; pub fn advance(&mut self, colour_clocks: u32) -> BeamEvent; pub fn vpos(&self) -> u16; pub fn hpos(&self) -> u16; pub fn lof(&self) -> bool;
  pub fn vposr(&self) -> u16; pub fn vhposr(&self) -> u16; pub fn write_vpos(&mut self, v: u16); pub fn write_vhpos(&mut self, v: u16) }` with PAL 312/313 lines of 227.5 colour clocks (the
  long and short line facts), NTSC 262/263; `BeamEvent` carries `{ new_line, vblank_start, frame_end }`.
- `agnus::Slots::owner(hpos: u16, line_ctx: &LineCtx) -> SlotOwner` with `SlotOwner::{Refresh, Disk, Audio(u8), Bitplane(u8), Copper, Sprite(u8), Blitter, Cpu}` and the odd/even rule that only
  even cycles are free to the CPU, derived from `DMACON` and the bitplane fetch window.

- [ ] **Step 1: Source facts** `B1..B15` (line and frame lengths in colour clocks, the long-line/short-line frame field, the `VPOSR` layout and chip ID bits, the refresh slots, the fixed slot allocation by hpos) by `[H]`
  citation, and read the beam at set instruction counts by `p10_beam.s` in PUAE (`[O]`); the probe stores 256 `VHPOSR` samples taken in a copper-free loop.
- [ ] **Step 2: Write the failing tests:** `pal_frame_is_312_or_313_lines_alternating_with_lof`, `line_is_227_or_228_colour_clocks`, `vposr_reports_chip_id_and_lof`,
  `refresh_slots_are_not_available_to_the_cpu`, `bitplane_slots_follow_dmacon_and_ddfstrt`; and `beam_vs_puae`: the 256 samples of `p10_beam.s` run here equal PUAE's (or differ by a documented constant).
- [ ] **Step 3: Run** `cargo test -p agnus -p amiga` Expected: FAIL. **Step 4:** implement; the scheduler advances the beam by the clocks of each CPU instruction and stalls the CPU on a non-free slot
  (accurate mode). **Step 5:** run, PASS, clippy clean. **Step 6: Commit** "amiga: Agnus beam counter and slot table".

## Task 9: DMACON, the vertical-blank interrupt and Kickstart's frame loop (slice 2, part 2)

**Files:**
- Modify: `agnus/src/lib.rs`, `paula/src/intreq.rs`, `amiga/src/{bus.rs,scheduler.rs}`; Test: `crates/machines/amiga/tests/frames.rs`

**Interfaces:**
- `agnus::Agnus::write_dmacon(&mut self, v: u16)` (bit 15 set/clear, master enable bit 9), `dmaconr()` (with the blitter busy and zero bits), `vertb` raised into Paula's INTREQ bit 5 at the start of
  vertical blank, CIA-B's TOD pulse from the horizontal sync and CIA-A's from the vertical sync (the machine's two TOD sources; fact `T2`).

- [ ] **Step 1: Write the failing tests:** `vertb_is_requested_once_per_frame`, `dmacon_set_clear_semantics`, `kickstart_13_runs_300_frames_and_keeps_executing` (ignored without `RC_KICKSTART`: the PC stays in ROM or
  RAM, never stops, `COLOR00` was written).
- [ ] **Step 2: Run** the new tests Expected: FAIL. **Step 3: Implement.** If Kickstart stops at an unknown register, add its fact (probe or page) first, then the code, as in Task 7.
- [ ] **Step 4: Run** `cargo test -p amiga` Expected: PASS; **Step 5: Commit** "amiga: DMACON, vertical blank interrupt, the 50 Hz frame loop".

## Task 10: The copper (slice 2, part 3)

**Files:**
- Create: `agnus/src/copper.rs`, `scenarios/probes/p11_copper.s`; Test: `agnus/tests/copper.rs`, `amiga/tests/copper_vs_puae.rs`

**Interfaces:**
- `agnus::Copper { pub fn write_cop1lc(&mut self, hi: bool, v: u16); pub fn write_cop2lc(...); pub fn strobe_cop1(&mut self); pub fn strobe_cop2(&mut self);
  pub fn tick(&mut self, bus: &mut impl ChipBus, beam: &Beam, dma_on: bool) -> CopperAction }` with MOVE (including the `COPCON` danger bit gating writes below `$40`), WAIT (with the vertical/horizontal compare and
  mask), SKIP; `CopperAction::{None, Write { reg: u16, value: u16 }, Halt}`; `ChipBus::read_chip(addr) -> u16` is the DMA read port.

- [ ] **Step 1: Source facts** `K1..K12` (instruction format, WAIT compare and the end-of-list `$FFFF,$FFFE`, copper DMA slot parity and cost per instruction, the restart at vertical blank, `COPJMP`) by page and probe.
- [ ] **Step 2: Write the failing tests:** `move_writes_register_after_two_slots`, `wait_holds_until_beam_reaches_position`, `skip_skips_next_move_when_beam_passed`, `copper_restarts_from_cop1lc_at_vertical_blank`,
  `danger_bit_off_blocks_registers_below_0x40`, and `copper_vs_puae`: the probe's copper list writes `COLOR00` at 16 positions down the frame, each time also storing `VHPOSR` into RAM; our RAM equals PUAE's.
- [ ] **Step 3: Run** Expected: FAIL. **Step 4:** implement; copper slots are drawn from Task 8's table. **Step 5:** run, PASS, clippy clean. **Step 6: Commit** "amiga: copper (slice 2)".

## Task 11: Denise: colours and bitplane DMA (slice 3, part 1)

**Files:**
- Create: `denise/src/{lib.rs,palette.rs,playfield.rs}`, `agnus/src/bitplane.rs`, `scenarios/probes/p12_bitplane.s`; Test: `denise/tests/playfield.rs`, `amiga/tests/picture_vs_puae.rs`

**Interfaces:**
- `denise::Denise { pub fn write_color(&mut self, idx: u8, v: u16); pub fn write_bplcon0(&mut self, v: u16); pub fn bplcon1/2; pub fn feed_bitplane_word(&mut self, plane: u8, word: u16);
  pub fn pixel(&mut self) -> [u8; 3] /* one lores or hires pixel as 8-bit RGB */ }`; the 12-bit colour expanded to 8 bits by the machine's rule (fact `D1`: a nibble `n` shows as `n*17`).
- `agnus::Bitplane { pub fn write_bplpt(&mut self, plane: u8, hi: bool, v: u16); pub fn write_ddfstrt/ddfstop/diwstrt/diwstop; pub fn write_bplmod(&mut self, odd: bool, v: u16); pub fn fetch(...) }`: the
  data-fetch window by `DDFSTRT/DDFSTOP` and the resolution (lores 4 slots in 8 colour clocks per plane group), modulos, pointer increments.

- [ ] **Step 1: Source facts** `D1..D20` (12-bit colour, `BPLCON0` bits, fetch pattern per resolution and plane count, window start/stop quantisation, modulo application, the output delay between fetch and pixel) by page,
  and a probe `p12_bitplane.s` that draws a known 4-plane pattern, run in PUAE and saved as a frame (`[O]`).
- [ ] **Step 2: Write the failing tests:** `color_nibble_expands_to_8_bits`, `lores_pixel_stream_from_two_planes`, `fetch_window_rounds_to_8_pixel_groups`, `bplmod_is_added_after_each_line`, and
  `picture_vs_puae`: the probe's frame equals PUAE's byte for byte over the display window (a documented border tolerance only if the facts show one).
- [ ] **Step 3: Run** Expected: FAIL. **Step 4:** implement. **Step 5:** run, PASS, clippy clean. **Step 6: Commit** "amiga: Denise colours and bitplane DMA".

## Task 12: The frame, the canvas and Kickstart's insert-disk screen (slice 3, part 2)

**Files:**
- Modify: `amiga/src/machine.rs`; Create: `amiga/src/frame.rs`, `tests/kickstart_screen.rs`, `scenarios/compare_frame.py`

**Interfaces:**
- `Amiga::frame(&self) -> &[u32]` and `Amiga::canvas(&self) -> (u32, u32)`: a fixed canvas for the PAL display window (fact `D21`), 16-bit-per-pixel as the host takes it; lores pixels doubled horizontally
  into the hires-wide canvas; the canvas does not change when a program changes the window (Review Focus 7), the picture is cropped or padded with the border colour.
- `compare_frame.py A.png B.png [--tolerance N]`: prints the count of differing pixels and the largest channel difference; exit 1 above the tolerance.

- [ ] **Step 1: Write the failing test** `kickstart_screen.rs` (ignored without `RC_KICKSTART` and `RC_GOLDENS`): run 400 frames of Kickstart 1.3, write the frame, and compare to the PUAE golden
  from `capture_amiga_puae.py` (Task 2); Expected tolerance: zero differing pixels, or the border-only difference recorded as a fact `D22` with its measured size.
- [ ] **Step 2: Run** Expected: FAIL (a wrong picture or a stop). **Step 3:** implement `frame.rs`; when the picture differs, probe what differs (a copper list, a sprite, a bitplane pointer) and fix it
  through a fact row each. **Step 4: Run** the test, `cargo test -p amiga` and clippy Expected: PASS.
- [ ] **Step 5: Commit** "amiga: the frame and Kickstart 1.3's insert-disk screen (slice 3)".

## Task 13: The plugin, the host options and the headless run

**Files:**
- Create: `machines/amiga/crates/plugins/amiga-machine-plugin/src/lib.rs`, `machines/amiga/amiga-500.manifest.toml`, `machines/amiga/scenarios/build.sh`
- Test: plugin unit tests in `src/lib.rs`; Modify: `rctools/CLAUDE.md` (one line)

**Interfaces:**
- Plugin answers: `list_profiles` (id `amiga-500`, display name "Commodore Amiga 500", CPU `mc68000`, address space 24-bit), `create_instance` with options `rom_kickstart` (file),
  `chip_ram`, `slow_ram`, `fast_ram` (KiB, the defaults of the spec), `region`; `GetClockHz`/`GetFrameHz` (7093790 and 49.92 PAL from the beam), `Step`, `IsHalted`, `Reset`, `ReadMemory`/`WriteMemory`/`LoadBytes` (24-bit),
  the frame and canvas, `RequestInterrupt` unsupported; metadata note: "Runs Kickstart to the insert-disk screen; no disk, audio, keyboard or blitter yet".
- Manifest rows `S1-boot-kickstart13` (screen vs the PUAE golden) at `status = "pass"`, and `S6-frame-length` against PUAE's frame count between two `VERTB` interrupts.

- [ ] **Step 1: Write the failing tests** in the plugin: `profile_lists_amiga_500_with_stock_defaults`, `create_refuses_unknown_kickstart_with_its_hash`, `memory_options_reach_the_machine`, `reset_restores_the_overlay`.
- [ ] **Step 2: Run** `cargo test -p amiga-machine-plugin` Expected: FAIL. **Step 3: Implement** the plugin by copying the structure of the pcengine plugin. 
- [ ] **Step 4: Run** the headless check: `target/release/rcd amiga-500 --firmware auto --headless --frames 400 --out-frame target/amiga/rc.png` and
  `RETROCLAWD_BIN=target/release/rcdd RC_ROMS=machines RC_GOLDENS=<goldens> rc-scenarios run machines/amiga/amiga-500.manifest.toml` Expected: the picture is the insert-disk screen, manifest passes.
- [ ] **Step 5: Run** `cargo test --workspace --features debug` and `cargo clippy --workspace --all-targets -- -D warnings` Expected: all green.
- [ ] **Step 6: Update** `README.md`, `CLAUDE.md` (an "Amiga (2026-12-03, slices 1-3)" paragraph), `TODO.md` (slices 4 and on), and the family `CLAUDE.md`. **Step 7: Commit** "amiga: the amiga-500 plugin, manifest, docs (slices 1-3 done)".

## Exit criteria for this plan

`rcd amiga-500 --firmware auto` boots the real Kickstart 1.3 to the insert-disk screen with a picture equal to the PUAE reference's (or its documented border difference); the manifest's S1 and S6 rows pass;
every hardware fact used is a row with a label and source; clippy and the full test run are clean. Slices 4 and on (blitter, sprites, audio, floppy, keyboard, 2.04, ECS) get their own plan after this one lands.
