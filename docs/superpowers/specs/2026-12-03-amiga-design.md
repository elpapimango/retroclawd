# Amiga 500, 1200, then CDTV and CD32: design

Status: **A500 usable 2026-12-06** (branch `amiga-a500-usable`, plan `docs/superpowers/plans/2026-12-05-amiga-a500-usable.md`: sprites, audio, floppies, input, clock, NTSC, picture modes, ECS A500 Plus, save states, fast mode, fuzz, sweep). The A1200 (AGA) is the next plan. Original status: draft for owner approval (revised 2026-12-03: stock hardware only).

Brief (owner, 2026-12-03): add the Amiga 500 and the Amiga 1200, then the CDTV and the CD32. Kickstart **1.3 and 2.04 on the A500, 3.1 on the
A1200**. Stock hardware first: **no hard disk, no 68030 or 68040, no accelerators**. Once these boot and run games, next steps are decided then.
Default memory: A500 **1 MB slow and 1 MB fast**, A1200 **2 MB chip and 2 MB fast**, on top of the A500's own 512 KiB chip RAM. Reference: a RetroArch core (PUAE; Amiberry and a WinUAE-based
core are installed too), not MAME, which is slow; Denise (`Emulators\denise_win64_v2.9`) is for looking at things. Firmware from the owner's
RomM server and the RetroArch `system` folder.

## Claim labels

