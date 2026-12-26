---
name: add-machine
description: Add a new retro machine end to end to retroclawd with no questions. Use whenever a machine or console is added. Updates tools and crates first, validates against black-box reference emulators and test media, adds debugging to the debug-enabled executable, benchmarks the machine, and records every decision.
---

# add-machine

Goal: one run produces a bootable, validated, debuggable, benchmarked machine. Never ask the user questions. Stop only for the reasons in "When to stop". Decide with the defaults, record each decision in `docs/decisions/<machine>.md` (one line: decision, reason), and continue. The task prompt names the machine, its chips, the reference emulators, the test media and the speed targets. Where the prompt is silent, use the defaults below.

## Rules
1. Clean room. Write cores from public hardware documentation and test ROMs. Never copy code from anywhere.
2. Reference emulators are black boxes. Drive them only through their public interfaces and compare their outputs. Never read, decompile or disassemble an emulator's source or logic. If a question needs that, record it as open and move on.
3. Pin every reference emulator by name, version and file hash in the decisions log.
4. When our output disagrees with a reference, decide using the test ROM's expected result or the hardware documentation. A reference can be wrong.
5. Never commit ROMs, firmware, emulator binaries or secrets. Tests read paths from environment variables and skip when they are unset. Commit only hashes and expected outputs.
6. Order is fixed: shared CPU and format crates, then their publish dry-run, then the tools, then the machine plugin, then debugging, then the bench.
7. Publishing is permanent, so a run never publishes. It bumps the version (semver), passes tests, clippy and fmt, does the dry-run on a clean tree and lists the crates that wait for the owner to publish them. Until then the other repos use a changed crate through a local, uncommitted `[patch.crates-io]`.
8. Debugging lives only in the debug-enabled executable, behind a feature flag. Debug features must not change emulation output when off.
9. The bench lives in its own tool, runs in release builds only, and uses a fixed workload. Record the machine and build with every result. Never lower a target to pass it.
10. Each validation stage must pass before the next begins.
11. If a blocker stops one part, skip only that part and finish the rest. Report blockers at the end.
12. Vector and SIMD code. Every vector path keeps a plain scalar reference next to it. Code that needs a CPU feature is chosen at run time with feature detection, and the scalar path runs on any CPU without it. A test gives both the same inputs and compares them bit for bit, and the machine's recorded hashes must not change. Never copy vector code from another emulator.
13. Behaviour that only real hardware can confirm is marked `SKIPPED (hardware-only)` with the reason. It is never reported as passed.
14. Before a shared crate is changed for good or published, run the smoke test for every existing machine (`tools/smoke_test.sh`), not only the new one, with the changed crate patched in. Explain every hash that changes in the decisions log, or revert the change. Name there the machines that have no smoke case or whose case was skipped: they are unchecked, not passed.

## When to stop
Stop the run, without a question, and report the state when:
- any of the three repos has uncommitted changes (step 0): name the files;
- going on would need a commit to a default branch, a push, a publish, or a change to a ROM or firmware file.
Work on a branch of each repo and leave it there for the owner. Anything else that blocks a part follows rule 11.

