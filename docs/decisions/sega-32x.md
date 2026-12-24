# Sega 32X (issue 132): decisions and state

Branch `sega-132-32x` in all three repositories, nothing pushed or published. **The machine does not exist yet**; the list at
the end says what is done.

## Start

- 2026-12-24: retroclawd `b92ada7b`, retroclawd-core `53961b0`, retroclawd-tools `24c48e4` (each the default branch's tip).
- Related pull requests: retroclawd 244, 89, 83, 63, 56, 46, 26, 21, 20, 13; tools 23, 18, 17. Issues 132 (this), 133-136. No
  pull request was open.
- Clean room: written from "32X Hardware Manual" (MAR-32-R4-072294), "32X Hardware Information" (MAR-25), "SH7604 Hardware
  Manual" rev. 4.0 and "SH7000/SH7600 Series Programming Manual" (1994). No emulator source is read, `refsrc` included.

## References (black boxes)

- PicoDrive libretro 2.05 `1890c29`, SHA-256 `86e453c2f417a1a5f6e11a85c44e0880755ede85383f5e4af1ff0c512aa40359`.
- MAME 0.289 (driver `32x`); its file hash is still to be recorded.
- BIOS SHA-1: 68000 `dbebd76a448447cb6e524ac3cb0fd19fc065d944`, master `1e5b0b2441a4979b6966d942b20cc76c413b8c5e`, slave
  `4103668c1bbd66c5e24558e73d4f3f92061a109a` (RomM firmware 407, 408, 406).

## Decisions

- Id `sega-32x`, a third machine of `sega-adapter`: it is a Genesis with something on its cartridge port, as the Mega-CD is.
- A new crate implements `genesis::Expansion`; the trait's methods get the cartridge, because both SH-2s read it too, and a hook
  that composes the 32X picture with the VDP's.
- The real BIOS files are required (`--firmware auto`): games check what they leave in the communication registers.
- Both SH-2s run to the 68000's clock x 3/7, the one that is behind first; `--execution-mode fast` takes longer slices.
- `rc-sh2` is the whole SH7604 (cache, DMA, divider, timers), because 32X games program those parts directly.
- No SingleStepTests suite exists for the SH-2: its instructions are to be checked by probe ROMs run in MAME and PicoDrive.
- SH-2 code has no relocatable object form in `rcasm`: programs are assembled to images; `rcld` has no SH-2 relocations.
- The cartridge's security code is Sega's and is never committed; probes take it from a cartridge of the owner's.

## Done

- `rc-sh2` 0.1.0 (core, `856b361`): 25 tests, clippy and fmt pass; it is in `cpu-bench` (one quick run: 30-78 MIPS). Checked
  against the manuals only, not yet against a reference. Waits to be published; the dry-run has not been made.
- `rcasm --cpu sh2` and `.long` (tools): needs `rc-sh2`, so that branch builds only with this git-ignored
  `.cargo/config.toml` until it is published: `[patch.crates-io]` / `rc-sh2 = { path = "../retroclawd-core-32x/crates/sh2" }`.

## To do, in this order

1. Probe ROMs in MAME and PicoDrive: SH-2 instructions, then the open 32X facts (open bus, PWM period, where PRI and 240 stand in
   the bitmap mode register, reads with RV = 0). MAC.L with S = 1 follows a sign-extended 48-bit sum, not the manual's
   pseudo-code, which would saturate a small negative MACH.
2. Tools: `rcdis` for the SH-2, an `rcld` target, an `rcb` template, docs, the coverage row and `docs/decisions/sega.md`.
3. The machine: crate, adapter, firmware list, fact rows, input mapping, help text.
4. Validation against both references and real games, audio, save states.
5. Debugger, benchmark (every machine at 60 fps or more), smoke test, manifest, README, `STATUS.md`; rule 14's hash check is not
   needed so far, as no existing shared crate has changed.
