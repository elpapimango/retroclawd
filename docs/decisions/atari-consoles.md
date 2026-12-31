# Atari 5200, 2600, 7800 and Lynx decisions (issues 246, 247, 248; the 5200 had none)

Started from retroclawd `93e429cc`, retroclawd-core `e076347`, retroclawd-tools `c048756`; no open pull requests.
Related: the Atari 8-bit issues 122-125. Branch `atari-consoles-246-248` in retroclawd and retroclawd-tools.

## References (black boxes, libretro cores, SHA-1)

- a5200 `6b437588e3db0ef47460b47d30655774da734662`
- Stella `6ad6fba55ce68cca4c1343ec3080697feb1f5cb6`
- ProSystem `20ae7177fec418d3bb050afcf51477a73112c374`
- Gearlynx `9f2b4626f32e24528b89a3af6b161c87de8c80f6`
- Handy `fe66be3196f0083ec40d6da1f31fb056e8e70401`

## Comparisons

- 5200: eight games match a5200.
- 2600: most games differ from Stella in at most 0.1 % of pixels; Demon Attack 0.37 %, Enduro 0.87 %, Ms. Pac-Man 0.8 %,
  Frogger 2.06 %, Yars' Revenge 6.58 %: a playfield defect, fixed (2026-12-29 below).
- 7800: 17 cartridges run; pictures agree in structure with ProSystem (European dumps run as PAL). Commando and Ballblazer:
  see 2026-12-29 below.
- Lynx: ten games match Gearlynx at frame 2400 up to animation phase. Ours reaches a title later (Electrocop about frame
  640, Gearlynx by 300, Handy between 300 and 500), with the documented CPU tick costs.

## 2026-12-29 (issues 282-285)

- **Manifests**: `machines/atari/atari-{2600,5200,7800,lynx}.manifest.toml` (28 scenarios, no gap); `scenarios/consoles/prepare.py` makes their
  media and goldens. Colours map one to one; the similarity limits are the palettes' difference.
- **Yars' Revenge**: the TIA now latches the playfield where it is read. What is left against Stella is its phosphor blending
  (`stella_phosphor=off`), the random power-on RAM the game draws its neutral zone from, and the palette.
- **Commando, Ballblazer**: they are European games and were run at NTSC timing. `tv` `auto-pal` is what the player picks for a file name
  marked European; Commando then reaches its title and Ballblazer has no strip.
- **Sound**, `scenarios/consoles/sound.py`: tone cartridges on the 2600 (Stella), 5200 (a5200) and 7800 (ProSystem). Every pitch agrees, noises
  differ by their phase. Fixed: the 2600's volume is not a straight line (`s / (30 + s)` of the two voices' sum, Stella's output to
  1 part in 1000); the 7800 uses the same curve on purpose, ProSystem a straight line; TIA against POKEY balanced as in ProSystem;
  AUDC `$A`, silent in ProSystem, is as in Stella.
- **Lynx sound**: the owner's games against Gearlynx, no tone cartridge (encrypted loaders). Waves equal (correlation 0.996 and more) where one
  voice plays. Two defects fixed: a voice above the audible range was sampled as noise instead of averaging out, and an interrupt
  did not wake the CPU while Suzy painted (`lynx4.html`, "CPU Sleep"), so timer-driven music slowed down (Xybots four times).
  Still about 9 % early at start-up: video DMA does not take the bus here (closed 2026-12-30, below).
- **Lynx bus time** (2026-12-30, issue 366): the documentation says the display and the refresh pause the CPU, not for how long, so
  `scenarios/consoles/lynx_bus.asm`, a program without an encrypted loader, times fixed work in Gearlynx: 244 ticks a displayed line, 4 in every
  256 for the refresh; a fetch takes 4 ticks only right after the fetch before it (else 5), operands included; the sound registers 18.
  `atari-lynx/tests/bus.rs` agrees within 0.3 % at real line lengths. Suzy is not slowed: the games' music fits Gearlynx better so, and
  Handy and Beetle Lynx paint as fast with the display on. First sounds are now within 1 % (7.93 s against 7.88 s, Ms. Pac-Man). The three
  cores differ a lot from each other here; Gearlynx is the one the games' start times were compared with.

## Decisions

- **5200 is a profile of the Atari 8-bit machine.** Reason: same chips.
- **5200: keys 4-9 of pads 2-4 are on no key.** Reason: a keyboard has no room for four keypads.
- **2600: no keypads, driving controller or light gun; the palette is an approximation; switches toggle; the television
  is found from the line count and `tv` overrides the region.** Reason: not needed by the games on hand.
- **7800: boards other than flat and SuperGame are refused; PAL uses the NTSC hue table; a `.7z` with several files
  gives its one `.a78`; 2600 cartridges run as on a 2600.** Reason: no dump or source for the rest.
- **Lynx: its own 65SC02 crate in the family.** Reason: changing the published `rc-mos6502` would need a publish.
- **Lynx: no ComLynx, mono sound; the timer interrupt latches whatever the mask.** Reason:
  single player; the documentation gives the latch.
- **rcd's firmware lookup unpacks a `.7z` as well as a zip.** Reason: RomM stores the 5200 and 7800 BIOS that way.
- **SKIPPED (hardware-only): analogue colour, controller electrical behaviour.** Reason: no real machines.
- Tools gaps: retroclawd-tools `docs/decisions/atari.md`.

## Input

2600: joysticks, fire, Select, Reset, difficulty, colour switch, paddles. 5200: stick, two fire buttons, keypad, Start,
Pause, Reset. 7800: two joysticks with two buttons, Select, Pause, Reset, difficulty. Lynx: pad, A, B, Option 1, Option 2,
Pause. All mapped; exceptions above.

## Rule 14

`tools/smoke_test.sh`: 34 older cases unchanged, the Atari 8-bit ones run with the Altirra ROMs; four new cases recorded.
No shared published crate changed. `tools/pipe_check.sh` passes on the four consoles.
