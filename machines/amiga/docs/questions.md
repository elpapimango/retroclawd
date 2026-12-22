# Open questions for the owner

Newest first. Each entry: what was found, what is needed.

## 2026-12-03 (autonomous run)

- **Rulings taken without you (check them):**
  1. Reads of unmapped addresses return the last word on the bus and are counted; the machine does not stop on them (real hardware floats the bus). Writes to an unknown custom register still stop the machine with a report (a `lax` development mode logs them instead).
  2. Slow RAM tops out at 1536 KiB (HRM appendix D), not 1792 KiB.
  3. Blitter timing: a blit is executed at once at BLTSIZE and BBUSY stays up for the HRM's clock count; a CPU or display read of the destination during a blit sees the finished result (gap, no fact yet). Line mode semantics are observed in PUAE (BLTCON1 bit 4 clear = Y-major), not taken from the manual's table.
  4. Disk DMA is stored but not run, sprite DMA is ignored, audio is silent, the keyboard and mouse are accepted and dropped: slices 4-7 of the plan.
  5. The PUAE canvas has two black columns at the right edge (fact D3); `Amiga::frame` reproduces them so the golden is pixel exact. If you would rather draw the real picture there, say so.
  6. Pixel aspect is left square in the metadata; the Amiga's 720 x 287 non-interlaced canvas is displayed with 1:2 pixels on a real monitor. Which do you want in the window: square, or 1:2 corrected?
- **Needs you:** `--firmware auto` found Kickstart 1.3 here, so RomM or the cache already has it. Kickstart 2.04 and 1.2 are accepted by hash but untested (no scenario yet).

