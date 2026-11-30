# The timing oracle (Phase 3)

No document reachable from here gives the ST's cycle-level timing (Atari's hardware specification is behind a
Cloudflare challenge). Every timing fact of Phase 3 is therefore **observed**: a small 68000 program (a *probe*) runs in
Hatari 2.6.1 and in retroclawd, and the memory it leaves behind must be byte-identical. Facts found this way are
labelled `[O]` in `hardware-facts.md` and name their probe. Hatari is a black box: its source is never read, nothing of
it is copied.

## A probe

`timing/pNN_name.s`, assembled by `rcasm -c 68000 -f bin` to run at `$90000`. `timing/mkprobe.py` puts it on a blank
720K floppy whose boot sector is the shared stub `timing/stub.s` (`rcdisk boot`): the stub reads the body from side 0 of
cylinders 1.. with the XBIOS `Floprd` call (which names cylinder, side and sector; a BIOS `Rwabs` maps logical sectors
through TOS's own geometry and read other sectors than expected) and jumps to it. EmuTOS reads one sector per disk
revolution, so a track costs about two seconds of machine time and the boot about five: a probe says in its header
how many VBLs it needs.

The body runs in supervisor mode, sets `SR=$2700` once its setup is done (nothing else may run), writes its results to
`$C000-$FFFF` (16 KB, below the 64 KB limit of the scenario runner's memory dump; nothing else uses it once interrupts are
masked) and ends in `bra.s *`.

## The two sides

- Hatari: `rctools/scripts/capture_hatari_mem.py ROM FLOPPY VBLS ADDR LEN OUT.bin`. It starts Hatari with a debugger
  script (`--parse`) holding a breakpoint at VBL number VBLS whose action `savebin`s the memory and quits. Options used:
  `--machine st --memsize 1 --cpu-exact true --video-timing ws3 --monitor rgb --sound off --fast-forward on`, and an empty
  throw-away `--configfile`, so the user's configuration cannot change the result. `ws3` is Hatari's own default wake-up
  state (manual: "default ws3"); the other states are not modelled (plan decision 3). Verified 2026-10-22 with Hatari 2.6.1.
- retroclawd: `rc-scenarios run machines/atari/atari-st.manifest.toml` (a `memory` scenario per probe: the floppy as `disk`,
  `start`, `len`, the golden, `compare = exact`), and `tests/timing_probes.rs` (`run_probe`, `assert_matches_hatari`),
  which also takes the accuracy mode.

Goldens are Hatari's dumps (`RC_GOLDENS/atari-st/timing/pNN.bin`), never committed. To regenerate one:

```
timing/build.sh
python rctools/scripts/capture_hatari_mem.py <etos192uk.img> software/scenarios/timing/pNN.st VBLS 0xC000 LEN \
    ../goldens/atari-st/timing/pNN.bin --hatari <hatari.exe>
```

Then put the dump's SHA-256 in the manifest.

## Findings while building the harness

- Hatari's `--configfile` needs an existing file; `--monitor` takes `mono/rgb/vga/tv`.
- A boot sector is at most 480 bytes (`rcdisk boot`), hence the stub and the body on the following tracks.
- The first version read the body with `Rwabs` from logical sector 20 and got zeros in both emulators: EmuTOS seeks to
  the track `sector / 9`, not the cylinder, for that call. Explicit geometry (`Floprd`) removes the question.

## Later findings (Tasks 38 to 46)

- `--monitor mono` boots EmuTOS to a mono desktop; its frame is 501 lines of 224 clocks (P14, P15).
- A probe that needs an ACSI disk (P22) cannot boot from the hard disk: EmuTOS, in Hatari and in retroclawd alike, boots the
  hard disk's partitions when there are any and never runs boot code from it, and it then skips the floppy. The probe is
  a floppy probe with a blank disk (no partitions) on target 0: `--extra "--acsi 0=blank-hd.img"` in Hatari,
  `attach_hard_disk` in the tests, `files = { acsi0 = ... }` in the manifest.
- `capture_hatari_screen.py` takes `--borders on` (the 832 x 552 canvas of S13), `--video-timing` and `--monitor`.
- `capture_hatari_trace.py --kind io --trace-extra fdc` also gives Hatari's controller log with VBL numbers
  (`OUT.extra.txt`), which showed when EmuTOS issues each floppy command (Task 46, P23).
- Hatari's results vary a little from one start to another where it places an interrupt against a 6301 loop or a
  wake-up phase; the tests state their tolerance and the manifest explains each known gap.

## A second reference: ASE 1.15 (2026-11-30)

ASE (Atari System Emulator, <https://github.com/thebitculture/ase>, GPL-3.0, the Moira 68000 core) runs the same probes as a black
box: `rctools/scripts/capture_ase_mem.py` starts it at maximum speed with a configuration of its own (machine, TOS, 1 MB), presses F11
in its window and reads the RAM from the snapshot (Windows only; ASE has no command-line dump). It is deterministic: ten runs of P29
and of P34 are identical. One run of every memory probe of the three manifests (`goldens/ase-runs/*_sweep.bin`, with the same EmuTOS
images) against Hatari 2.6.1's goldens or 30-run ranges, numbers or bytes outside:

| | equal to Hatari | a few outside | far from Hatari |
|---|---|---|---|
| probes | P01, P33, P37, P38, P39 (the Blitter's word results) | P06 2, P14 5, P19 5 B, P21 6, P40 3 B, P41 5, P48 15, P17 24, P18 25 | P02 705, P04 320, P12 264, P09 128, P10 128, P16 94, P20 92, P46 32 B, P31 48 B, P30 28 B, P32 20, P29 431, P34 193 |

So ASE's bus and video timing is a model of its own, further from Hatari than ours is (ours: P29 2, P34 11, every other probe
inside). Hatari stays the reference; ASE is evidence where the two disagree. Two findings: with the Blitter sharing the bus ASE
gives the CPU about 50 more loops a frame than Hatari (P34), and it keeps bits 7 and 1-0 of `$FF8921` where Hatari keeps 7 and 3-0
(P29's read-back).
