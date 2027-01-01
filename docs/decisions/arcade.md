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


## Capcom CPS1 and Willow (2026-12-26)

| Decision | Reason |
|---|---|
| New board crate `boards/capcom-cps1`; per-game CPS-B and bank settings in `config.rs` | one crate per hardware |
| MAME 0.289 `capcom/cps1.cpp`, `cps1_v.cpp`, `cps1.h`, `okim6295.cpp`, `okiadpcm.cpp`, `m68000.cpp` (BSD-3-Clause) read for facts; FBNeo's source not read | MAME's was enough; FBNeo is compared by its output |
| Reference: MAME 0.289 `mame.exe`, SHA-256 `af6966108d9b52c22465c6d50f4e5d50cc371b50f2d27dc443935f287aad37a3`; FBNeo core `v1.0.0.03 261225 GITa559778`, SHA-256 `230b5cbf5bd633365539f7a04e6f0c1d86856bb2455244c3824366546034aeb2` | pictures and sound from outside |
| The YM2151 moved from the Sharp family to `shared/crates/chips` | two families use it |
| The OKI M6295 is a new crate in `machines/arcade/crates/chips` | only arcade boards use it so far |
| ROM files can be interleaved (`load` in the game tables) | the board's program and graphics ROMs are split over lanes |
| The adapter holds a board behind a `Board` trait | second board |
| The debugger profile keeps the main CPU's family as Z80; registers report the real one, and disassembly is the loaded board's (#317) | one machine id has one profile, and nothing decodes by the profile's family |
| 68000 timing follows MAME (fact C9): first instruction at clock 34, E-clock wait at the acknowledge, sampling at the last bus cycle | without them frames differed from MAME by a letter of text and a step of animation |
| Sound output averages the chips over each 48 kHz sample | point sampling added noise |
| Third button on C / H and the pad's top face button | the cabinet has three; bottom, right and left keep their meaning |

### Results
- Pictures equal MAME's (0 pixels differ) in attract mode, scripted play, stages 2-6 (debug switches), the test menu, flip
  screen and `lives=4,vitality=5`; `willowu`, `willowuo`, `willowj` in play. Our frame N is MAME's N-1 or N-2. The other
  DIP switches change play, not the picture, and were not compared one by one.
- FBNeo, attract frames 300-2100: no pixel differs by more than 8 levels (its colour rounding); play not compared.
- Sound (`check_sound.py ... willow`): loudness correlates 0.99, no delay, pitch ratio 1.03; the sampled effect's channel
  correlates 0.998 with MAME's and has the same level. Ours has more above 8 kHz (MAME's resampler filters it out).
