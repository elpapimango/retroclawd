# Amiga 500, 1200, then CDTV and CD32: design

Status: **draft for owner approval**. No implementation code written. Date: 2026-12-03.

Brief (owner, 2026-12-03): add the Amiga 500 and the Amiga 1200; the CDTV and the CD32 are the targets after them. Order: A500, A1200, then
CDTV and CD32. Kickstarts: **1.3 and 2.04 on the A500, 3.1 on the A1200** (3.0 as an alternate). Reference: a RetroArch core (PUAE, Amiberry
or WinUAE-based cores are installed) rather than MAME, which is slow; Denise (`Emulators\denise_win64_v2.9`) is for looking at things.
Firmware comes from the owner's RomM server and the RetroArch `system` folder.

## Claim labels

As in the Genesis and Sega CD designs: **[R]** repository or server fact read 2026-12-03; **[H]** hardware fact from a named document;
**[H?]** from memory, never coded until sourced; **[O]** observed in a reference by a probe; **[P]** proposal; **[D]** datasheet. Every hardware
fact goes into `machines/amiga/docs/hardware-facts.md` with its label and source. A register or address with no fact stops the machine with a
bounded report. Clean-room rules unchanged: reference emulators are black boxes; no source, table or comment is copied from any of them.

## 1. Starting point [R]

- **Firmware**: all Kickstarts for the A500 and A1200 are on RomM and hash-identical to the RetroArch `system` folder
  (`docs/firmware-wanted.md`): 1.3 `891e9a54...`, 2.04 `c5839f5c...`, 3.1 `e2154572...`, alternates 1.2 and 3.0. CD32 and CDTV ROMs (and the
  CD32 and CDTV extended ROMs) are in the RetroArch folder only; they go to RomM before their slices.
- **Software**: RomM platform `amiga` (id 8) now lists **176 entries** (2026-12-03): 175 ADF images of 901120 bytes (many titles in several
  copies) and one of 934912 bytes; CD32 and CDTV (platforms 10, 38) and Amiga CD (9) still list 0. None of the 176 names carries `AGA`, so the AGA
  titles the owner added are not visible yet (or are named differently): to re-check before slice 11. Our own test programs (`rcasm --cpu 68000`,
  hunk executables and ADF disks written with `rc-amiga`) remain the main test material; the RomM disks are a boot sweep like the Sega CD's ten discs.
- **CPU**: `rc-mc68000` is bus-cycle exact (SingleStepTests, used by Atari ST and Mega Drive). The retroclawd-core repository (local clone, `retroclawd-core`, main) already holds `rc-m68k` 0.1.3 (68000, 68010, 68020 and 68030 integer units, instruction-exact), `rc-pmmu` (68030 PMMU with a restartable `Bus::translate` hook) and `rc-m68881` (FPU), and `rc-amiga` (hunk, ADF). **Not modelled in `rc-m68k`** (its own doc comment): prefetch queue and cycle timing (`step` returns an estimate), the instruction and data caches (control registers are only stored) and the 68030's burst and dynamic bus sizing. This workspace does not use `rc-m68k` yet (its lockfile holds only `rc-mc68000` and `rc-amiga`).
- **Reference**: `puae_libretro.dll` (also `puae2021_libretro.dll`, `amiberry_libretro.dll`) in `RetroArch-Win64\cores`, driven by
  `rctools/scripts/libretro_run.py --no-game --system-dir D --option puae_model=A500|A1200 --option puae_kickstart=kick34005.A500|...`.
  Checked 2026-12-03 [O]: A500 1.3, A500 2.04 and A1200 3.1 boot to their insert-disk screens; two runs give byte-identical pictures and
  `--out-ram` dumps (A500: 512 KiB chip RAM; A1200: 2 MiB).
- **Formats and tools** already available: `rc-amiga` (hunk, ADF with OFS/FFS). Not available: CD images are in the shared `disc` crate
  (Sega CD, PC Engine CD) for the CD32 and CDTV later.

## 2. Approaches considered

1. **A new family `machines/amiga` (crate set like the others), custom-chip crates written from documentation and probes** [P, recommended].
   Agnus (DMA slots, copper, blitter), Denise (bitplanes, sprites, playfield priority, collisions), Paula (4 audio channels, disk DMA,
   interrupts, UART), 8520 CIAs (a new chip, or the existing `mos6526`-style CIA of the Commodore family if its register set fits),
   Gary and the RTC. One bus-cycle scheduler like the Atari ST's. Cost: the largest build in the repo; every fact needs a probe.