As in the Genesis and Sega CD designs: **[R]** repository or server fact read 2026-12-03; **[H]** hardware fact from a named document; **[H?]**
from memory, never coded until sourced; **[O]** observed in a reference by a probe; **[P]** proposal; **[D]** datasheet. Every hardware fact goes
into `machines/amiga/docs/hardware-facts.md` with its label and source. A register or address with no fact stops the machine with a bounded
report. Clean-room rules unchanged: reference emulators are black boxes; no source, table or comment is copied from any of them. The owner has
no Amiga Hardware Reference Manual to hand; facts come from probes on the reference cores and from search (the owner's tip:
https://amiga.resource.cx/, read and cited page by page).

## 1. Starting point [R]

- **Firmware**: the A500 and A1200 Kickstarts are on RomM and hash-identical to the RetroArch `system` folder (`docs/firmware-wanted.md`): 1.3
  `891e9a54...`, 2.04 `c5839f5c...`, 3.1 `e2154572...`; alternates 1.2 and 3.0. CD32 and CDTV ROMs (and their extended ROMs) are in the RetroArch
  folder only; they go to RomM before their slices.
- **Software**: RomM platform `amiga` (id 8) lists **176 entries** (2026-12-03): 175 ADF images of 901120 bytes (many titles in several copies)
  and one of 934912 bytes. CD32 and CDTV platforms list 0. None of the 176 names carries `AGA`, so the AGA titles the owner added are not
  visible yet (or are named differently): to re-check before slice 11. AGA titles run on the A1200 and not on the A500; on the A500 they are
  expected to fail. Our own probe programs (`rcasm --cpu 68000`, hunk and ADF through `rc-amiga`) remain the main test material; the RomM
  disks are a boot sweep like the Sega CD's ten discs.
- **CPU**: `rc-mc68000` is bus-cycle exact (SingleStepTests; Atari ST and Mega Drive use it): the A500. The local retroclawd-core holds `rc-m68k`
  0.1.3 (68000 to 68030 integer units, instruction-exact; no prefetch or cycle timing, no caches; clocks are an estimate): the A1200's 68EC020.
  This workspace does not use `rc-m68k` yet.
- **Reference**: `puae_libretro.dll` (also `puae2021_libretro.dll`, `amiberry_libretro.dll`) in `RetroArch-Win64\cores`, driven by
  `rctools/scripts/libretro_run.py --no-game --system-dir D --option puae_model=A500|A1200 --option puae_kickstart=kick34005.A500|...`. Checked
  [O]: A500 1.3, A500 2.04 and A1200 3.1 boot to their insert-disk screens; two runs give byte-identical pictures and `--out-ram` dumps.
- **Formats**: `rc-amiga` (hunk, ADF with OFS and FFS) is in the lockfile. CD images (CDTV, CD32) are the shared `disc` crate.

## 2. Approaches considered

1. **A new family `machines/amiga`, custom-chip crates written from documentation and probes** [P, recommended; the owner chose the family name].
   Agnus (DMA slots, copper, blitter), Denise (bitplanes, sprites, priority, collisions), Paula (audio, disk DMA, interrupts, UART), 8520 CIAs, Gary
   and the RTC; one bus-cycle scheduler like the Atari ST's. The largest build in the repo; every fact needs a probe.
2. **Inside `commodore`**: shares no useful code with the C64 chips; a naming choice only. Not taken.
3. **Frame-based first, accurate later** as the Sega CD did. Rejected as a starting point: Kickstart polls the beam position and blitter-busy
   and stalls in its own start-up on a frame-level machine. The design is cycle-based from slice 1; shortcuts (a blit finishing in one burst) are
   allowed behind `--execution-mode fast`, as the Atari ST and the Genesis do.

## 3. Decisions [P]

- **Machine ids** in one plugin library `amiga_machine_plugin`: `amiga-500` (OCS, 68000), `amiga-1200` (AGA, 68EC020); later `amiga-cdtv`
  and `amiga-cd32`. An `amiga-500plus` (ECS, 1 MiB chip) is a cheap variant of the A500 profile that falls out of the ECS slice (slice 8); it
  is not a goal by itself.
- **Kickstart**: the file option `rom_kickstart`; `--firmware auto` picks 1.3 for `amiga-500` (2.04 with `--kickstart 2.04`, or by passing
  the file), 3.1 for `amiga-1200`; 1.2 and 3.0 are accepted alternates.
- **Memory as options, stock defaults**: `chip_ram` (A500 512 KiB, A1200 2 MiB; the A500 option 1 MiB arrives with ECS), `slow_ram` (the
  `$C00000` memory, default **1 MiB** on the A500, none on the A1200 (the A1200 has no such memory in stock form), 0 to 1.75 MiB), `fast_ram`
  (Zorro II autoconfig RAM from `$200000`, default **1 MiB on the A500 and 2 MiB on the A1200**, 0 to 8 MiB; on the A1200 it is 32-bit). Fast RAM is announced through the autoconfig protocol (`$E80000`), so that protocol is
  part of the machine. A combination the hardware cannot do is refused with a message naming it.
- **CPU**: stock only: 68000 at 7.093790 MHz PAL / 7.159090 MHz NTSC on the A500; 68EC020 at 14.18 MHz (24-bit address space) on the A1200.
  No `cpu` option for now (a later one would offer 68010 to 68030; the 68040 and accelerator cards are not goals).
- **A500 model** (slices 1 to 8): OCS Agnus and Denise, Paula, two 8520 CIAs, a 256 or 512 KiB Kickstart at `$F80000` overlaid at `$000000` until
  CIA-A's OVL bit clears, the real-time clock at `$DC0000`, Gary's address decoding (an unmapped region stops the machine until a fact exists).
  `--region pal|ntsc`; `--execution-mode fast|accurate`.
- **A1200 model** (slices 10 to 12): AGA (Alice, Lisa: 24-bit colour, 8 bitplanes, 64-bit fetch, wider sprites), Gayle's registers and ID (so
  Kickstart 3.1 finds no disk controller and goes on; the IDE disk itself is not emulated), Kickstart 3.1 at `$F80000`, PCMCIA as register stubs.
- **Floppies**: ADF through `rc-amiga`, read then write (Paula's disk DMA, MFM encode and decode; a rotation model with a fixed track length, an
  index pulse and motor spin-up, the lesson of the Atari ST). One internal drive by default; `--floppy0..3` allows up to four (cheap once one works).
  `.adz` (gzip) too; `.dms` and `.ipf` are later (no decoder is vendored).
- **Input**: keyboard through CIA-A serial with Amiga raw key codes (keymap `us-amiga`, like `us-c64`), mouse (quadrature on `JOY0DAT`, buttons on
  CIA-A and `POTGOR`), two joystick ports.