- Speed: 20.9x real time against MAME's 27x, a miss (`docs/bench/arcade.md`, issue #316).
- CPS1 sprites are drawn once a frame into their own buffer | it removes the repeated work; pictures unchanged.
- CPS1 tile layers are kept drawn (issue #330, 2026-12-27): once a frame each tile shown compares its map entry with the
  one it was drawn from | no video RAM write, map address change or loaded state has to be tracked; 16-22% less time a
  frame for 11 MB. Copies of the board share the drawn tiles, so run-ahead does not copy them every frame.
- Debugger writes (issue #318): registers and the program counter of the main CPU, and bytes of its RAM; ROM, hardware
  registers and the sound CPU are refused | a debugger write must not drive the hardware or be silently lost.

## 1941 (2026-12-27)

| Decision | Reason |
|---|---|
| A CPS1 title is a `Config` with its own switches and monitor orientation; the picture is turned in the board, as 1942's is | the next titles differ in exactly these |
| Coin lockout (`$800030`, bits 10-11) is modelled for every CPS1 game | without it a coin during 1941's warning screen starts a credit that MAME ignores (frame 900) |
| A CPS1 state from before the lockout is refused as damaged | the board was a day old; no version field is worth it |
| The star layers of the CPS-B are still not drawn | no compared 1941 frame shows them; a title that needs them will differ from MAME |

## Final Fight (2026-12-27)

| Decision | Reason |
|---|---|
| All twelve sets in the ROM pack are added; `ffightjh` and `ffightae` (hacks) are not | not in the pack; `ffightae` runs at 12 MHz on another CPS-B |
| The titles share one switch table around their own entries (`cps1_dips!`); Willow keeps its own | its demo sound switch reads the other way |
| Sound is judged over 90 s with play, not the 31 s of the standard run | the game is silent for the first 26 s: pitch 0.94 on 5 s of sound, 0.98 on 66 s |

## Street Fighter II (2026-12-27)

- All 39 official Capcom sets of `sf2`, `sf2ce` and `sf2hf` are added, no bootlegs or hacks | they share one board and MAME's pictures can judge each.
- The clock (10 or 12 MHz), the factory switches, the CPS-B address and the kick register are fields of the board's per-set `Config` | the set, not the player, fixes them.
- Buttons D, E, F are the kicks; default keys V, B, N and J, K, L | the punches keep the keys of buttons A-C.
- One rule replaces the `TRAP` special case of fact C9: a request has to stand at the end of the bus cycle before the last (or at the instruction's start if later), or of the last cycle where internal work follows | Hyper Fighting's fights left MAME's in branches not taken, shifts and short instructions after a pause. 10 MHz titles were compared again.
- Save states from before this change no longer load (the bus records the earlier cycle) | the format is young and no state is shipped.
- Loading a state keeps the running game's cabinet (title, clock) | it was lost: 1941 and Final Fight showed Willow's switches after a load.

## The rest of the CPS1 library (2026-12-28, issue #286)

| Decision | Reason |
|---|---|
| All 107 official sets not yet in: 32 games and their clones, on the FM, QSound, EEPROM and CPS Changer boards | the board code is one crate; most games are settings in `config.rs` |
| Left out: bootlegs and hacks, `cps1mult` (a 256 MB bootleg), `pmonster` (its coin hopper is not emulated in MAME either), `nemoja` (the same data as `nemoj` under other labels) | no reference to judge by, or nothing a checksum could tell apart |
| The QSound sound side moved from the CPS2 board to `chips/cps-qsound`; the CPS1 lends it the memory its 68000 shares | the same circuit; CPS2 states still load |
| `cps-qsound` gives the Z80 core the opcode it just fetched when it reads that address as data | `rc-z80` 0.1.1 reads many opcodes a second time as data; with the Kabuki that byte is another one, and Slam Masters hung. To be mended in the core |
| EEPROM or battery memory in the `nvram` file, as on the CPS2 | settings and scores are there |
| The clock of `ganbare` starts at 2000-01-01, or at the option `rtc_time` | runs repeat; the game's sounds depend on the date |
| Dials on Q/E and R/T and on the pads' L1/R1, 20 counts a frame; the handle on left and right, a position a press | what MAME's keys do |
| CPS1 save states from before this change no longer load | the board's shape changed; the format is young |

### Results
- MAME, 0 pixels differ: the 32 games in attract mode to frame 6000, in scripted play to frame 3000, 20 of them with 2, 3
  or 4 players, 18 with the screen flipped; the 75 clones at frames 700 and 2000; the 59 older sets again. Other DIP settings and
  the test menus were not compared.
- FBNeo, frames 600, 1200, 2100: within 8 of 255 a channel, at most 20 frames apart; only Forgotten Worlds' stars at frame 600
  twinkle at another moment (37 pixels).
- Sound (`check_sound.py`): loudness correlates 0.99-1.00 (the second channel of the two wrestling games 0.94), no delay. The
  script's pitch ratio leaves its 5% on `3wonders`, `ffight` and `ghouls`, whose spectra peak at MAME's frequencies: ours has less
  treble there.
- `gulunpa`: MAME itself calls its graphics imperfect; ours are the same.
- Speed: 1.13, 1.31, 1.02 and 1.78 times MAME's (`docs/bench/arcade.md`).

## Capcom CPS2: six games (2026-12-27, issue #287)

Started from retroclawd `4b67048d` and retroclawd-core `4745a25`. References: MAME 0.289 and the FBNeo core pinned under
"Capcom CPS1 and Willow".

| Decision | Reason |
|---|---|
| New board crate `boards/capcom-cps2`; tiles, sprites and CPS-A/B registers moved from CPS1 to `chips/cps-video`, the 68000's interrupt timing to `chips/m68000-irq` | both boards have the same chips; CPS1's pictures and speed are unchanged |
| `19xx`, `gigawing`, `sfa2`, `sfa3`, `1944`, `avsp` and their 43 clones that fit; no bootlegs or decrypted hacks | other hardware or no reference worth matching |
| MAME's source read for facts (files in the board's `CREDITS.md`); FBNeo's not | MAME's was enough; FBNeo is compared by its output |
| The S-boxes and wiring of the encryption are written out in `cps2-crypt` | they are facts about the chip and cannot be had otherwise; recovered by Andreas Naive, credited |
| The QSound chip is its program restated, not a DSP16A running its ROM; its tables are read from `dl-1425.bin` in the set | speed, and no Capcom data in the repository. MAME's default is the same kind of model |
| PC-relative operands are read from the decrypted ROM | the 68000 reads them in program space, and `rc-m68k` 0.4.6 says so (#333; until then the board had a rule of its own) |
| Settings memory in a file, option `nvram` | the board has no DIP switches; settings and high scores are in the EEPROM |
| Test switch as `--dips service=on` | the one switch the board has |
| 472 MHz master clock | the lowest rate that counts the 68000 (11.8 MHz), the Z80 and a pixel (8 MHz) in whole steps |
| Rotated games turn in the board, as on CPS1 | same reason |
| `rcasm`, `rcdis`, `rcld`: nothing to add | both CPUs exist |

### Results
- Pictures equal MAME's (0 pixels differ): six games in attract mode (up to frame 9000), in scripted play to frame 4200 with two
  players (`avsp`: three) and in the test menu; the 43 clones at frames 900, 2400 and 4500. The menu's own pages and the flip
  setting inside it were not compared.
- FBNeo, frames 600, 1200, 2100: every picture is found within 4 of 255 a channel, 10 to 30 frames earlier; play not compared.
- Sound (`check_sound.py`, both channels): loudness correlates 0.999-1.000, no delay, peak level within 3%, pitch ratio
  0.97-0.99.
- `sfa3`'s demo fight showed another fighter until the Z80's interrupt timer started at its reset (fact P40).
- Speed: 15-32% faster than MAME (`docs/bench/arcade.md`).

## Irem M72 family: eight games (2026-12-29)

References as above: MAME 0.289, and FBNeo v1.0.0.03 261225 GIT a559778 (`fbneo_libretro.dll`, SHA-256
`230b5cbf5bd633365539f7a04e6f0c1d86856bb2455244c3824366546034aeb2`).

| Decision | Reason |
|---|---|
| One crate `boards/irem-m72` for M72, M81, M82, M84 and M85 | owner; one design built up differently, as in MAME's one driver |
| `rtype`, `rtype2`, `imgfight`, `nspirit`, `dbreed`, `hharry`, `airduel`, `ltswords` and their 19 official clones; no bootlegs | the clones run on the same boards, several on the M72 where the parent has an M81 or M82 |
| New CPU crate `rc-v30` in retroclawd-core: V30 and V35, with its own disassembler | no core had one. Judged by SingleStepTests/v30 (commit `2ba1d25`) |
| NEC's names for instructions and registers; the V30's 8080 mode left out | the chip is NEC's; no game here uses the mode |
| Clock counts from NEC's manual, with the instruction queue as MAME counts it | the manual gives no times for an empty queue |
| `mcs51` (i8751) and `upd71059` as crates in `machines/arcade/crates/chips` | only arcade boards use them |
| The 8751 runs its real program where a dump exists; `dbreedm72` and `dkgensanm72` are simulated | no dump; their service mode's ROM test fails, as in MAME |
| Where samples start is found in the sample ROM, not taken from MAME's lists | those lists are the authors' tables; the zeros in the ROM give the same places |
| The decoding table of the protected V35 is written out in `key.rs` | the content of the chip, not to be had otherwise; credited |
| PALs and PROMs of a set are not asked for | nothing reads them |
| Kept where MAME differs: 24 clocks for INC/DEC of a word at an odd address (I47), one fetch of a repeat prefix (I48) | NEC's manual; I48 is an effect of MAME's scheduler |
| Black until the program writes the palette (I49) | MAME shows default colours of its own |
| `ltswords`' foreground lies as in MAME, one dot right of FBNeo's | no document decides it |
| The picture is drawn eight dots at a time in 64-bit words, with a rule for one dot as the reference in the tests | Air Duel was slower than MAME (0.86) before |
| `capture_mame.py --offset` moves the frames compared too | `rtype` starts 13 frames later in MAME (I48) |

### Results
- MAME, 0 pixels differ once the program has set its palette (frame 160-300; I49), at a constant distance in frames: the eight
  games in attract mode to frame 3000 (every 50th), in play with steady scripted input to frame 8000 (every 100th), with the
  screen flipped, with other lives, difficulty, coin and cabinet switches, and in service mode; the 19 clones in attract mode
  to frame 2500, five of them in service mode. Two players to frame 2000 too. Not compared: the pages inside service mode.
- With MAME's extra prefix fetches put in (I48) and its INC/DEC count, for the test only, `rtype`, `rtype2` and `dbreed` stayed on MAME's clock to the
  instruction, and all work and video RAM of `dbreed` was equal for 2 400 frames.
- The switch tables were compared with `mame -listxml`: names, values and factory settings.
- FBNeo, frames 1395-1405: seven games within 2 of 255 a channel. `ltswords`: title and ranking equal but for the text's one dot;
  its demo fight goes another way.
- Sound (`check_sound.py`): loudness correlates 0.96-1.00, no delay, peak level within 6%. The script's pitch ratio is within its 5% except
  1.10 for `rtype2`: its spectrum peaks at MAME's frequencies and is mostly within 1 dB below 8 kHz; above, ours is 2-3 dB louder.
- Speed: `docs/bench/arcade.md`.

## DoDonPachi, Air Gallet, Hotdog Storm, Thunder Heroes (2026-12-31)

Issue #377. Started from retroclawd `c685b066`, retroclawd-core `bfeb0fa` and retroclawd-tools `6e98436` (neither needed a change). References: MAME 0.289
(`mame.exe`, SHA-256 `af6966108d9b52c22465c6d50f4e5d50cc371b50f2d27dc443935f287aad37a3`) and the FBNeo core pinned under "Irem M72 family".

| Decision | Reason |
|---|---|
| One crate `boards/cave-68000` with a cabinet for each game | owner named the four as one hardware; they share the 68000, the 038 and the 013, and differ in maps, formats and sound |
| The parents and their 14 clones; no other game of MAME's `cave.cpp` | the owner's list; another is mostly a cabinet entry |
| `ymz280b` in `machines/arcade/crates/chips`, `ym2203` in `shared/crates/chips` | the first is an arcade part, the second is in home computers too |
| The FM part of `ym2610` moved to the shared `opn-fm`, used by both chips | the same Yamaha design; the Neo Geo's sound is unchanged |
| The YM2203's prescaler registers are not followed | Hotdog Storm never writes them (3000 frames with a game) |
| `--dump-registers` goes on when a board lacks the second CPU | the machine lists the CPUs of all its boards; DoDonPachi has one |
| The 68000 stands 50 microseconds after a command to the Z80 (V36), and Air Gallet's is reset a second time (V6) | MAME's way; no document tells what the boards do |
| The YMZ280B interrupts when a sample ends, not at MAME's next sound update (V47) | the chip's own behaviour; MAME's schedule was put into a test copy only, to prove that it is the whole difference |
| Writes of an instruction that come after the end of a frame wait for the next picture (V4) | Air Gallet writes a layer register 11 clocks after it |
| A shrunk sprite shows the pixels MAME shows, not FBNeo's (V24) | no document decides it |
| Rounds of a 68000 loop that waits are left out, but for loops that read the hardware; off in `rcdd` | over half of the 68000's time; 18 sets, 4000 frames each: picture, sound and state the same to the bit. A debugger wants every instruction |
| Watchdogs, coin counters and Air Gallet's tile bank bit left out | the first two show nothing; the bit has no effect with the ROM there is (V18) |
| `rcasm`, `rcdis`, `rcld`: nothing to add | both CPUs exist |

### Results
- MAME, every frame compared, 0 pixels differ: attract mode of all 18 sets to frame 2500 or 3000, but for 138 frames of `ddonpacha` (V47);
  play with scripted input to frame 3000-3500; play with the screen flipped; the test menus of the three games that have one; six sets of switches
  of `theroes`.
- Two kinds of difference, both explained. `ddonpach`'s played scenes drift from MAME's by a step because of V47: with MAME's schedule in a
  test copy the played run (3500 frames) is equal, and a flipped one (5200) is up to a sample that ends 182 clocks after one of MAME's updates.
  One `theroes` run has 14 frames in which the figure stands a dot off: a key press that falls on the end of a frame is seen by an
  instruction that is running at that moment in MAME and by the next one here.
- FBNeo, frames 300 to 1500: `ddonpach`, `agallet` and `theroes` within 2 of 255 a channel, up to 40 frames apart. `hotdogst`: 51-623 pixels, in
  shrunk sprites (V24).
- Sound (`check_sound.py`, the whole played run): see the table. Two faults were found this way: levels twice MAME's (the YMZ280B, the
  YM2203's SSG; V58), and Hotdog Storm's tune falling behind because timer B did not start with the chip's divider (V50).

  | Game | Correlation | Peak loudness, ours / MAME | Pitch ratio |
  |---|---|---|---|
  | `ddonpach` | 1.000 | 1.00 | 1.000 |
  | `agallet` | 0.999 | 0.93 | 0.988 |
  | `hotdogst` | 0.955 | 1.01 | 1.015 |
  | `theroes` | 1.000 | 1.00 | 1.000 |

- Speed: `docs/bench/arcade.md`.
