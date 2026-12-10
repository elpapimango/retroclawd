---
name: add-machine
description: Add a new retro machine end to end to retroclawd with no questions. Use for any new machine or console, including NES and SNES. Updates tools and crates first, validates against RomM test ROMs and firmware, and records every decision.
---

# add-machine

Goal: one run produces a bootable, validated machine. Never ask the user questions. Decide with the defaults below, record each decision in `docs/decisions/<machine>.md` (one line: decision, reason), and continue.

## Rules
1. Never commit ROMs, firmware, tokens or other secrets. Tests read paths from env vars and skip when they are unset. Commit only hashes and expected screen hashes.
2. Order is fixed: shared CPU and format crates, then publish, then retroclawd-tools, then the machine plugin.
3. Publishing is permanent. Run `cargo publish --dry-run` on a clean tree, and publish only after tests, clippy and fmt pass. Use semver.
4. Each validation stage must pass before the next begins.
5. If a blocker stops one part, skip only that part and finish the rest. Report blockers at the end.

## Steps
1. **Survey.** Read CLAUDE.md, README, TODO.md, docs/, the closest existing family under machines/, tools/build_all.sh and tools/smoke_test.sh. Confirm which shared crate repo is current.
2. **Crates.** Add or confirm the CPU, chip and format crates the machine needs. Unit-test each, run its instruction test suites, then publish in dependency order.
3. **Tools.** Update retroclawd-tools to the new crate versions. Make sure rcasm, rcdis, rcrom, rcsnap, rcld and rcasset cover the new CPU and media formats. Add round-trip tests against ROMs in `$RC_ROMS_DIR`. Point dependencies at published versions.
4. **Plugin.** Create `machines/<family>/<machine>_machine_plugin` as its own Cargo workspace depending on published crates by version. Keep plugin-api ABI in step with the app. Run `tools/bump_pin.sh` if a shared crate changed.
5. **Test media.** Pull test ROMs, game ROMs and firmware from RomM via `$ROMM_URL` and `$ROMM_TOKEN`, into `$RC_ROMS_DIR` and `$RC_FIRMWARE_DIR`. Record SHA-256 hashes in `tests/roms.toml`.
6. **Validation ladder.** CPU instruction tests, then timing and video tests, then audio tests, then a commercial game reaching its title screen headless, then smoke-test hashes.
7. **Wire up.** Add the machine to tools/build_all.sh, retroclawd.example.toml, tools/smoke_test.sh (with recorded hashes) and the README machine table.
8. **Finish.** Write `STATUS.md` listing what passes, what is skipped and why, and the decisions log path.

## Done when
- `tools/build_all.sh` builds the plugin.
- `cargo test --workspace`, clippy with `-D warnings`, and `cargo fmt --check` pass in every repo touched.
- `tools/smoke_test.sh` boots the machine to its recorded hashes.
- Every crate changed is published and tools use the published versions.
- `docs/decisions/<machine>.md` and `STATUS.md` are current.