- **Audio**: Paula's four 8-bit DMA channels, period, volume, hard left/right pairing, attach modes, the A500's LED low-pass filter.
- **Picture**: lores, hires and interlace (a weave option like the Genesis); 5 or 6 bitplanes OCS (HAM, EHB), 8 bitplanes AGA; the canvas
  and overscan window documented in the facts file.
- **Save states**: RCST envelope with Kickstart and chip identity checks, like every other machine here.

## 4. Slices (each ends with something running and a fact list)

| # | Slice | Done when |
|---|---|---|
| 1 | Skeleton: bus, ROM overlay, chip RAM, CIAs (timers, TOD, serial), Gary map, interrupt controller, the 68000 reset | Kickstart 1.3 runs to its first `LoadView`; the colour-screen diagnostics appear |
| 2 | Agnus DMA scheduler: slot table, bitplane, refresh, copper, disk, audio, sprite slots; the beam counter (`VPOSR`, `VHPOSR`) | beam reads agree with PUAE at probe points |
| 3 | Copper and playfield (Denise): OCS bitplanes lores and hires, scroll, dual playfield, colours | Kickstart 1.3's insert-disk screen equals PUAE's |
| 4 | Blitter (copy, fill, line, with the channel-slot cost), sprites, collisions | probe cards match PUAE memory and picture |
| 5 | Paula: audio DMA, interrupts, UART; sound out | a tone card matches PUAE by pitch and level |
| 6 | Floppy: ADF read, MFM DMA, CIA drive control, motor and index; boot a boot disk made by us; ADF write; up to four drives | our boot disk runs; one RomM game boots |
| 7 | Keyboard, mouse, joystick, RTC, region, Kickstart 2.04 (its different start-up), slow RAM and Zorro II fast RAM with autoconfig | 2.04 screen; typed input in a program; the memory defaults visible in the ROM's memory list |
| 8 | HAM, EHB, interlace, ECS Denise and Agnus features (`BEAMCON0` modes, 1 MiB chip), `amiga-500plus` | picture cards; a sweep of RomM games on 1.3 and 2.04 |
| 9 | Save states, `--execution-mode fast`, fuzz and sweep, manifest `machines/amiga/amiga-500.manifest.toml` | A500 exit table |
| 10 | 68EC020 through `rc-m68k` (24-bit bus, the cache registers as stored values), the A1200 memory map and Gayle's ID | Kickstart 3.1 reaches its insert-disk screen |
| 11 | AGA (Lisa/Alice): 8 bitplanes, 24-bit palette, fetch widths and burst modes, sprite widths, HAM8, scrolling | AGA pictures equal PUAE's; the AGA games on RomM boot |
| 12 | A1200 timing pass (clock estimates, chip RAM wait states), manifest `amiga-1200.manifest.toml`, benchmarks | A1200 exit table |
| 13 | CDTV: the extra hardware (DMA chip, 6525 PIA, CD drive protocol, the extended ROM), disc through the shared `disc` crate | the CDTV ROM boots a disc |
| 14 | CD32: Akiko (chunky-to-planar, CD controller, NVRAM), the CD32 pad, the extended ROM | the CD32 ROM boots a disc |

Slices 13 and 14 are scoped properly in their own design pass once the A1200 exists (they reuse its AGA chipset and the CD stack of the Sega
CD); this document only reserves them.

## 5. Verification

- **Oracle**: the PUAE core through `libretro_run.py` (pictures, `--out-ram` for the chip RAM, audio, input). A second core (WinUAE-based or
  Amiberry) is the tie-break; where two disagree the PC Engine and Sega CD rule applies: the probe decides and the disagreement is recorded.
  The capture script pins every core option (model, Kickstart, CPU speed, blitter mode, collision level, chip RAM, region), as the Atari 8-bit
  libretro script does; a result counts only with its options listed in the manifest.
- **Probe programs** of our own (68000 assembly through `rcasm`, booted as an ADF made with `rc-amiga`): they set up a copper list, DMA, a blit or a
  timer and leave results in chip RAM, dumped from PUAE and from us and compared byte for byte (the Atari ST timing-probe method and the Sega CD
  probe discs). They are the source of `[O]` facts.
