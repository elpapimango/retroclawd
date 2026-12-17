# Open items by machine (2026-12-17)

32 machine ids: 22 home computers, 10 consoles (`rcd --list-machine`). Collected from `TODO.md`, `STATUS.md` and each adapter's notes and gap files;
the items were not re-tested for this list, and some of those notes are old. Order and status words are `TODO.md`'s; when an item closes,
remove it here too.

## Sinclair (4)

| Machine | Open |
|---|---|
| `sinclair-zx81` | Nothing recorded |
| `sinclair-zx-spectrum`, `-128`, `-2a3` | More models (+3e/SE, Timex, Pentagon, Scorpion); more disk interfaces (WD1793 first); RZX replay and libspectrum/Fuse interchange; reverse stepping in the debugger. ULA snow is blocked: no source |

## Amstrad (6)

| Machine | Open |
|---|---|
| `amstrad-cpc464`, `-cpc664`, `-cpc6128` | No known gaps. Light pen not modelled; video mode 3 and the FDC acid programs parked |
| `amstrad-cpc464plus`, `-cpc6128plus`, `amstrad-gx4000` | No reference emulator, so their pictures are not compared |

## Commodore (3)

| Machine | Open |
|---|---|
| `commodore-c64` | 6567R56A NTSC video chip; some cartridge quirks (Retro Replay, Expert); user port RS-232; printer graphics |
| `commodore-c128` | Fast/burst serial; the 1571's MFM side; VDC light pen |
| `commodore-vic20` | Sub-clock video fetch phases, interlace, light pen, paddles, serial/printer/user port (`machines/commodore/docs/vic20-gaps.md`) |

## Atari (7)

| Machine | Open |
|---|---|
| `atari-800`, `atari-800xl`, `atari-65xe`, `atari-130xe` | 2 known gaps each (fast mode); original Atari OS ROMs not verified; composite colour effects, connected paddles (`machines/atari/docs/atari800-gaps.md`) |
| `atari-st`, `atari-mega-st` | No known gaps |
| `atari-ste` | 2 known timing gaps (P29, P34), parked |

## Amiga (3)

| Machine | Open |
|---|---|
| `amiga-500`, `amiga-500plus` | A500 slot contention; `.adz` images; BEAMCON0 and SHRES stored only |
| `amiga-1200` | 1 known gap in the manifest (S1 screen); scan doubling |

## Sega (4)

| Machine | Open |
|---|---|
| `sega-genesis` | 32X; real Game Genie / Action Replay cartridge ROMs |
| `sega-cd` | Accurate mode, FMV speed, `[H?]` facts |
| `sega-master-system`, `sega-game-gear` | YM2413, SG-1000 / SC-3000 modes, exotic mappers, light phaser, paddle; 53 SMS and 23 GG games differ from the reference (`machines/sega/docs/sms-facts.md`); noise level not compared |

## Nintendo (2)

| Machine | Open |
|---|---|
| `nintendo-nes` | Mappers above 4 (HELD); one differing frame in Mega Man 3 and Super Mario Bros. 3; `cpu_timing_test6` not judged; output level not re-measured |
| `nintendo-snes` | DSP-1, SuperFX, SA-1 and hi-res/interlace (HELD); fade-in below brightness 8; colour math low bits; Mode 7 not compared |

## NEC (2)

| Machine | Open |
|---|---|
| `nec-pc-engine` | SuperGrafx not tested with games; VRAM/sprite DMA durations parked (`machines/nec/docs/pcengine-gaps.md`) |
| `nec-pc-engine-cd` | Arcade Card, disc swapping, the CD audio sample readout (`$1805/$1806`) |

## SNK (1)

| Machine | Open |
|---|---|
| `snk-neo-geo` | No default keys for the second player and Select; some sound details and sets not compared (`machines/snk/docs/neogeo-gaps.md`) |

## Not tied to one machine

Speed work on the thinnest machines; the remaining `--help` work; GDB watchpoints; submitting firmware to RetroBIOS (needs the owner);
publishing `rcrom` (HELD).
