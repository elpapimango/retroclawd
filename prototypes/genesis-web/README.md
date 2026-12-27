# genesis-web (prototype)

Throwaway prototype: retroclawd's Genesis core compiled to WebAssembly, playing games straight from a RomM server in the
browser. It is not part of the cargo workspace, `tools/build_all.sh` or CI.

## Run

Needs Node, the `wasm32-wasip1` Rust target and the environment variables `ROMM_URL` and `ROMM_TOKEN`.

```
cd prototypes/genesis-web
cargo build --release --target wasm32-wasip1
node serve.mjs
```

Open <http://localhost:8743>. The server listens on this computer only and keeps the RomM token to itself.

## Controls

Arrows; `Z X C` = A B C; `A S D` = X Y Z; Enter = Start; Right Shift = Mode; `F2` saves a state, `F4` loads it. Gamepads
work too. `?id=N` opens one game, `?ntsc` forces the USA region.

## Saves

Battery saves, a resume point and one save state per game go to `~/retroclawd-web-saves` (override with
`RETROCLAWD_WEB_SAVES`). They are not synced with RomM.

## Known gaps

- Two of 40 games tried stay black, in `rcd` too: RomM 6361 and 6576 stop on accesses the core has no fact for.
- `.7z` archives are not read.
