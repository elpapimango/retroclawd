# X68000 status (issue 156): in progress, 2026-12-24

Decisions: `docs/decisions/x68000.md`. Nothing is pushed or published. The machine is **not yet linked into `rcd`**.

## Works
- Chips, floppy images (XDF, DIM, D88), machine, save states and the adapter (`x68000_adapter_impl`), with unit tests.
- X68000 at 10 MHz against MAME 0.289, by eye on contact sheets: boot screen, Gradius' Visual Shell desktop, Fantasy Zone's attract mode, Chourensha 68K up to its loading.
- By pixel: the boot screen (frame 700) differs by 1 level in the grey only (234 against 233); the Gradius desktop (frame 2400) the same but for some 35 pixels, not yet explained.
- Damaged save states: 6000 mutated states (`X68K_FUZZ=1500`, four `X68K_FUZZ_SEED`s) are refused or run.

## Differences from MAME, open
- 31 kHz modes run at 55.46 Hz here, 55.86 Hz in MAME.
- Fantasy Zone reaches its title 100 to 200 frames later than MAME.
- The boot message appears at frame 237, in MAME at 227.

## To do
1. Not run yet: X68030, the XVI clock, sound against MAME, Dracula and the other games, layer priority and translucency probes.
2. Wire up: `crates/host` (Cargo.toml, `adapters.rs`, `dialogs.rs`, `adapter_bridge.rs`), `apps/retroclawd` (Cargo.toml, `lib.rs`), `app-config` aliases, `tools/*`, README, CLAUDE.md.
3. Input: a `[[keyboard]]` entry for Help, Break, Copy, Opt1/2, XF1-5, the Japanese keys, Register, Symbol, KeypadEquals, KeypadComma and InterruptSwitch; the ids in a pad layout; the example configuration.
4. `firmware.toml` and the registry, `docs/hardware-facts.md` for the fact ids the code cites, CLAUDE.md, README, LICENSE, CREDITS, manifests and test media.
5. retroclawd-tools: media coverage, `rcb::machines()`, the `docs/coverage.md` rows.
6. Smoke test of every machine (shared crates changed), Atari manifests, benchmark, clippy, fmt, workspace tests with and without `debug`.
7. Branch `input-fixes` adds a field to `MachineProfile`: whichever branch merges second must add it here.
