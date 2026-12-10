# Coverage audit decisions (emulator side)

- **CPC+ and GX4000 have no manifest files; the `cpc-family` covers them.** Reason: the family registers the ids `cpc464plus`, `cpc6128plus` and `gx4000` itself, and only `cpc464`, `cpc664` and `cpc6128` ship `*.manifest.toml`; a manifest is added when a scenario needs one.
- **No NES, SNES or X68000 emulator machines.** Reason: tracked separately by the owner; retroclawd-tools already builds images for all three (see its `docs/coverage.md`).
- **rcc backends are not started.** Reason: rcc is planned, not built; the ABI documents are in retroclawd-tools `docs/rcc/abi/` and need owner sign-off.
- **Smoke-test hashes for Atari, Amiga, Sega, SNK and NEC are not recorded.** Reason: the ROMs and firmware are not on the machine this was written on, and a hash can only come from a real boot. The cases are in `tools/smoke_test.sh`, skip when `machines/<family>/roms` is absent, and report `NEW` until `tools/smoke_test.sh --update` is run with the ROMs; PC Engine HuCards have no case because they need a game dump.