2. **Sit in the `commodore` family** (the Amiga is a Commodore machine): shares nothing useful (the C64 chips are 8-bit and share no code with
   the custom chips) but keeps the one-family-per-maker layout. A family is a directory, so this is a naming choice, not a technical one.
3. **Functional first (a frame-based picture, instant DMA), accurate later**, as the Sega CD did. Cheaper to the first boot, but Kickstart
   and nearly all software poll beam position and blitter busy; a frame-level machine stalls in Kickstart's own start-up (it waits for
   vertical blank and counts raster lines). Rejected as a starting point; the design is cycle-based from slice 1, with cheap shortcuts
   (blitter finishing in one slot burst) allowed behind `--execution-mode fast`, as the Atari ST and the Genesis do.

Recommendation: 1 and 3's cycle-based core, family directory `machines/amiga` (owner may prefer `commodore`: a rename later is mechanical).

## 3. Decisions [P]

- **Machine ids** in one plugin library `amiga_machine_plugin`: `amiga-500` (OCS), `amiga-500plus` (ECS, 1 MiB chip, Kickstart 2.04 default),
  `amiga-1200` (AGA); later `amiga-cdtv` and `amiga-cd32` (same plugin, more profiles). A500 with Kickstart 1.3 or 2.04 is the same id; the ROM
  is the `rom_kickstart` file option (`--firmware auto` picks 1.3 for `amiga-500`, 2.04 for `amiga-500plus`, 3.1 for `amiga-1200`; `--rom-kickstart` or
  the RomM name overrides; 1.2 and 3.0 are accepted alternates).
