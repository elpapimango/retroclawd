# Amiga 1200 CPU Timing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `amiga-1200` in `accurate` mode runs 68EC020 loops within 20 % of the reference's speed, with and without bitplane DMA.

**Architecture:** `rc-m68k` gains opt-in 68020 timing (instruction cache, execution costs, a `Bus` method for the cost of one access). The Amiga bus prices fast
RAM, ROM and chip accesses, the last by the DMA slots of the previous line. A probe generator and a checker against PUAE are the acceptance test.

**Tech Stack:** Rust 2024, `retroclawd-core` (`crates/m68k`), `retroclawd` (`machines/amiga`), Python probes through `scenarios/run_probe.py`.

**Spec:** `docs/superpowers/specs/2026-12-07-amiga-1200-cpu-timing-design.md`

## Global Constraints

- Clock unit: 68EC020 clocks (14.18758 MHz PAL); 4 to a colour clock, 20 to an E clock.
- Timing off (`rc-m68k` default, A1200 `fast` mode): `step` returns exactly what 0.2.1 returns.
- A500 and A500 Plus behaviour is unchanged. `rc-mc68000` is not touched.
- Clean room: PUAE (`puae_cpu_compatibility=exact`) is a black box. Every value used is a row of `machines/amiga/docs/hardware-facts.md` naming its probe.
- Publishing to crates.io, pushing and merging need the owner's explicit approval at the time.
- While `rc-m68k` is unreleased, retroclawd builds with `[patch.crates-io] rc-m68k = { path = "../retroclawd-core/crates/m68k" }` in the root `Cargo.toml`.
  Never stage that, or the `Cargo.lock` change it causes: always `git add` explicit paths.
- Branches: `amiga-cpu-timing` in retroclawd (exists), `m68k-timing` from `origin/main` in retroclawd-core.
- Edit CRLF files with newline-preserving scripts; `cargo fmt --all` and `clippy -D warnings` on touched crates before each commit.
- Commits end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.

## Review Focus

1. A state saved in the middle of a cached loop, loaded, runs with identical clocks (Task 5 test).
2. Code loaded over old code and CACR cleared: the next fetch is a miss (Task 3 test).
3. A branch to an address with A1 set, and code at the top of the 24-bit space: no panic, one fetch charged per longword touched (Task 3 test).
4. `execution_mode = fast` on the A1200 gives the old clocks (Task 5 test).
5. A line whose every slot is taken by DMA: the CPU's wait is bounded and the machine goes on (Task 6 test).

---

### Task 1: Speed probe and checker

**Files:**
- Create: `machines/amiga/scenarios/gen_speed_probe.py`, `machines/amiga/scenarios/speed_check.py`
- Modify: `machines/amiga/docs/hardware-facts.md` (new section "68EC020 timing", rows T1...)

**Interfaces:**
- Produces: `speed_check.py [--dma off|lores8|hires4|all] [--only SUBSTRING]`, prints `place | body | reference | ours | ratio` in clocks per iteration and exits 1
  if any ratio is outside 0.8-1.2. Needs `KS1200`. `gen_speed_probe.py OUT.s OUT.json --dma MODE`.

- [ ] **Step 1: Write the generator.** A `.org $30000` program: supervisor mode through `trap #0`, interrupts and DMA off, per case set CACR (`dc.w $4e7b,$0002`,
  9 = enable and clear, 8 = off), run `N = 4000` iterations of `body; dbf d0` timed by CIA-A timer A (one shot, `$19` to `$bfee01`), result word
  `$FFFF - timer` at `$40004 + 2k`, `$600DF00D` at `$40000` when done. Places: (code chip, data chip) cache off and on; (code fast `$200000`, data chip) cache
  off; (code fast, data fast `$210000`) cache off and on. Fast code is copied there and called. Clocks per iteration = `value * 20 / N`.
  Bodies: empty; `add.l d1,d2` x8; `move.w (a0),d1`; `move.l (a0),d1`; `move.l d1,(a0)`; `move.l (a0),d1` x4; `mulu.w d1,d2`; `divu.w d1,d2` (d1 = 3);
  `lsl.l #8,d1`; `bra.s` to the next instruction; `tst.l d1` + `bne.s` not taken (d1 = 0); `movem.l d2-d7,(a0)`; `bfextu (a0){0:8},d1` (`dc.w $e9d0,$1008`).
  `--dma lores8`: BPLCON0 `$0210`, DDF `$38/$D0`, FMODE 0, DMACON `$8300`. `--dma hires4`: BPLCON0 `$C200`, DDF `$3C/$D4`. Both with DIW `$2C81/$2CC1`.
