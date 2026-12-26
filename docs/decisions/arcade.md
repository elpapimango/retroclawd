# Arcade: decisions

| Decision | Reason |
|---|---|
| Board in Rust, games as data | video, banking and protection do not fit data; clones cost one entry |
| One `arcade` machine id; the game is found by checksum | `--rom` alone starts a game |
| Full (non-merged) sets only | one file is one game; parent fetching can come later |
| MAME 0.289 `capcom/1942.cpp`, `1942_v.cpp` (BSD-3-Clause) read for facts | owner, 2026-12-25; MAME's output does not show video or interrupts |
| Reference: MAME 0.289 `mame.exe` (black box), SHA-256 `af6966108d9b52c22465c6d50f4e5d50cc371b50f2d27dc443935f287aad37a3` | pictures and sound from outside |
| `rc-z80` 0.1.1: interrupt mode 0 runs the `RST` on the bus | the board has two vectors |
| The board turns the picture itself | screenshots, video and headless runs need it too; a host orientation setting is a later idea |
| Sound is the plain sum of both AY chips | the analogue network is not modelled: our level is about 1.4-1.6 times MAME's, pitch and timing agree |
| `1942abl`, `1942p` left out | other file layouts; `1942p` also other hardware (4 MHz, another memory map) |
| `rcasm`, `rcdis`: nothing to add; `rcld`, `rcb`, media tools: not applicable | Z80 exists; arcade boards load no program of the user's |

## Results (2026-12-25)
- Attract mode: `1942`, `1942a`, `1942b`, `1942w`, `1942h` draw the same pixels as MAME at the frames tried (600, 900, 1500),
  our frame N being MAME's N-1 or N-2. `1942` with flip screen too.
- `1942` with a coin, start and play: the same pixels as MAME when the coin is pressed one frame later here.
- Coin and fire sounds (`scenarios/check_sound.py`): same timing as MAME, loudness curves correlate 0.92; ours 1.5-1.7 times louder.
- Speed: 1500 frames headless in 1.5 s (about 980 frames a second; one run, not a bench).
- Played in the window by the owner (2026-12-25).
- Not done: a `tools/bench` case; `romm:<id>` (the RomM server holds no arcade ROMs to try it with).
