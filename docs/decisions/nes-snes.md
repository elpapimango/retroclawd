# NES and SNES decisions

One line each: decision, reason.

- Work in git worktree `../retroclawd-nes-snes` on branch `nes-snes` off master 3b1ad66; the main checkout has unrelated uncommitted work.
- `shared/` is not a submodule any more (monorepo merge, 2026-11-22; no .gitmodules); CPU cores and formats come from retroclawd-core via crates.io `rc-*`. Same answer as "retroclawd-crates == retroclawd-core": the old crates repo is archived, retroclawd-core is current.
- The prompt's "plugins", "plugin-api ABI", `tools/bump_pin.sh` and per-plugin Cargo workspaces describe the pre-merge state; machines are now crates linked into one workspace (CLAUDE.md). NES/SNES follow that: `machines/nintendo/` with crates, glue in `apps/retroclawd/src/families.rs`, cargo feature `nintendo`.
- Oracles are Windows DLLs, not `.so` (platform is Windows 11). `RC_LIBRETRO_CORES=C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores`.
- NES oracle pinned: `mesen_libretro.dll`, 3766272 bytes, SHA-256 59823ABAA5B56D7AC778266DD58D4F97F559B565DA36D000E99DF655BD5BC2D7 (version string to be read through retro_get_system_info).
- SNES oracle pinned: `bsnes_libretro.dll`, 5814288 bytes, SHA-256 DD58543EE29FAAC83A60443143158F704CBAAE19FF23FEC50CD5D06AAF315F7B (version via retro_get_system_info).
- Other cores present (bsnes-jg, bsnes_hd, bsnes2014_*, nestopia) are not used: the prompt names Mesen and bsnes.
- `RC_ROMS_DIR` was unset; ROMs are fetched from RomM (https://romm.hmehz.xyz, NES platform 81, SNES platform 119) into the git-ignored `software/roms/nes-snes` and the variable points there. Firmware dir `RC_FIRMWARE_DIR` is RetroArch's `system`.
- Phase 1 survey: retroclawd-core already has rc-mos6502 0.1.1 (`Cpu::ricoh_2a03()`, decimal off), rc-w65c816 0.1.0, rc-spc700 0.1.0, rc-ines 0.1.1, rc-sfc 0.1.0 (also rc-gsu, rc-sa1), all on crates.io at those versions; their tests pass. Only bump if a core bug is found.
- retroclawd-tools already has `rcasm` w65816.rs and spc700.rs; to be checked, not rewritten.
- Oracle versions read through retro_get_system_info: Mesen 0.9.9 (`mesen_libretro.dll`), bsnes 115 (`bsnes_libretro.dll`); hashes above.
- Harness is a Rust crate `tests/refharness` (workspace member, libloading + sha2), not Python: the spec asks for it, and the existing `rctools/scripts/libretro_run.py` stays for the older machines. Video hash = SHA-256 of width, height (u32 LE) and RGB888 bytes whatever the core's pixel format; audio hash = SHA-256 of the frame's interleaved i16 LE samples; input script `FRAME BUTTON,...` like libretro_run.py. `InputScript` is a library type so our emulator replays the same script.
- Harness finding: Mesen crashes (access violation) if `retro_set_video_refresh` and the other callbacks are set before `retro_init`; order is set_environment, init, then callbacks, then load_game.
- Harness checked against known results: Mesen runs blargg instr_test-v5 `01-basics` to "Passed" on screen (900 frames); bsnes runs PeterLemon CPUTest `CPUADC` to all PASS rows (300 frames). Mesen exposes no save RAM for blargg's $6000 result, so NES results are judged on screen text.
- Test ROMs are not on RomM (searched NES 81 and SNES 119). Fetched from public GitHub: christopherpow/nes-test-roms (blargg instr_test-v5, ppu_vbl_nmi, apu_test, cpu_timing_test6, instr_timing, nestest.nes + nestest.log) and PeterLemon/SNES (all .sfc under 1.5 MB) into git-ignored `software/test-roms/{nes,snes}`. Hashes get recorded in the test manifests, never the files.
- rcrom has no iNES or SNES header support yet (only md.rs, pce.rs); rc-ines 0.1.1 and rc-sfc 0.1.0 exist in core, so rcrom gets nes.rs and snes.rs on top of them.
- Tools survey (retroclawd-tools main): rcasm 65816 + SPC700, rcdis 65816 + SPC700 (random-byte round trips), rcld nes.rs and snes.rs, rcasset mentions NES/SNES already. Added: `rcrom info` for iNES/NES 2.0 and SNES headers (on rc-ines, rc-sfc; branch `nes-snes-rcrom`), and a real-ROM round trip in rcdis (4 KiB of 20 sampled SFC images, three decodes each; the full 164-image run passed too but takes 331 s in debug). rcrom's real-image test parses and rewrites all 202 test ROMs.
- rcsnap holds computer snapshots (ZX, CPC), not cartridge formats; NES/SNES cartridge formats live in rcld and rcrom, so rcsnap is unchanged. Save states of the new machines use the app's `RCST` envelope.
- Publishing: tools publish is held to the end, after the machines show whether the cores need a change (a core bump would force a second tools publish).