- [ ] **Step 2: Write the checker** around `run_probe.py PROBE --frames 700 --ours --model A1200 --ks kick40068.A1200 --chip 4 --slow 0 --fast 2`.
- [ ] **Step 3: Run it.** Run: `python machines/amiga/scenarios/speed_check.py --dma all`. Expected: exit 1; the DMA-off cached empty loop shows about 4.1 / 8.0,
  the uncached chip one about 36 / 8. Every case writes `$600DF00D` in both (a case that does not finish is a bug in the probe).
- [ ] **Step 4: Record the reference's numbers** as rows T1-T3 (DMA off, lores8, hires4) and confirm a second run gives the same reference numbers within 1 %.
- [ ] **Step 5: Commit** `amiga: 68EC020 speed probe and checker against the reference`.

### Task 2: Core API, timing switch

**Files (retroclawd-core):**
- Create: `crates/m68k/src/timing.rs`, `crates/m68k/tests/timing.rs`
- Modify: `crates/m68k/src/cpu.rs` (struct `Cpu`, trait `Bus`, `read_mem`, `write_mem`, `step`), `crates/m68k/src/lib.rs`, `crates/m68k/Cargo.toml` (0.2.2)

**Interfaces:**
- Produces: `pub timing: bool` on `Cpu` (default false, serialized);
  `Bus::access_clocks(&mut self, addr: u32, size: Size, write: bool, elapsed: u32) -> u32` with default `4`. `elapsed` is the clocks of this instruction so far.
  With `timing` true on a 68020, each bus access adds `access_clocks` instead of 4; other models ignore `timing`.

- [ ] **Step 1: Failing tests** in `tests/timing.rs`, with a RAM bus that records every `access_clocks` call and returns 3:
  - `timing_off_returns_the_old_clocks`: `move.l (a0),d1` (`$2210`) steps to 8 and `access_clocks` is never called.
  - `timing_on_charges_the_bus`: same instruction calls it once for the fetch and once for the data (`Size::L`, `write` false, `elapsed` 3 on the second) and steps to 6.
  - `other_models_ignore_the_switch`: 68000 with `timing = true` steps as with false.
- [ ] **Step 2:** Run `cargo test -p rc-m68k --test timing`. Expected: compile error, no `timing` field.
- [ ] **Step 3: Implement** the field, the trait method and the charging.
- [ ] **Step 4:** Run `cargo test --release -p rc-m68k -p rc-mmu040 -p rc-m68881`. Expected: all pass.
- [ ] **Step 5: Commit** `rc-m68k: opt-in 68020 timing, Bus::access_clocks`.

### Task 3: Instruction cache

**Files:** `crates/m68k/src/timing.rs`, `cpu.rs` (`fetch_word`, `reset`), `exec.rs` (`MOVEC` to CACR, near line 973), `tests/timing.rs`

**Interfaces:**
- Consumes: Task 2's switch and method.
- Produces: `pub(crate) struct ICache { tags: [[u32; 32]; 2], valid: u64, held: Option<u32> }`, a serialized field of `Cpu`.
  Entry = `(addr >> 2) & 63`; tag = `addr >> 8` plus the supervisor bit. A hit charges nothing (the word is still read from the bus). A miss charges
  `access_clocks(addr & !3, Size::L, false, ..)` once; the other word of that longword is then free (`held`, cache on or off).
  CACR bit 0 enable, bit 1 freeze (misses do not fill), bit 2 clear the entry CAAR names (bits 7-2), bit 3 clear all; only bits 1-0 are kept.