- **Good news, no action:** the Amiga Hardware Reference Manual is online (http://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node0000.html), so the register facts are sourced from it. https://amiga.resource.cx/ has no chip documentation (it is an expansion-card database).

## 2026-12-04 (68k family work)

- **68040 FPU traps:** real silicon sends the transcendental functions, FDBcc, FScc and FTRAPcc to the software package through vector 11; the reference (PUAE) runs them (fact X7). `rc-m68881`'s `Variant::Mc68040` runs them too. Resolved 2026-12-04: `Fpu::strict` (retroclawd-core PR #5) traps like the silicon; default stays "run everything".
- **68040 line F frame:** resolved 2026-12-04: the core stacks the reference's 16-byte format 4 frame (fact X13, probe p23). The strict-FPU-trap question above stays open.
- **68040 MMU:** resolved 2026-12-04 for supervisor mode: probe p22 (page tables, PTEST, PFLUSH, 8 KiB pages, fault frames) agrees with PUAE byte for byte (facts X9-X12). User mode, the URP/SRP split, the S and G bits, PFLUSHN/PFLUSHAN and the W bit at the pointer level were probed later the same day (p27, fact X17) and agree too. Not probed: the transparent translation registers beyond one case, cache modes, access fault write-back buffers 1 and 2.

## 2026-12-04 (A1200 slice 10, partial)

- **A1200 status (updated):** slice 10 is done: `Config::a1200` (rc-m68k 68020, 24-bit bus, 2 MiB chip, 2 MiB fast, Gayle ID, AGA identification, AGA registers stored) runs Kickstart 3.1 through the ROM checksum, the card and Gayle probes and exec to the insert-disk screen (state at frame 250 equals frame 700). The picture is garbage because Denise and Agnus are OCS: no FMODE fetch widths, no 8 bitplanes, 12-bit colour only, hires drawn as doubled lores. That is slice 11 (AGA video), a separate plan; the target is PUAE's frame (`capture_amiga_puae.py A1200 kick40068.A1200 --chip 4 --slow 0 --fast 2 --frames 700`).

## 2026-12-06 (A500 usable: Tasks 4-6)

- **Interlace output:** the picture is always woven from the two fields (574 lines PAL, 484 NTSC), as the reference shows it; there is no `interlace_output=field` option. Say if you want one.
- **ECS:** the A500 Plus (`amiga-500plus`, 1 MiB chip) has the ECS identification and chip decode only; DIWHIGH, BEAMCON0 and SHRES are stored and have no effect (facts V13, V14). Hires with DDFSTRT $38 differs from the reference (fact V17, no known program needs it).
- **Performance:** 1.5x real time (13 ms a frame) on this host, `docs/benchmarks.md`; fast mode barely helps because the chip clock loop dominates. A slower host would not keep 50 frames a second. Profiling and a faster pixel and audio path are the next step if you want headroom.
- **Disk sweep:** `docs/sweep-a500.md` runs every Amiga disk on RomM. Blind writes to registers the OCS chips lack are ignored (facts V18-V20). Disks that are not 901 120 bytes (83-cylinder images) are refused by name. Games that need more than stock hardware are in the table as such.
- **Not in the manifest:** S2 (typed input) and S4 (audio tone) have Rust tests against the reference instead (`tests/input.rs`, the p30/p31 probes); S7 has no hardware test ROM (the free Amiga Test Kit only after its licence is read: your call). `.adz` (gzip) is read since 2026-12-18 (the adapter uses `flate2` with the pure-Rust backend; a file that unpacks to more than one disk is refused). A modified disk is exported as a plain `.adf`.
- **Kickstart 2.04:** its insert-disk screen now equals the reference's (0 pixels differ, `tests/picture_vs_puae.rs`, `KS204`). SysBase is still 24 bytes lower in the reference (cause not found).

## A1200 screen (2026-12-06, Tasks 7-8)

Update 2026-12-22 (#129, closed): S1 passes. With every frame from 300 to 800 captured, both show the same 34 pictures for the same lengths,
the reference 7 frames earlier (was 22-26 before the 68EC020 timing). What is left is boot time, mostly the dark grey screen (69 frames
here, 50 there): (1) the 68EC020 charges 2 clocks too many for an instruction with an (An), (An)+ or -(An) operand (measured: `cmp (a4)+`
8 clocks against 6.25, the ROM's search for resident modules), a change for `rc-m68k` in retroclawd-core that takes the offset to 3 frames;
(2) the reference's A1200 takes 27 % longer than ours for a blit that reads through channel A or B (A->D, AD+B, ACD, ABCD; C->D, D and no
channel agree), which would make our boot earlier still; not modelled.

Update 2026-12-06 (later): the icon animation is not different, it is early. Every reference frame from 420 to 800 matches one of our frames exactly (0 pixels; `FRAMEDIR`
in `examples/probe.rs`), the cycle repeats every ~204 frames in both, and the reference is ahead of ours by a constant 22-26 frames (reference 440 = ours 462, 460 = 486,
640 = 666, 680 = 706). So Kickstart 3.1 starts its animation about half a second earlier there: a boot-time difference, not a rendering one. Frame 700 only samples a different phase.

Update 2026-12-06: the displacement was DIWHIGH (fact V19) and the DDF fetch count (fact V18); the missing text was BLTCON0L (fact B3: Kickstart 3.1 writes each plane's
minterm byte to $DFF05B, which was ignored, so the text was drawn in pen 0). Logo and text now match; at frame 700 2814 of 206640 pixels still differ, all in the floppy icon,
which shows a different phase of its animation (disk-insert timing; the picture repeats a cycle). Kickstart 3.1 boots to its insert-disk screen in the reference at frame 250. Earlier text, before the fix: ours drew the same images shifted right by 145 pixels and wrapped along the
70-byte lines, without the text (manifest `amiga-1200`, scenario S1, known gap). What was ruled out by probes against the reference on the A1200: the palette
writes (p50, 0 pixels differ), the blitter table (`p15_blit`, same cases on the A1200), 600 random 68020 cases of MULx.L, DIVx.L, the bit-field
instructions, EXTB.L and scaled indexing (`gen_cpu020_probe.py`, p51), unaligned accesses (same generator), memory contents of probes that fill the planes
(equal over the whole plane region).

What blocks finding it: in the reference's A1200 a probe's bitplane pointers are set once (by the Copper at the first frame or by the CPU) and then keep
running from frame to frame by 8000 bytes (200 lines of 40) whatever the Copper list or the CPU writes later, so a picture probe is right only at the first
displayed frame (probes p53-p57 show it with address-valued planes; at frame 80 the offset is 0 and it grows 8000 a frame). The Copper does restart its list every
frame there (p58, a colour set at the top of the frame), and a mid-frame move to BPL1PT changes plane 1 for the rest of that frame. The same probe code on the A500
is not affected. Questions for the owner: (1) is this a reference quirk (then picture probes on the A1200 must be captured at the first displayed frame, which
needs probes that start within a fixed number of frames) or is a hardware rule missing here (for instance when a pointer write takes effect while the plane DMA
runs)? (2) May a Kickstart 3.1 trace (our run against the reference, by the copper list the system builds) be taken with a private build of the reference
(as the Sega CD's was)?

## A1200 disk sweep (2026-12-07, with the 68EC020 timing, `docs/sweep-a1200.md`)

341 images, 900 frames each: no panic, no stop; 202 changing, 124 still, 12 black, 1 refused (an image that is not 901120 bytes), 2 without a disk. Of the 338 compared with the
reference, 304 are within 10 of 255 mean luminance (297 before the timing) and 11 are above 30 (18 before). The three disks that turned black (9041, 9134, 9239) are black in the
reference too. 9051 (Ball Raider) now runs its intro as the reference does. Above 30:

* worse than before: 9121 (Deluxe Galaga). The reference ends in "Software Failure #80000004" (illegal instruction), as we did before; now we run past it into a garbage
  screen. Cause not established; stale instruction cache words, which we do not model, would fit;
* the program's own bug: 9223 (Narc trainer) sets only the low byte of a `dbf` counter left over from `AllocMem`, so the bar height depends on what Kickstart left in D1;
* not explained: 9032, 9117, 9164, 9255, 9309, 9318, 9328, 9334, 9349 (9255 and 9328 looked like animation phase before the timing; not looked at again).
