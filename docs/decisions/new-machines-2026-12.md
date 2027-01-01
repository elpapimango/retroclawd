# ColecoVision, MSX, PET and Game Boy (issues 249, 201, 257, 250): decisions

Started 2026-12-31 from the branch of pull request 371, retroclawd-core `main`, retroclawd-tools `main`. No published crate is new or changed for them.

References (black boxes): Gearcoleco and blueMSX (libretro cores of RetroArch), MAME 0.289 (`gameboy`, `gbcolor`), VICE 3.10 (`xpet`).

- **No game exists for any of them on the owner's server or disk**, so each was checked with our own test programs run here and in the reference. What only a game could show is in the
  "Open" part of each facts file.
- The firmware is not on the server either: `--firmware auto` finds it once it is uploaded; until then name the files.
- Oric (226) was not built: there is no Oric ROM. The two files on the server that look like it are the Enterprise's BASIC.
- `shared/crates/machine-shell`: the part every adapter repeats (options, save states, battery file, sound resampling, breakpoints) once, for the four new ones.
- `sn76489` and `sms-vdp` moved from `machines/sega` to `shared`: three families use them. The ColecoVision has Texas Instruments' noise register, a variant.
- `sm83` and `msx-cas` are in retroclawd-core (`rc-sm83`, `rc-msx-cas`) since the tools use them (issue 372, 2026-12-31); they were new crates here first.
- PET: two ids, `commodore-pet` (graphics keyboard, `--model`) and `commodore-cbm-8032` (business keyboard): one id cannot declare two keyboards.
- PET disk drive: the bus at the level of its lines, the drive behind it the family's `virtual-drive`. A real 2031 or 4040 with its ROM is not emulated.
- Symbols on the MSX and PET go through `TypedKeys` (the character, its key and Shift), as the national keyboards of the C128 do.
- Goldens are our own pictures after `rctools/scripts/compare_shapes.py` found them equal to the reference's by shape: the palettes differ.
- Bench: `tools/speed_test.py` in `rcd`: PET 3093 frames a second, CBM 8032 2817, MSX 2273, ColecoVision 3175, Game Boy 886, Game Boy Color 884 (the limit is 60). No reference was timed.
- The MSX plays tapes at speed 1 or 2 only: the BIOS measures the tape and reads 1200 and 2400 baud.