## Steps
0. **Pull first.** Other people and other sessions merge to these repos between runs, so work from the current state. Before anything else, in `retroclawd` (default branch `master`), `retroclawd-core` (`main`) and `retroclawd-tools` (`main`): `git fetch origin`, then `git pull --ff-only` on the default branch. A checkout with uncommitted work stops the run (see "When to stop"). One that is on another branch is not touched: run `git fetch origin <default>:<default>` and do the work in a `git worktree` cut from `origin/<default>`. Read the last ten commits of each repo and the open pull requests (`gh pr list`), and check crates.io for the newest `rc-*` versions before choosing dependency versions; use what is published, not what an old lock file says. Read the closed pull requests and the open issues too (`gh pr list --state closed --limit 500`, `gh issue list --state open --limit 500`): what they cover is not found or fixed again. Write the commit each repo started from and the list of pull requests and issues that touch this machine into the decisions log.
1. **Survey.** Read the repo's guidance files, the README and TODO, the closest existing family under the machines directory, and the build and smoke-test scripts. Confirm which shared crate repo is current. Inventory the existing debugger and any existing bench before adding anything. Inventory the input too: list every control the machine exposes (keys, pads, sticks, mouse, console switches) and where each is mapped (the adapter's default keys, `assets/keymaps/`, `assets/controllers/layouts.toml`, the symbolic layout). Mark each one mapped, unmapped or mapped but unused, and flag mappings to controls that do not exist and keys bound twice. Record the result in the input-mapping column of `docs/coverage.md` in retroclawd-tools; if the column is not there yet, add it with a cell for every machine and raise the column count in `crates/rc-common/tests/coverage.rs`, which the coverage test checks.
2. **Reference harness.** Build a harness that drives a reference emulator through its public interface. It records per-frame video hashes, per-frame audio hashes and memory dumps for a given media file and input script, and can replay that script against our emulator. Check it against a test with a known result before relying on it.
3. **Crates.** Add or confirm the CPU, chip and format crates the machine needs. Unit-test each, run its instruction test suites. Then run the hash check of rule 14, and after it `cargo publish --dry-run` for each changed crate in dependency order. The dry-run is the only publishing step in a run.
4. **Tools.** Handling the machine's media is required, not optional: a run is not done until retroclawd-tools can assemble, disassemble, link, package and inspect the new machine's code and every media format the emulator loads. Update the toolchain to the new crate versions. Add round-trip tests against local media. Committed dependencies name published versions only. Find the machine's media (disk, tape, snapshot, cartridge, CD, ROM, executable) from its manifests, CLAUDE.md and docs, then check each tool's coverage of it in retroclawd-tools:
   - `rcb`: a template in `crates/rcb/src/templates.rs`, a hardware kit, and the emulator id in `rcb::machines()`.
   - `rcasm` and `rcdis`: the machine's CPU (and its model or variant).
   - `rcld`: a layout target (`Machine`, `cpu_of`, `can_make` and `emit` in `crates/rcld/src`) for every image the machine loads.
   - `rcasset`: graphics conversion, where the machine has tile or bitmap formats.
   - `rcdisk`, `rctape`, `rcsnap`: each disk, tape, snapshot and cartridge format the emulator accepts.
   - `rcrom` and `rcchd`: ROM images and CD images, where the machine uses them.
   - `rcc`: the C backend for the machine's CPU and ABI. It is planned and not built: mark the cell *not started* and name the ABI document in `docs/rcc/abi/`.
   Implement each gap. A decision record does not replace support for the CPU, for linking an image the emulator loads, or for packaging and inspecting a media format: it may only cover what the machine does not have, graphics conversion (`rcasset`), `rcc`, or a part that rule 11 blocks, which is then reported as a blocker. Record every such case as a one-line decision (decision, reason) in `docs/decisions/<machine>.md` in retroclawd-tools. No gap is left unrecorded.
   Prove it end to end: for each image the linker writes, build the `rcb` template's program, run it in the emulator headless and check what it shows; disassemble it and reassemble the listing to the same bytes; and read and write one real media file of each format without changing its content.