- **Scenarios**: Kickstart's own start-up first; then a tone card, a colour-bar copper card and the S1-S7 scenarios of
  `docs/new-machine-playbook.md` for each machine id. Goldens are never committed (RomM by hash or a local folder).
- Third-party diagnostics (the free Amiga Test Kit) and AROS only after their licence is read and hash-pinned like Dead Test.

## 6. Host changes this needs (not ABI changes)

- Floppy options `--floppy0..3` (as `--acsi0..7` did for the ST).
- A keymap file for the Amiga raw key codes in `assets/keymaps/` and a `us-amiga` symbolic layout.
- Firmware: `machines/amiga/firmware.toml` (A500: 1.3 then 2.04 and 1.2; A1200: 3.1 then 3.0), embedded like the others; rerun
  `rctools/scripts/firmware_registry.py` (the unit test already fails when a hash is missing).
- The frame canvas: up to 720x568 interlaced; the host already takes any frame size (Atari ST overscan, Sega CD H40).

## 7. Exit criteria ("functioning emulator")

A500: Kickstart 1.3 and 2.04 boot to the insert-disk screen like PUAE (exact picture or a documented tolerance); a self-made boot disk loads and
runs a hunk program; RomM games boot and run; keyboard, mouse, joystick, sound, ADF write; manifest rows pass or are known gaps with evidence;
fast and accurate modes both boot. A1200: the same with 3.1 and AGA pictures. Then CDTV and CD32. Next steps after that (hard disks, other
CPUs) are decided by the owner then.

## 8. Non-goals and parked

- **Hard disks** of any kind (the A590 and the A1200's IDE: parked until the machines run games; the A590's boot ROM is not on RomM or in the
  RetroArch folder, to be added then), **68010, 68030 and 68040**, accelerator cards, the 68881/68882, the PMMU, and with them the core work this
  would need in `retroclawd-core` (cycle timing and caches for the 68010/030, a bus-cycle interface for stalling the CPU: not needed for the stock
  68000; the A1200's 68EC020 runs on `rc-m68k`'s estimated clocks until slice 12 says otherwise).
- Software compatibility with copy-protected games, IPF, Picasso/CyberGraphics, SCSI, the A2000/A3000/A4000 (they share the chipset and may
  follow), floppy-drive sounds, and the cycle-exact A1200 CPU.

## 9. Risks

- **Cycle exactness of the A500** is the largest cost: the DMA slot table, copper and blitter slots and CPU waits on chip RAM decide whether
  demos and many games run; `fast` mode is the escape for ordinary software.
- **Fact sources**: no hardware manual to hand. Probes on PUAE settle behaviour; documentation facts (`[H]`) come from the Amiga Resource site
  and search. Slower than the Mega-CD's manual, and a fact with no source stays `[H?]` and is never coded.
- **`rc-m68k` on the A1200**: instruction-exact but untimed, no caches and no bus errors. Kickstart 3.1 may not care; software that depends on
  020 timing or the instruction cache can be wrong until the core grows them (a core change in `retroclawd-core`, a separate repository).
- **PUAE core options** change the machine; the manifest lists them all (section 5).
- **RomM disks**: the AGA titles are not visible yet; some games need more than stock hardware (a hard disk install, 1 MiB chip RAM): those are
  recorded as such, not as emulator bugs.

## 10. Owner decisions (2026-12-03)

1. Family directory `machines/amiga`.
2. No Amiga Hardware Reference Manual or AGA documents; facts come from probes and search (Amiga Resource tip).
3. The RomM `amiga` platform holds the owner's disks; AGA titles are for the A1200 and expected to fail on the A500.
4. Stock hardware first: no hard disk, no 030/040. Defaults: A500 512 KiB chip + 1 MiB slow + 1 MiB fast; A1200 2 MiB chip + 2 MiB fast (no slow RAM).
5. Order: A500, A1200, CDTV, CD32; Kickstart 1.3 and 2.04 on the A500, 3.1 on the A1200.

Open (none blocks slice 1): where the AGA disks are on RomM (none named `AGA` in the platform list yet); whether the A500 should offer a 1 MiB
chip option before slice 8 (it comes with ECS otherwise).
