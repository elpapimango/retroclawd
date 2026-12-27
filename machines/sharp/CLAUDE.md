# Sharp X68000 family

Two machines, one crate: `crates/machines/x68000` (`Model::X68000`, `Model::X68030`). Chips of its own: `x68k-video` (CRTC, video controller, sprites),
`ym2151` (in `shared/crates/chips`), `msm6258`, `hd63450`, `upd72065`, `z8530`; the disk images are `crates/formats/x68k-floppy`; the MFP, the RP5C15 and the PPI's ports come
from the shared and Atari crates. Adapter: `crates/adapters/x68000-adapter`.

- Facts: `docs/hardware-facts.md` (the ids in the comments). Open: `docs/x68000-gaps.md`. Decisions: `docs/decisions/x68000.md` in the repository's root.
- **Time** is `Bus::now`, in processor clocks. `Machine::step` runs one instruction, then `Bus::catch_up` brings every chip to `now`; an access to a chip
  brings that chip up to date first. The 68000's clocks come from `m68k::m68000`; the X68030's from `clock030.rs`, because `rc-m68k` does not time a 68030.
  A cached 68030 instruction takes 2 clocks: never round a step up to 4.
- **A frame ends where the vertical display ends**; the adapter says so through `step_frame`.
- **Sprites** compete by number before the background is looked at (fact S6).
- The front INTERRUPT switch is a non-maskable interrupt. The host's `RequestInterrupt` is refused: answering it with that switch stopped every program.

## Checking

```
cargo test --release -p x68000 -p x68k-video -p ym2151 -p msm6258 -p hd63450 -p upd72065 -p z8530 -p x68k-floppy -p x68000-adapter
RCASM=<rcasm> machines/sharp/scenarios/build.sh        # the test disks, into software/scenarios (git-ignored)
RETROCLAWD_BIN=target/release/rcdd RC_ROMS=machines RC_GOLDENS=<folder> rc-scenarios run machines/sharp/sharp-x68000.manifest.toml
```

`scenarios/`: `run_mame.py` runs MAME with keys, screenshots and sound at given frames; `capture_refs.sh` is the list of runs; `compare.py`, `sheet.py` and
`compare_audio.py` compare the results. PX68k runs in `rctools/scripts/libretro_run.py` (some 8 frames a second). `X68K_FUZZ=1500` lengthens the test of damaged
save states. The machine's probe is the example `x68k-probe` of the crate `x68000` (`--trace FILE:COUNT:FRAME`, `--mem`, `--key`, `--joy`, `--wav`).
