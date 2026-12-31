# Game Boy and Game Boy Color: hardware facts

Tags: `[H]` published documentation (Pan Docs, the SM83 instruction tables), `[O]` observed in MAME 0.289 run as a black box, `[H?]` not settled.

| Fact | What | Source |
|---|---|---|
| GC1 | The header at `$0100-$014F` names the bank chip (`$0147`), the ROM and RAM sizes and whether the game knows the Color (`$0143` bit 7). | [H] |
| GC2 | MBC1: 5 bits of bank and 2 more that go to the ROM bank or the RAM bank by the mode register; bank 0 becomes 1. | [H] |
| GC3 | MBC2: 4 bits of bank, chosen by address bit 8; 512 half bytes of RAM in the chip. | [H] |
| GC4 | MBC3: 7 bits of bank; `$08-$0C` in the RAM bank register show the calendar, which 0 then 1 at `$6000` latches. | [H] |
| GC5 | MBC5: 9 bits of bank, bank 0 stays 0; with a motor RAM bank bit 3 is its switch. | [H] |
| GC6 | The calendar's counters have only their own bits: one set above its limit runs to its end without a carry. | [H] |
| GP1 | 154 lines of 456 dots; 80 dots of sprite search, then at least 172 of pixels, then the horizontal blank. | [H] |
| GP2 | The status interrupt is the rise of one line all its sources share. | [H] |
| GP3 | The last line shows number 153 for four dots, then 0. | [H] |
| GP4 | The sprite search's interrupt also comes in line 144. | [H] |
| GP5 | The first line after the screen goes on has no sprite search, and its picture is not shown. | [H] |
| GP6 | The pixels are late by SCX mod 8 dots, by 6 for the window, and by 6 to 11 for each sprite. | [H] |
| GP7 | Ten sprites a line, the first of the table; on the Game Boy the leftmost wins, on the Color the first of the table. | [H] |
| GP8 | The window has a line counter of its own; WX is its column + 7. | [H] |
| GP9 | The processor cannot reach the video RAM while pixels are drawn, nor the sprite table then and in the search. | [H] |
| GP10 | Color: a second bank holds attributes: palette, bank, flips, priority. | [H] |
| GP11 | Color: LCDC bit 0 clear takes the background's priority away; on the Game Boy it turns the background off. | [H] |
| GP12 | A sprite always shows over background colour 0. | [H]; MAME differs, below |
| GA1 | A 512 Hz sequencer driven by the divider: lengths on every second step, sweep on 2 and 6, envelopes on 7. | [H] |
| GA2 | Square channels: four duty cycles, a step every (2048 - period) x 4 clocks. | [H]; pitch [O] |
| GA3 | The sweep turns the channel off when it leaves the range, also when it only calculates. | [H] |
| GA4 | After a sweep that subtracted, adding again turns the channel off. | [H] |
| GA5 | The wave channel steps every (2048 - period) x 2 clocks and skips sample 0 after a start. | [H]; pitch [O] |
| GA6 | Noise: a shift register of 15 bits, or 7. | [H] |
| GA7 | A channel whose analogue stage is off (the upper five volume bits clear) is silent and stays off. | [H] |
| GA8 | Turning a length counter on in the half that does not count next counts once. | [H] |
| GA9 | With the sound off its registers read 0 and ignore writes; the Game Boy keeps the lengths. | [H] |
| GJ1 | `$FF00`: bits 5 and 4 low pick the buttons and the directions; bits 0-3 are low when held: right, left, up, down; A, B, Select, Start. | [H] |
| GB1 | What the start-up ROM leaves: registers `AF BC DE HL SP`, the divider, the sound registers and the logo. | [H] |

## Checked against MAME

- `cpu.gb` (`scenarios/gb/check.py cpu`): 420 instructions (every one that is no jump) with 256 pairs of operands and all flags each, and the time
  of 64 of each. All 1260 bytes of results equal MAME's.
- `picture.gb`: 55 of 23040 pixels differ. 8 or fewer at the left of a line whose scrolling the interrupt has just changed, and one column (79) left of the
  window, which MAME paints another way.
- `picture.gbc`: 247 of 23040 pixels differ, most of them where a sprite and the background both have their priority bit set and the background is colour 0:
  we show the sprite (GP12), MAME hides it. Pan Docs says the sprite shows.
- The three sounds of `picture.gb` have the same pitch: 524.4, 170.7 and 85.7 Hz.

## Open

- No game was at hand. The bank chips, the calendar and the battery files have unit tests only.
- No cable between two machines, no Super Game Boy, no infrared.
- A game of the older machine on the Color is shown in grey: the start-up ROM's own choice of colours needs that ROM (`--boot on`).
