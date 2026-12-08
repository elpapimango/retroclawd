# Amiga 1200 CPU timing: design

Status: built 2026-12-07 (speed criterion met, 342 of 342; host cost 17 %, over the 10 % asked; `accurate` kept as default, see `machines/amiga/docs/benchmarks.md`).
Plan: `docs/superpowers/plans/2026-12-07-amiga-1200-cpu-timing.md`.

## Why

A1200 software should behave as it does in the reference (PUAE, `puae_cpu_compatibility=exact`) where timing matters. Today the 68EC020 is wrong in both
directions. `rc-m68k` charges 4 clocks for each memory access and almost nothing for the work, has no instruction cache, and the Amiga bus has no wait states.

Measured 2026-12-07, 14 MHz clocks per `dbf` loop iteration, DMA off, reference / ours (Kickstart 3.1 leaves the cache on, CACR = 1):

| Loop body | chip, cache off | chip, cache on | fast, cache off | fast, cache on |
|---|---|---|---|---|
| empty | 36.3 / 8 | 4.1 / 8 | 11.1 / 8 | 4.1 / 8 |
| 8 x `add.l d1,d2` | 84.7 / 40 | 21.1 / 40 | 30.0 / 40 | 21.1 / 40 |
| `move.l (a0),d1` | 40.4 / 16 | 8.5 / 16 | 15.2 / 16 | 6.2 / 16 |
| 4 x `move.l (a0),d1` | 77.5 / 40 | 33.4 / 40 | 29.6 / 40 | 15.6 / 40 |
| `mulu.w d1,d2` | 52.7 / 12 | 26.3 / 12 | 34.2 / 12 | 26.2 / 12 |

("fast" = code and data in fast RAM.)

## Goal

"Games behave", not cycle exactness (owner, 2026-12-07). In Amiberry's terms this is its approximate setting.

Done when:

* every case of the speed probe is within 20 % of the reference, with DMA off and again with bitplane DMA on (lores 8 planes, hires 4 planes);
* the Amiga tests, the picture comparisons and `amiga-1200.manifest.toml` are no worse than before, and the A1200 disk sweep has no new panic, stop or black screen;
* an A1200 frame takes at most 10 % longer on the host than before and stays faster than real time.

Not promised: that Ball Raider (9051) or the unexplained sweep disks start working. Timing is not a proven cause for any of them.

## Not in this work

* stale instruction cache contents (self-modifying code running the old words): the cache decides timing only, data always comes from memory;
* prefetch and the overlap between instructions;
* A500 chip bus contention (the 68000 side);
* 68030 or 68040 timing, accelerators (stock hardware first);
* the same fast/accurate choice on every machine and a switch inside the app: the next design, after this one.

## Approaches

* **A, timing in the CPU core (chosen):** `rc-m68k` models the cache and instruction costs, the machine says what an access costs. Two repositories and a
  crates.io release, but the knowledge sits in the CPU and a later 68020 machine (CD32) gets it.
* **B, timing in the Amiga crate:** one repository, nothing to publish, but a second opcode decoder and CPU knowledge stuck in one machine.
* Ruled out: one scale factor. The errors have opposite signs.

## Design

**`rc-m68k` (repository `retroclawd-core`)**

* Timing is opt-in. With it off, `step` returns what it returns today, so existing users compile and behave unchanged.
* `Bus` gains a method with a default: the clocks one access takes, given address, size, read or write, and the clocks already spent in this instruction
  (so a machine can work out where the beam is).
* Instruction cache of the 68020: 64 entries of one longword, indexed by A7-A2, tagged with the upper address and supervisor/user. CACR enable, freeze,
  clear entry (CAAR) and clear all act on it (today the two clear bits are dropped at `MOVEC`). A hit costs no bus time. A miss costs one longword fetch,
  and the other word of that longword is then free, cache on or off.
* Execution costs per instruction and addressing mode, starting from the MC68020 User's Manual cache-case tables, then corrected where the reference differs
  (it already does for `dbf`). Each correction is recorded with the probe that showed it.

**Amiga (`machines/amiga`)**

* Fast RAM and ROM: a fixed cost per access.
* Chip RAM and custom registers: the access waits for a chip bus slot that DMA (bitplanes, sprites, disk, audio, copper, blitter) does not use at that point
  of the line. Chip RAM is 32 bits wide for the CPU, custom registers 16. The chipset still advances after each instruction, as now.
* `amiga-1200` takes the common `execution_mode`: `accurate` is the new timing, `fast` is today's estimate. `accurate` is the default if it meets the speed
  criterion above, otherwise `fast` stays the default and that is reported.
* The cache contents are part of the save state (schema bump), so a restored state continues identically.
* The A500 is unchanged.

**How we know**

* The speed probe becomes a committed generator under `machines/amiga/scenarios/`, with more instruction classes (shifts, divide, branches taken and not,
  `movem`, bit fields) and the DMA-on variants. Every value used becomes a row of `docs/hardware-facts.md`.
* Core unit tests for the cache (hit, miss, freeze, clear, enable) and for timing-off equivalence.

## Constraints

* Clean room: the reference is a black box.
* Publishing `rc-m68k` to crates.io needs the owner's explicit approval at the time. Until then retroclawd builds against the local core with a path
  override that is never committed.

## Left to the builder

The exact method signature and type names, the cost table's layout, how the Amiga bus asks Agnus which slots are taken, and the fixed costs (measured).
