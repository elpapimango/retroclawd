# Amiga

Commodore Amiga 500 (then 1200, CDTV, CD32) for retroclawd. Design: `docs/superpowers/specs/2026-12-03-amiga-design.md`; plan `docs/superpowers/plans/2026-12-03-amiga-slices1-3.md`.
Hardware facts: `docs/hardware-facts.md` (each with a label and a source). Reference: the PUAE libretro core, a black box.

## Status (2026-12-03, slices 1-3 and the blitter)

`rcd amiga-500 --firmware auto` runs Kickstart 1.3 to the insert-disk screen; the picture equals the PUAE reference's pixel for pixel (fact D1).
Done: the 68000 on the bus (chip, slow and fast RAM, ROM overlay, Zorro II autoconfig), both 8520s, Paula's interrupt registers, Agnus (beam, DMACON, copper, bitplane
DMA), Denise (colours, bitplane shifter, playfield), the blitter (area and line mode, 127 probe cases byte-equal with PUAE), the floppy status pins.
Not done: disk DMA and the drive, sprites, audio, keyboard, mouse and joystick, NTSC, save states, CPU/DMA slot contention, 2.04 and ECS/AGA.
Tests: `cargo test -p amiga -p amiga-machine-plugin`; the probes (`scenarios/probes/`, `scenarios/run_probe.py`) and `rc-scenarios run machines/amiga/amiga-500.manifest.toml`.
