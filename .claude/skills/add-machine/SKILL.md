---
name: add-machine
description: Add a new retro machine end to end to retroclawd with no questions. Use for any new machine or console, including NES and SNES. Updates tools and crates first, uses black-box emulator oracles and RomM test ROMs for validation, and records every decision.
---

# add-machine

Goal: one run produces a bootable, validated machine. Never ask the user questions. Decide with the defaults below, record each decision in `docs/decisions/<machine>.md` (one line: decision, reason), and continue.

## Rules
1. Clean room. Write the core from public hardware documentation and test ROMs. Never copy code from anywhere.
2. Oracles are black boxes. Run them through their libretro cores and compare outputs. Never read, decompile or disassemble an emulator's source or logic. If a question needs that, record it as an open question and move on.
   - NES oracle: Mesen. SNES oracle: bsnes. Other machines: pick the most accurate available libretro core and record the choice.
   - Pin each oracle by core name, version and SHA-256 of the .so.
3. When ours disagrees with an oracle, decide using the test ROM's expected result or the hardware docs. An oracle can be wrong.
4. Never commit ROMs, firmware, cores or secrets. Tests read paths from env vars (`$RC_ROMS_DIR`, `$RC_FIRMWARE_DIR`, `$RC_LIBRETRO_CORES`) and skip when unset. Commit only hashes and expected outputs.
5. Order is fixed: shared CPU and format crates, then publish, then retroclawd-tools, then the machine plugin.
6. Publishing is permanent. Run `cargo publish --dry-run` on a clean tree, and publish only after tests, clippy and fmt pass. Use semver.
7. Each validation stage must pass before the next begins.
8. If a blocker stops one part, skip only that part and finish the rest. Report blockers at the end.

## Steps
1. **Survey.** Read CLAUDE.md, README, TODO.md, docs/, the closest existing family under machines/, tools/build_all.sh and tools/smoke_test.sh. Confirm which shared crate repo is current.
2. **Reference harness.** In `tests/refharness/`, write a libretro harness using the public libretro.h ABI. It writes per-frame video hashes, per-frame audio hashes and RAM dumps for a ROM and input script, and can replay that script against our emulator. Check it against a test ROM with a known result first.
3. **Crates.** Add or confirm the CPU, chip and format crates the machine needs. Unit-test each, run its instruction test suites, then publish in dependency order.
4. **Tools.** Update retroclawd-tools to the new crate versions. Make sure rcasm, rcdis, rcrom, rcsnap, rcld and rcasset cover the new CPU and media formats. Add round-trip tests against ROMs in `$RC_ROMS_DIR`. Point dependencies at published versions.
5. **Plugin.** Create `machines/<family>/<machine>_machine_plugin` as its own Cargo workspace depending on published crates by version. Keep plugin-api ABI in step with the app. Run `tools/bump_pin.sh` if a shared crate changed.
6. **Test media.** Pull test ROMs, game ROMs and firmware from RomM via `$ROMM_URL` and `$ROMM_TOKEN`, into `$RC_ROMS_DIR` and `$RC_FIRMWARE_DIR`. Record SHA-256 hashes in `tests/roms.toml`.
7. **Validation ladder.** CPU instruction tests, then timing and video tests (compare frame hashes to the oracle, reporting the first divergent frame), then audio tests (compare to the oracle), then a commercial game reaching its title screen headless, matching the oracle over the boot sequence, then smoke-test hashes.
8. **Wire up.** Add the machine to tools/build_all.sh, retroclawd.example.toml, tools/smoke_test.sh (with recorded hashes) and the README machine table.
9. **Finish.** Write `STATUS.md` listing what passes, what is skipped and why, plus the oracle versions and the decisions log path.

## Done when
- `tools/build_all.sh` builds the plugin.
- `cargo test --workspace`, clippy with `-D warnings`, and `cargo fmt --check` pass in every repo touched.
- `tools/smoke_test.sh` boots the machine to its recorded hashes.
- Oracle comparisons are recorded with core versions and divergence points.
- Every crate changed is published and tools use the published versions.
- `docs/decisions/<machine>.md` and `STATUS.md` are current.