- [ ] **Step 1: Failing tests** (cost 3 per access, count the calls):
  - `a_cached_loop_costs_no_fetches`: CACR 1, run `dbf d0,self` three times: fetch calls only in the first.
  - `cache_off_fetches_each_longword_once`: four NOPs from a longword boundary: two fetch calls.
  - `freeze_keeps_old_entries_and_fills_none`; `clear_all_forces_a_miss`; `clear_entry_clears_only_that_entry`; `cacr_reads_back_enable_and_freeze_only` (write `$F`, read `3`).
  - `a_target_in_the_second_word_and_the_top_of_memory`: PC `$00FF_FFFE` with `address_mask` `$FF_FFFF`: one call, no panic.
  - `the_cache_survives_serialization`: serialize, deserialize, the next loop iteration is still free (use `serde_json` as a dev-dependency).
- [ ] **Step 2:** Run the tests. Expected: FAIL (fetch counted every time).
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `cargo test --release -p rc-m68k`. Expected: all pass.
- [ ] **Step 5: Commit** `rc-m68k: 68020 instruction cache timing`.

### Task 4: Execution costs

**Files:** `crates/m68k/src/timing.rs`, `cpu.rs` (`step`), `tests/timing.rs`

**Interfaces:**
- Produces: `pub(crate) fn execution_clocks(op: u16, ext: u16, taken: bool) -> u32` and `pub(crate) const REFILL_LONGS: u32`.
  With timing on, `step` adds `execution_clocks` to the access costs. `taken` is true when the PC after the instruction is not the end of the words fetched.
  A taken branch also charges `REFILL_LONGS` extra longword fetches at the target when the cache is off (the pipeline refill, approximated; no prefetch queue).

Values come from Task 1's reference numbers, DMA off, cached fast column: `(cell - empty_cell) / count`, rounded; the empty cell itself is `DBcc` taken.
Already measured: `DBcc` taken 4, `add.l Dn,Dn` 2, `mulu.w Dn,Dn` 22. Anything the probe does not measure: 2 (memory operands cost their accesses on top).

- [ ] **Step 1: Failing tests**, one assertion per probe body with a zero-cost bus and a warm cache, e.g. `dbf` taken 4, `add.l d1,d2` 2, `mulu.w d1,d2` 22, the others the Task 1 values.
- [ ] **Step 2:** Run. Expected: FAIL (0 or 4 returned).
- [ ] **Step 3: Implement** the table as a `match` on the opcode groups. Set `REFILL_LONGS` from the uncached empty loop (start at 2).
- [ ] **Step 4:** Run `cargo test --release -p rc-m68k`. Expected: all pass.
- [ ] **Step 5: Commit** `rc-m68k: 68020 execution costs`.

### Task 5: Amiga wiring, DMA off

**Files:**
- Modify: `machines/amiga/crates/machines/amiga/src/bus.rs` (the `m68k::Bus` impl), `machine.rs` (`Cpu::new`, `Cpu::step`), `state.rs` (`SCHEMA` 7)
- Create: `machines/amiga/crates/machines/amiga/tests/cpu_timing.rs`

**Interfaces:**
- Consumes: `Cpu::timing`, `Bus::access_clocks`.
- Produces: A1200 sets `timing = cfg.execution == Execution::Accurate`. In `bus.rs`: `access_clocks` by `decode(addr)`: fast RAM, ROM and chip each a measured
  constant (`FAST_CLOCKS`, `ROM_CLOCKS`, `CHIP_CLOCKS` per longword), custom registers and CIA twice the chip cost for a long. No family-glue change.

