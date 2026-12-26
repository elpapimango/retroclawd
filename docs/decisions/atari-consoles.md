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
  Frogger 2.06 %, Yars' Revenge 6.58 % (not investigated).
- 7800: 17 cartridges run; pictures agree in structure with ProSystem (European dumps run as PAL). Open: Commando still
  shows its copyright screen at frame 1800 where ProSystem shows the title; a dark red strip at the top of Ballblazer.
- Lynx: ten games match Gearlynx at frame 2400 up to animation phase. Ours reaches a title later (Electrocop about frame
  640, Gearlynx by 300, Handy between 300 and 500), with the documented CPU tick costs.

## Decisions

- **5200 is a profile of the Atari 8-bit machine.** Reason: same chips.
- **5200: keys 4-9 of pads 2-4 are on no key.** Reason: a keyboard has no room for four keypads.
- **2600: no keypads, driving controller or light gun; the palette is an approximation; switches toggle; the television
  is found from the line count and `tv` overrides the region.** Reason: not needed by the games on hand.
- **7800: boards other than flat and SuperGame are refused; PAL uses the NTSC hue table; a `.7z` with several files
  gives its one `.a78`; 2600 cartridges run as on a 2600.** Reason: no dump or source for the rest.
- **Lynx: its own 65SC02 crate in the family.** Reason: changing the published `rc-mos6502` would need a publish.
- **Lynx: no ComLynx, mono sound, no cycle stealing by video DMA; the timer interrupt latches whatever the mask.** Reason:
  single player; the documentation gives the latch and no stealing figure that the games need.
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