5. **Plugin.** Create the machine plugin as its own workspace depending on published crates by version. Keep the plugin ABI in step with the app. Run the pin-bump script if a shared crate changed.
5a. **Input mapping.** Every control of the machine works on a PC keyboard or a gamepad with no configuration, and `retroclawd.example.toml` (the tracked template of the owner's `retroclawd.toml`) says how:
   - Gamepad: the machine's id in a `[[layout]]` of `assets/controllers/layouts.toml`. Give it its own layout when it has more than one fire button; start, select, coin and pause go on the centre buttons.
   - Keyboard: a machine key that no PC key is named after (console switches, Help, Run/Stop, second Alt) gets a host key in a `[[keyboard]]` entry of the same file. Use only host keys that type no character and no default hotkey needs. No host key may press two controls.
   - Punctuation: declare the characters each key types (`adapter_api::set_key_chars`), so that the symbolic layout and paste reach it. Type `"aabb"` with `--type`: a ROM that drops the second of two equal keys needs `MachineProfile::typing_ms`.
   - Write the machine's `[machines.<id>.keys]` and `[machines.<id>.pads]` lists into the template: `RC_UPDATE_EXAMPLE=1 cargo test -p retroclawd the_example_configuration`. Add the machine to the two tables in the README's gamepad section.
   - `cargo test -p retroclawd machine_tests` fails for a control nothing presses. A control left out on purpose goes in its `NOT_BOUND` list with the reason. Never edit the owner's own `retroclawd.toml`: it is git-ignored and may hold secrets.
6. **Test media.** Fetch test media and firmware from the owner's RomM server and nowhere else, into the configured local directories, after checking that git ignores them (`git check-ignore`). If the server cannot be reached, say that validation was skipped. Never change a ROM or firmware file. Record hashes in the test manifest.
7. **Validation ladder.** CPU instruction tests, then timing and video (compare frame hashes to the reference, reporting the first divergent frame), then audio (compare to the reference), then a commercial title reaching its title screen headless, matching the reference over the boot sequence, then smoke-test hashes.
8. **Debugging.** Add only the missing debug features to the debug-enabled executable, from this list: execution control (step into, step over, step out, run to cursor, frame-step), breakpoints and watchpoints with conditions, register, memory and video-memory viewers, disassembly with symbols from the link map, call stack, per-instruction trace log, snapshot save and restore, deterministic input replay, and a GDB-style remote stub. Check that the boot test matches with debug features on and off. Use the debugger on every validation failure and record the finding.
9. **Bench.** Build the bench tool. It reports, per machine, emulated frames per second relative to real time, mean and worst frame time, and peak memory, using a fixed commercial title and a fixed input script. Time the same workload on the reference emulator for context. Apply the speed targets from the prompt, or default to real-time speed with worst frame time under 16 ms. Time each measurement five times on an idle computer and report the median and the spread. Record the CPU, its SIMD features and the build with each result. Where the bench covers a vector path, time it and its scalar reference and check that both give the same output (rule 12). If a target is missed, record the cause and do not lower the target.
10. **Wire up.** Register the machine in the build script, the example config, the smoke test (with recorded hashes) and the README machine table. Add the machine's row to `docs/coverage.md` in retroclawd-tools: every column filled, each cell supported, missing, not started or not applicable, and each citing the file that proves it or the decision record that explains it (`cargo test -p rc-common --test coverage` checks this).
10a. **Help text.** `rcd <machine> --help` must stay short and clear. One list of the machine's options, no overlap between "options" and "media": a game file on a console is `--rom <file>` ("ROM image"), not `--cartridge`; use `--cartridge`, `--tape`, `--disk` only where the machine really has that separate medium. Each option gets one line (the detail goes in `--help-long`), and no option text repeats a sentence that another option already has. Check `rcd <machine> --help` against the nearest existing machine's, and fix any difference that is not a hardware difference.
11. **Finish.** Write `STATUS.md` listing what passes, what is skipped and why, plus reference versions, bench results and the decisions log path.

## Done when
- The build script builds the plugin.
- retroclawd-tools handles the machine's code and media (step 4), shown by the end-to-end check.
- Tests, clippy with warnings as errors, and format check pass in every repo touched.
- The smoke test boots the machine to its recorded hashes.
- Reference comparisons are recorded with versions and divergence points.
- The debug-enabled executable builds, and its debug features do not change output when disabled.
- The bench runs and its results are recorded against the targets.
- Every changed crate passes its publish dry-run and is listed in `STATUS.md` as waiting for the owner to publish it.
- The input mapping matrix is complete: every control of the machine has a status, `cargo test -p retroclawd machine_tests` passes, and `retroclawd.example.toml` lists the machine's keys and pads.
- The hash check of rule 14 has passed for every existing machine.
- Every hardware-only item is listed as `SKIPPED (hardware-only)` with its reason.
- The decisions log, bench record and `STATUS.md` are current.