- [ ] **Step 1: Failing tests** (made-up ROM, `new` without the hash check, as other tests do):
  - `accurate_a1200_runs_a_cached_dbf_loop_at_four_clocks` (inject the loop, measure `step` returns, which are 68000 clocks: 2).
  - `fast_a1200_keeps_the_old_clocks`: the same loop returns 4.
  - `a_state_taken_in_a_cached_loop_resumes_with_the_same_clocks`: save, run 100 steps summing clocks, load, run again, equal sums.
- [ ] **Step 2:** Run `cargo test --release -p amiga --test cpu_timing`. Expected: first test FAILs.
- [ ] **Step 3: Implement**; calibrate the three constants and `REFILL_LONGS` until `speed_check.py --dma off` passes. The one extra rule allowed if a single
  memory-access case cannot pass: an instruction's execution clocks are reduced by the previous data access's clocks, by at most 3 (ledger it and add a core test).
  A case that still fails is recorded in the facts with its numbers, never hidden by widening the 20 %.
- [ ] **Step 4:** Run `speed_check.py --dma off` (Expected: exit 0) and `cargo test --release -p amiga -p amiga-family` with `KS`, `KS204`, `KS1200` (Expected: all pass).
- [ ] **Step 5: Commit** both repositories; constants and rules into facts T4+.

### Task 6: Chip bus contention

**Files:** `machines/amiga/crates/machines/amiga/src/custom.rs` (`chip_cycle`), `bus.rs`, `tests/cpu_timing.rs`

**Interfaces:**
- Produces: `Bus` keeps `slots: [[bool; 227]; 2]` (this line and the last): `chip_cycle` marks a colour clock taken when bitplane, sprite, disk, audio or copper
  DMA used it, or a blit is busy with `DMACON` BLTPRI set. A chip or custom access starting at colour clock `hpos + elapsed / 4` waits for the next one free in the
  last line's map, at most one line. Part of the save state.

- [ ] **Step 1: Failing tests:** `bitplane_dma_slows_chip_loops_and_not_fast_ones`; `a_fully_taken_line_bounds_the_wait` (set the map all taken, one access returns at most `228 * 4` clocks).
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3: Implement.** Some DMA users report no use today: have each return whether it fetched.
- [ ] **Step 4:** Run `speed_check.py --dma all` (Expected: exit 0, or the failing cells recorded as in Task 5) and the test suites.
- [ ] **Step 5: Commit** `amiga: chip bus waits behind DMA` with its facts row.

### Task 7: Acceptance

**Files:** `machines/amiga/CLAUDE.md`, root `CLAUDE.md`, `machines/amiga/docs/{questions.md,sweep-a1200.md,hardware-facts.md}`, `docs/benchmarks.md`, the spec's Status line

- [ ] **Step 1:** `cargo test --release -p amiga -p agnus -p denise -p amiga-family` with the three Kickstarts: all pass. A picture test that moved only in phase is re-captured and explained, never loosened.
- [ ] **Step 2:** `rc-scenarios run machines/amiga/amiga-1200.manifest.toml` and `amiga-500.manifest.toml`: no worse than `master`.
- [ ] **Step 3:** Time 900 A1200 frames in the probe example before (`master`) and after, one job: at most 10 % slower and over 50 frames a second. If not, `fast` becomes the A1200 default and that is reported.
- [ ] **Step 4:** `sweep.py --model a1200 --frames 900 --reference 341 --out ../docs/sweep-a1200.md` (hours; run in the background): no new panic, stop or black screen; note what changed for 9051 and the unexplained disks.
- [ ] **Step 5:** Update the docs, commit.

### Task 8: Release (needs the owner)

- [ ] **Step 1:** Ask to push `m68k-timing`, merge it and publish `rc-m68k` 0.2.2. Do nothing here without the answer.
- [ ] **Step 2:** After publishing: remove the `[patch.crates-io]` lines, set `m68k = { package = "rc-m68k", version = "0.2.2" }`, `cargo update -p rc-m68k`, run Task 7 Step 1 again, commit.
- [ ] **Step 3:** Ask to push `amiga-cpu-timing` and open the pull request.