- **Configurable like the owner's real machines (owner, 2026-12-03)**: the hardware is a set of options, not a fixed profile.
  - **Memory**: `chip_ram` 512 KiB / 1 MiB / 2 MiB (OCS Agnus decodes 512 KiB, ECS 1 or 2 MiB, AGA 2 MiB); `slow_ram` (the `$C00000` "ranger"
    memory, up to 1.75 MiB / 1792 KiB); `fast_ram` (Zorro II autoconfig RAM from `$200000`, up to 8 MiB; the A1200's 32-bit fast RAM is a separate
    option). Defaults: A500 512 KiB chip + 512 KiB slow (the owner's minimum), A500+ 1 MiB chip, A1200 2 MiB chip. Memory that needs autoconfig
    (Zorro II fast RAM) is configured by Kickstart's expansion library, so the autoconfig protocol (`$E80000`) is part of the machine.
  - **CPU**: `cpu = 68000 | 68010 | 68020 | 68030` (A500 default 68000, A1200 default 68EC020), `cpu_clock` (a multiplier; the owner's accelerators ran
    faster), and `fpu = none | 68881 | 68882` for the 68030. The 68010 and 68030 cards are modelled as the CPU replacing the 68000 on the A500's bus
    (a 68030 card with its own 32-bit fast RAM is an option set, not a separate emulation of the card).
  - **Floppies**: up to four (`--floppy0..3`, the 3 external drives), 880 KiB ADF.
  - **Hard disks**: the **Commodore A590** on the A500 side (owner's machine: a 20 MB drive; it hangs on the expansion port, carries a hard disk
    controller, a DMA chip and its own autoboot ROM, with an optional RAM expansion [H?]) and the A1200's internal IDE (Gayle), both as raw `.hdf`
    images. The A590's boot ROM is firmware this project does not hold yet (section 10).
  A selection the hardware cannot do (a 68030 with the 24-bit A500 address bus and no mapping, chip RAM beyond what the Agnus decodes) is
  refused with a message naming the combination, never silently adjusted.
- **A500 model** (slices 1 to 9): 68000 at 7.093790 MHz (PAL) and 7.159090 MHz (NTSC), OCS Agnus and Denise, Paula, two 8520 CIAs, a Kickstart ROM of
  256 or 512 KiB mapped at `$F80000` and overlaid at `$000000` until CIA-A's OVL bit clears, the real-time clock at `$DC0000`, Gary's address decoding with
  an unmapped region that stops the machine until a fact exists. `--region pal|ntsc`; `--execution-mode fast|accurate`.
- **A1200 model** (slices 11 to 14): 68EC020 at 14.18 MHz (24-bit address space; with `cpu = 68030` the full 32 bits), AGA chipset (Alice, Lisa:
  24-bit colour, 8 bitplanes, 64-bit fetch, new sprite widths), 2 MiB chip RAM, Gayle (IDE and PCMCIA register decoding and the interrupt), Kickstart
  3.1 at `$F80000`, 32-bit fast RAM (the owner ran 8 MiB; `fast_ram` up to 8 MiB at `$200000`, a larger 32-bit region later). IDE hard disks as raw images are
  in the A1200 slices because Workbench 3.1 boots from them.
- **Media**: ADF floppies through the `rc-amiga` format crate (read, then write, like the Atari ST: Paula's disk DMA with MFM encode and
  decode; the drive model is the Atari ST's lesson: a rotation model with a fixed track length in the machine, an index pulse and a motor
  spin-up). `--floppy0..3`, `.adf`, `.adz` (gzip), `.dms` later and `.ipf` only if the owner supplies a decoder policy (no library is
  vendored). A `.hdf` for IDE and for the A500's own HD (an option) is in the later slices.
- **Input**: keyboard through CIA-A serial with the Amiga key codes (a keymap file `us-amiga`, like `us-c64`), mouse (quadrature on
  `JOY0DAT`, buttons on CIA-A and `POTGOR`), two joystick ports.
- **Audio**: Paula's four 8-bit DMA channels with period, volume and the hard left/right pairing (0 and 3 left, 1 and 2 right), the audio
  attach modes, and a low-pass filter as the machine has (the LED filter on the A500).
- **Picture**: 8 bitplanes max AGA, 5 or 6 OCS (HAM, EHB), a frame buffer in hires or lores pixels with the machine's overscan window; the
  canvas is documented in the facts file. Interlace weaves two fields like the Genesis `interlace_output=weave`.
- **Save states**: RCST envelope with Kickstart and chip identity checks, as every other machine here.

## 4. Slices (each ends with something running and a fact list)

| # | Slice | Done when |
|---|---|---|
| 1 | Skeleton: bus, ROM overlay, chip RAM, CIAs (timers, TOD, serial), Gary map, interrupt controller (`INTENA`/`INTREQ`), 68000 reset | Kickstart 1.3 executes to its first `LoadView` and the diagnostic screen colour changes appear |
| 2 | Agnus DMA scheduler: slot table, bitplane, refresh, copper, disk, audio, sprite slots; the beam counter (`VPOSR`, `VHPOSR`) | beam reads agree with PUAE at a set of probe points |
| 3 | Copper and playfield (Denise): OCS bitplanes lores and hires, scroll, dual playfield, colours | Kickstart 1.3 insert-disk screen equals PUAE's |
| 4 | Blitter (copy, fill, line, with the channel-slot cost) and sprites, collisions | probe cards match PUAE memory and picture |
| 5 | Paula: audio DMA, interrupts, UART; sound out | tone card matches PUAE by pitch and level |
| 6 | Floppy: ADF read, MFM DMA, the CIA drive control, motor and index; boot a Workbench 1.3 disk made by us | a self-made boot disk runs; ADF write |
| 7 | Keyboard and mouse and joystick, RTC, region, 2.04 compatibility (`LoadView`, the ROM's different start-up), 1 MiB chip, slow RAM | Kickstart 2.04 screen, typed input in a program |
| 8 | HAM, EHB, interlace, genlock bits, ECS Denise/Agnus features (the `BEAMCON0` modes, 1 MiB chip) | picture cards; 1.3 and 2.04 both |
| 9 | Save states, `--execution-mode fast`, fuzz and sweep, manifest `machines/amiga/amiga-500.manifest.toml` | A500 exit table |
| 10 | **Core work** in `retroclawd-core` (below): cycle timing and caches for the 68010/68020/68030, then published and taken here | `rc-m68k` timing tests pass; a 68010 and a 68030 A500 run the same probes as the 68000 |
| 11 | 68EC020/68030 on the A1200 bus (`rc-m68k`, `rc-pmmu` hook), 24-bit/32-bit memory maps, the cache registers, Gayle ID | Kickstart 3.1 reaches its insert-disk screen |
| 12 | AGA: Lisa/Alice: 8 bitplanes, 24-bit palette, fetch widths and burst modes, sprite widths, HAM8, scrolling | AGA pictures equal PUAE's |
| 13 | Gayle IDE (`.hdf`), PCMCIA (register stubs), the A1200 keyboard and CIA changes | Workbench 3.1 boots from a made HDF |
| 14 | Timing pass for the 020 (clock estimates, chip RAM wait states), manifest `amiga-1200.manifest.toml`, benchmarks | A1200 exit table |
| 15 | CDTV: the extra hardware (DMAC, 6525 PIA, CD drive protocol, the extended ROM), disc via the shared `disc` crate | the CDTV ROM boots a disc |
| 16 | CD32: Akiko (chunky-to-planar, CD controller, NVRAM), the CD32 pad, the extended ROM, FMV cartridge (later) | the CD32 ROM boots a disc |

Slices 15 and 16 are scoped properly in their own design pass once the A1200 exists (they reuse its AGA chipset and the CD stack from the
Sega CD); this document only reserves them.

## 5. Verification

- **Oracle**: the PUAE core by `libretro_run.py` (pictures, `--out-ram` for the 512 KiB or 2 MiB chip RAM, audio, input). A second core
  (WinUAE-based or Amiberry) is the tie-break; where two disagree the rule of PC Engine and the Sega CD applies: the probe decides, and a
  disagreement is recorded, not hidden. MAME is available for a fact only the hardware documentation settles.
- **Probe programs** of our own (68000 assembly via `rcasm`, booted as an ADF made with `rc-amiga`): they set up a copper list, DMA, a blit
  or a timer and leave results in chip RAM, dumped from PUAE and from us and compared byte for byte (the Atari ST timing-probe method and
  the Sega CD probe discs). They are the source of `[O]` facts.
- **Self-made diagnostics**: Kickstart's own start-up is the first test; then a tone card, a colour-bar copper card and the planned S1-S7
  scenarios of `docs/new-machine-playbook.md` for each machine id. Goldens never committed (RomM by hash or a local folder).
- Third-party diagnostics (the free **Amiga Test Kit**, and AROS ROMs as a free Kickstart) only after their licence is read and hash-pinned like
  Dead Test; AROS needs its own two ROMs, listed in `docs/firmware-wanted.md`.
- `rc-m68k` cycle estimates are not verified against anything; slice 13 measures them with probes on PUAE (`cpu_cycle_exact` option).

## 6. Generic host changes this needs (not ABI changes)

- **Four floppy drives** and hard-disk (`.hdf`) options: the `--floppy0..3` option names, as `--acsi0..7` did for the ST.
- **A 16-bit keyboard layout file** for the Amiga raw key codes, in `assets/keymaps/`, and a `us-amiga` symbolic layout.
- **Firmware lookup**: `machines/amiga/firmware.toml` (A500: 1.3 then 2.04 and 1.2 as alternate; A1200: 3.1 then 3.0), embedded like the
  others, and the registry rerun (`rctools/scripts/firmware_registry.py`); the unit test already fails when a hash is missing.
- **Frame canvas**: the Amiga picture is up to 720x568 interlaced; the host takes any frame size already (Atari ST overscan, Sega CD H40).

## 7. Exit criteria ("functioning emulator")

A500: Kickstart 1.3 and 2.04 boot to the insert-disk screen like PUAE (picture exact or within a documented tolerance), a self-made
Workbench-style boot disk loads and runs a hunk program, keyboard, mouse, joystick, sound, ADF write; manifest rows pass or are known gaps
with evidence; fast and accurate modes both boot. A1200: the same with 3.1, AGA pictures, an HDF boots. Then CDTV and CD32.

## 8. Non-goals and parked

- Software compatibility with copy-protected games, IPF, the Zorro bus, accelerators, Picasso/CyberGraphics RTG, SCSI and the A2000/A3000/A4000
  (they share the chipset and may follow), floppy-drive sounds, the A590 and the A501 beyond a plain RAM option, and the 68030/68040/68060.
- Cycle-exact A1200 CPU timing (slice 13 is an estimate pass; exactness is parked until a reference supports it).

## 9. Risks

- **Cycle exactness of the A500** is the largest cost: the DMA slot table, copper and blitter slots and CPU waits on chip RAM decide whether
  demos and many games run; `fast` mode is the escape for ordinary software.
- **No Amiga game disks on RomM**: we may test only against our own programs and Kickstart; we can ask for disks later.
- **`rc-m68k` has no cycle timing and no bus errors**: an A1200 program that trips a bus error or depends on 020 timing cannot be right
  until the core grows them (a core change in `retroclawd-core`, a separate repository published on crates.io).
- **PUAE core options** change the machine (CPU speed, blitter "immediate", collision level, chip RAM): the capture script must pin every
  option, as the Atari 8-bit libretro script does; the run is reproducible only with the options listed in the manifest.
- **Fact sources**: the Amiga Hardware Reference Manual (3rd edition) is the primary document; whether it is available to read is
  open (see below).

## 10. Owner decisions (2026-12-03) and what is still open

Decided:
1. Family directory `machines/amiga`.
2. No Amiga Hardware Reference Manual or AGA documents to hand: facts come from probes on the reference cores plus what search finds, labelled
   `[O]`/`[H?]` accordingly. (Section 9: this makes hardware facts slower to source than the Mega-CD's.)
3. Games: RomM platform `amiga` holds the owner's disks (176 entries, section 1). AGA titles run on the A1200 and not on the A500: a boot sweep
   of the AGA disks on the A1200 profile is a slice 12 check, and "refuses or fails on the A500" is expected behaviour there, not a bug.
4. Memory: 512 KiB chip + 512 KiB slow is the A500's minimum; the owner's machines had 1 MiB chip (an A500+), slow RAM and, on the A1200, 2 MiB chip
   and a large fast RAM. All are options (section 3). Four floppy drives, an external hard disk, a 68010 card on the A500 and a 68030 on the
   A1200 are to be supported.
5. **Core work is in scope** ("fix what is needed in the core repo"): see section 11.

Decided later the same day: the sizes are **2 MB slow and 8 MB fast** (the A500's slow RAM tops out at 1.75 MiB, Zorro II fast RAM at 8 MiB); the
A500's external disk was an **A590 with a 20 MB drive**; the A500's CPU card is unknown (a 68010 or a 68020, the owner does not remember), the A1200's
was a **68030** (a 68040 was wanted, never fitted: **68040 is a non-goal** for now, the `cpu` option leaves room for it).

Still open:
- **A590 firmware**: it autoboots from its own ROM, which neither RomM nor the RetroArch `system` folder holds (searched 2026-12-03: no `590`, `2091` or
  `scsi` Amiga ROM there; only an unrelated `fx-scsi.rom`). Without it a Kickstart 1.3 A500 cannot boot a hard disk through the A590: the owner is asked
  to add the A590 ROM (and the A2091's, which shares the DMA chip) to RomM. Fallback if none can be had: a plain autoconfig `.hdf` device defined by us (what the UAE
  cores offer), not the A590 itself.
- **Facts about the A590** (its controller's registers, the DMA chip, autoconfig IDs and the RAM socket) come from documentation we do not hold; the owner's
  tip is the Amiga Resource site (https://amiga.resource.cx/), to be read and cited fact by fact (`[H]` with the page named) before any register is coded.
- The CPU card choice for the A500 (68010 or 68020) is not needed to start: both are options of the same `cpu` setting.
- AGA disks on RomM: none carry `AGA` in the name yet (section 1).

## 11. Core repository work (`retroclawd-core`, a separate repo on crates.io)

What the machine needs from the CPU crates and what exists today (local clone, 2026-12-03):

| Need | State | Work |
|---|---|---|
| 68000 on the A500 | `rc-mc68000`: bus-cycle exact | none (the Atari ST and Genesis already use it) |
| 68010 (loop mode, vector base, `MOVEC`) | `rc-m68k`: instruction-exact; no timing | cycle timing and the 68010 loop mode (it executes a tight `DBcc` loop from its prefetch queue: visible in copper-wait and blitter-wait loops) |
| 68EC020 / 68020 | instruction-exact; estimated clocks; no caches | 020 prefetch queue and cycle timing, the 256-byte instruction cache (the Amiga's busy-wait and self-modifying code depend on it), 24-bit address mask for the EC |
| 68030 + PMMU + FPU | `rc-m68k` 0.1.3, `rc-pmmu` 0.1.0 (restartable bus errors via `Bus::translate`), `rc-m68881` 0.1.0 | 030 instruction and data caches, burst fill, dynamic bus sizing (an 8/16-bit target, the A1200's 32-bit chip bus is 16-bit), timing |
| Bus errors and exact address-error frames | bus errors through `translate`; address-error frame fields "as far as known" | verified against probes on the reference cores |
| Cycle-exact bus interface for the machine | `mc68000` reports bus transactions; `rc-m68k` returns a clock estimate | a bus-transaction interface (read/write cycles with a size and address, so the Agnus slot scheduler can stall the CPU as it does the 68000) |

The order: slice 10 does the 68010 and 68030 bus-cycle work needed by the A500 accelerator cards and the A1200; the 020 timing needed by slice 14
follows. Each change is a release of `rc-m68k` (and `rc-pmmu`), then the workspace dependency is bumped. The reference for CPU timing is the
PUAE core's cycle-exact mode (`puae_cpu_multiplier`, `puae_cpu_compatibility = exact`) as a black box, as for everything else.
