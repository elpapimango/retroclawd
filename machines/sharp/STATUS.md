# X68000 and X68030 status (issue 156), 2026-12-24

Branch `x68000-156` in retroclawd and retroclawd-tools, not pushed. retroclawd-core is unchanged, so no core crate waits for publishing; in
retroclawd-tools `rcdisk`, `rcb` and `rcld` changed and wait for the owner's next release: 0.6.7 is
on crates.io already, so they need a new version number (dry runs of the three pass).
Decisions: `docs/decisions/x68000.md`. Facts: `docs/hardware-facts.md`. Open points: `docs/x68000-gaps.md`.

References, black boxes: MAME 0.289 (SHA-256 `af696610...`) and PX68k libretro (`a066efcd...`), full hashes in the decisions.

## What passes

| Check | Result |
|---|---|
| `sharp-x68000.manifest.toml` | 15 passed, no gap: boot, typed text, joystick, mouse, `.xdf` and `.dim`, tone, state, frame length, seven layer scenes |
| `sharp-x68030.manifest.toml` | 5 passed, no gap: boot (MAME's picture of the X68000), typed text, tone, state, frame length |
| `rcd` and `rcdd` | the same results in both manifests |
| Games on the X68000 | all 14 at hand run; loading takes 1 to 1.5 s longer than in MAME |
| Games on the X68030 | the four with Human68k 3 run; those with version 1 or 2 stop, taken as the machine's behaviour |
| ROMs | IPL 1.0, 1.1, 1.2 and 1.3 reach the insert-disk message |
| Tone | 491.56 Hz here, 491.64 Hz in MAME, 491.68 Hz by calculation; the same level |
| Games' sound, level ratio and correlation with MAME | Galaga '88 1.000 / 0.995, Fantasy Zone 1.038 / 0.996, Arkanoid 1.12 / 0.920 |
| Damaged save states | 6000 changed states are refused or run on |
| Smoke test (shared chips changed) | all 35 other machines give their recorded pictures, none skipped; the two here are new in the baseline |
| Atari manifests (`rp5c15`, `mc68901`) | ST 48 passed, STE 13 and its 2 known gaps, Mega ST 1 |
| Debugger | `tools/pipe_check.sh` passes for both |
| Speed (`docs/bench/x68000.md`) | 3.97x real time X68000, 3.37x X68030, worst frame 13.1 ms: targets met |
| Unit tests, lints, format | 2865 passed, 0 failed with `--features debug`; clippy clean with and without it |
| Our tools | a program built by `rcb` and put on a system disk by `rcdisk` runs under Human68k 3.01 on both |

## Not checked or not done

- No reference runs the X68030 (MAME wants a SCSI ROM that is not at hand): its speed is pinned only by what IPL ROM 1.3 measures.
- S7: no hardware test ROM is known for the machine. S8: no processor trace was compared.
- `.d88` is read by unit tests only; no such disk is at hand.
- Hard disks, expansion cards, and translucency where the references disagree: see the gaps document.
- `SKIPPED (hardware-only)`: the wait states (fact T1), the X68030's memory prices (T2), the exact effect of translucency by the palette's colour (V12).
