# Capcom 1942 board: hardware facts

Source tags: `[M]` read in MAME 0.289's `src/mame/capcom/1942.cpp` / `1942_v.cpp` (BSD-3-Clause, copyright Paul Leaman,
Couriersud; reading approved by the owner 2026-12-25; facts restated here, no code copied; board notes there are by Guru).
`[O]` observed in MAME's output (`-listxml`, the Lua memory maps). `[H?]` unverified.

## Clocks and frame
| Id | Fact | Source |
|---|---|---|
| A1 | 12 MHz crystal. Main and sound Z80 at 3 MHz, two AY-3-8910 at 1.5 MHz. Pixel clock 6 MHz. | [M][O] |
| A2 | 384 clocks a line, 262 lines; lines 16-239 are visible, all 256 pixels. 192 CPU clocks a line, 50 304 a frame, 59.637 Hz. | [M][O] |
| A3 | The monitor is turned 270 degrees: the 256 x 224 raster is shown 224 wide, 256 high. | [O] |

## Interrupts
| Id | Fact | Source |
|---|---|---|
| A4 | At the start of line `n` (0-261) PROM `sb-1.k6` is read at `n & 0xFF`. Bit 3: main CPU INT. Bit 2: sound CPU INT. Each stays pending until taken. | [M] |
| A5 | The main CPU runs interrupt mode 0; the byte on the bus is `0xC7 \| ((prom << 3) & 0x18)`: `RST 08h` or `RST 10h`. | [M] |

## Main CPU
| Id | Fact | Source |
|---|---|---|
| A6 | `0000-7FFF` ROM, `8000-BFFF` bank; `C000` system, `C001` P1, `C002` P2, `C003` DSW A, `C004` DSW B; `CC00-CC7F` sprite RAM (write only); `D000-D7FF` text RAM; `D800-DBFF` background RAM; `E000-EFFF` RAM. Unmapped reads give `0xFF`. | [M][O] |
| A7 | `C800`, `C801`: two sound latches. `C802`, `C803`: background scroll, low and high byte. `C805` bits 0-1: background palette bank. `C806` bits 0-1: ROM bank. | [M] |
| A8 | `C804`: bit 7 flips the screen, bit 4 holds the sound CPU in reset, bit 0 is the coin counter. | [M] |
| A9 | Bank `n` is 16 KiB at `0x10000 + n * 0x4000` of the main region; what no ROM fills reads `0xFF`. Bank 0 after reset. | [M] |

## Sound CPU
| Id | Fact | Source |
|---|---|---|
| A10 | `0000-3FFF` ROM, `4000-47FF` RAM, `6000`, `6001` the latches (read), `8000`/`8001` AY 1 address/data, `C000`/`C001` AY 2. A latch write raises no interrupt. | [M][O] |
| A11 | The AY outputs go through an analogue network (MAME simulates it with a netlist). Not modelled; a plain sum is used. | [M] |

## Inputs
| Id | Fact | Source |
|---|---|---|
| A12 | All active low. System: 0 start 1, 1 start 2, 4 service coin, 6 coin 2, 7 coin 1. P1/P2: 0 right, 1 left, 2 down, 3 up, 4 button 1, 5 button 2. | [M] |
| A13 | DSW A default `0xF7`: bits 0-2 coin A, bit 3 cabinet (0 upright), bits 4-5 bonus life, bits 6-7 lives. DSW B default `0xFF`: bits 0-2 coin B, bit 3 service mode, bit 4 flip screen, bits 5-6 difficulty, bit 7 screen stop. | [M][O] |

## Video
Bit 7 of a ROM byte is its first pixel. All coordinates are raster coordinates (before the monitor turn).
| Id | Fact | Source |
|---|---|---|
| A14 | Order, bottom to top: background, sprites, text. | [M] |
| A15 | Text: 32 x 32 tiles of 8 x 8, rows first. Code = `vram[i] + ((attr & 0x80) << 1)`, attr = `vram[0x400 + i]`, colour `attr & 0x3F`. Pixel value 0 is transparent. | [M] |
| A16 | Text tile: 16 bytes, 2 bytes a row, 4 pixels a byte. Pixel `j` of a byte: high bit = bit `3 - j`, low bit = bit `7 - j`. | [M] |
| A17 | Background: 32 columns x 16 rows of 16 x 16 tiles, 512 pixels wide, scrolled in x (`(x + scroll) mod 512`). Tile (col, row) is at `col * 32 + row`, its attribute at that `+ 16`. Code = `byte + ((attr & 0x80) << 1)`, colour `attr & 0x1F`, bit 5 flips x, bit 6 flips y. | [M] |
| A18 | Background tile: 8 pixels a byte, three planes, each a third of the region, the first third the high bit; 32 bytes a tile a plane: rows 0-15 of the left half, then of the right half. | [M] |
| A19 | Sprite entry, 4 bytes: code = `(b0 & 0x7F) \| (b1 bit 5 << 7) \| (b0 bit 7 << 8)`; colour `b1 & 0x0F`; height `b1 >> 6` = 1, 2, 4, 16 tiles (code's low bits cleared to that); y = `b2`; x = `b3 - (b1 bit 4 << 8)`. | [M] |
| A20 | Sprite tile: 64 bytes a tile in each half of the region; 2 bytes a row, 4 pixels a byte, the right 8 pixels 32 bytes further. Pixel `j`: bit 3 = second half bit `3 - j`, bit 2 = second half bit `7 - j`, bit 1 = first half bit `3 - j`, bit 0 = first half bit `7 - j`. Value 15 is transparent. | [M] |
| A21 | On line `y` a sprite shows row `d = (y - b2) mod 256` if `d` is less than its height and `b2 + d < 256`. | [M] |
| A22 | Entries looked at on line `y`: 0-15, then 16-23 if bit 7 of `y - 1` is 0, else 24-31; with the screen flipped it is bit 7 of `y + 1`, `y` being the line before the turn (A23). The earlier entry wins a pixel. | [M][O] |
| A23 | Flip screen turns the whole picture 180 degrees. | [O] (pictures equal MAME's with the switch on) |
| A26 | The whole picture is drawn from the video memories and registers as they are at the start of line 240, as MAME does. The game writes some text while the beam passes it ("INSERT COIN" at lines 151-155, its text covering lines 80-167); drawn line by line it would show in part for one frame (#335). | [M][O] |
| A27 | MAME powers on at line 240, this board at line 0, so the first interrupt comes 22 lines earlier here and the 4th frame shows a memory fill at another point. From the 5th frame on every frame is equal. The phase after a real reset is arbitrary. | [O] |

## Colour
| Id | Fact | Source |
|---|---|---|
| A24 | 256 colours from three 4-bit PROMs `sb-5` (red), `sb-6` (green), `sb-7` (blue); bits 0-3 weigh `0x0E, 0x1F, 0x43, 0x8F`. | [M] |
| A25 | Lookup PROMs give the colour number: text `0x80 \| sb-0[colour * 4 + pixel]`; background `(bank << 4) \| sb-4[colour * 8 + pixel]`; sprites `0x40 \| sb-8[colour * 16 + pixel]`. | [M] |

# Capcom CPS1 board: hardware facts

Source tags: `[M]` read in MAME 0.289 (tag `mame0289`) `src/mame/capcom/cps1.cpp`, `cps1_v.cpp`, `cps1.h` (BSD-3-Clause,
copyright Paul Leaman), `src/devices/sound/okim6295.cpp` (BSD-3-Clause, copyright Mirko Buffoni, Aaron Giles) and
`okiadpcm.cpp` (BSD-3-Clause, copyright Andrew Gardner, Aaron Giles); reading approved by the owner 2026-12-26; facts
restated here, no code copied. `[O]` observed in MAME's output. FBNeo's source was not read for these.

## Clocks, frame and boards
| Id | Fact | Source |
|---|---|---|
| C1 | 68000 at 10 MHz; Z80 and YM2151 at 3.579545 MHz; OKI M6295 at 1 MHz. | [M][O] |
| C2 | Pixel clock 8 MHz, 512 clocks a line, 262 lines; lines 16-239 and clocks 64-447 are visible (384 x 224, unrotated), 59.637 Hz. 640 CPU clocks a line, 167 680 a frame. | [M][O] |
| C3 | 68000: ROM from 0; video RAM `$900000-$92FFFF`; work RAM `$FF0000-$FFFFFF`; CPS-A registers `$800100-$80013F`; CPS-B `$800140-$80017F`. | [M] |
| C4 | `$800000-7`: the sticks and buttons, player 2 in the high byte, player 1 in the low byte; bits: right, left, down, up, buttons 1-3; 0 is pressed. | [M] |
| C5 | `$800018-F`: words whose high byte is the system inputs, then switch banks A, B, C; the low byte reads `$FF`. `$800030` drives the coin counters and lockouts: in the high byte, bits 8-9 count and bits 10-11 open coin slots 1 and 2; a coin put in a shut slot is not seen (1941 shuts both during its warning screen). The slots are open until the first write. | [M] |
| C6 | System inputs: coin 1, coin 2, service coin, -, start 1, start 2, test switch (bit 6). Willow's switches: coins and cabinet (A), difficulty, Nando speed, magic continue (B), lives, vitality, flip, demo sound, continue, game/debug mode (C). | [M][O] |
| C7 | The 68000 gets a level 2 interrupt at the start of line 240 (vertical blank); the acknowledge cycle clears it and takes the autovector. Early B-boards tie the level 4 line off. | [M] |
| C8 | A write to `$800180-7` sets the sound latch (the low byte, or the high byte of a byte write there); `$800188-F` a second latch from the low byte. | [M] |
| C9 | 68000 timing as MAME runs it: the raster starts in vertical blank and the first instruction runs 34 clocks after that (the real phase after reset is arbitrary). The interrupt is autovectored, so its acknowledge waits for the E clock (a tenth of the CPU clock): the next edge at least 4 clocks on, then 1 clock. MAME takes a new request in only when a bus cycle or an instruction ends, and samples the level before an instruction's last bus cycle, or after it where internal work follows (shifts, multiplies). So a request is seen if it stands when the cycle before the last one ends, or when the instruction starts if that is later (ordinary instructions; a pause before the last cycle, as in a branch not taken or a `TRAP`, does not help it), or when the last one ends where the instruction goes on inside. With these, all 1 185 vertical blank interrupts of a scripted 1 200 frame run interrupt the same instruction as in MAME. | [M][O] `src/devices/cpu/m68000/m68000.cpp` (`vpa_sync`, `vpa_after`), MAME instruction traces |

## Video (CPS-A and CPS-B)
| Id | Fact | Source |
|---|---|---|
| C10 | Three tile layers (8 x 8, 16 x 16, 32 x 32 tiles, each 64 x 64 tiles) and sprites. A whole frame is drawn from the registers and video RAM as they are at the vertical blank (Willow has no raster interrupt). | [M] |
| C11 | CPS-A registers (words): pointers to sprites, scroll 1, 2, 3, the row scroll table and the palette; X and Y scroll of the three layers; the row scroll table's start (16); video control (17: bit 0 row scroll, bit 2 scroll 2 on, bit 3 scroll 3 on, bit 15 flip). | [M] |
| C12 | A pointer register is an address / 256, rounded down to the table's alignment (tile maps `$4000`, sprites and row scroll `$800`, palette `$400`), inside a 256 KB window of video RAM. | [M] |
| C13 | Graphics are 4 bit planes: 4 bytes give 8 pixels, the last byte the top bit, bit 7 the left pixel. Pen 15 is transparent. | [M] |
| C14 | A tile map entry is two words: code and attribute (colour 0-4, flip X 5, flip Y 6, priority group 7-8). Maps are stored in 2 KB page order, rows first within a column. An 8 x 8 tile uses the left or right half of its 64 byte unit by its column's parity. Scroll 3 codes are 14 bits. | [M] |
| C15 | Sprites are 4 words (X, Y, code, attribute: colour, flips, block width in bits 8-11 and height in bits 12-15); an attribute with `$FF` in the high byte ends the list; the first entry is on top; coordinates are 9 bit raster positions. The list is copied at the vertical blank and shown a frame later. A block's codes step by 1 across (within 16) and by 16 down. | [M] |
| C16 | Writing the palette pointer copies up to six pages of 512 colours from video RAM; CPS-B's palette control register says which pages. A skipped page is skipped in video RAM only after one was copied. Page 0: sprites, 1-3: scroll layers, 4-5: stars. | [M] |
| C17 | A colour is brightness (bits 12-15), red, green, blue (4 bits each): channel = nibble * 17 * (15 + 2 * brightness) / 45. The picture's background is colour `$BFF`. | [M] |
| C18 | Row scroll: scroll 2's line `y` of the raster adds the word at `(start + y) & $3FF` of the row scroll table to its X scroll. | [M] |
| C19 | CPS-B's layer control register holds the drawing order (4 fields of 2 bits from bit 6: 0 sprites, 1-3 scroll 1-3) and the layer enable bits. Where the layer directly under the sprites draws a pen set in the priority register of its tile's group, sprites do not cover it. | [M] |
| C20 | CPS-B-03 (Willow): number `$0003` at `$24`; layer control `$30`; priority groups 0-3 `$2E,$2C,$2A,$28`; palette control `$26`; enable bits `$20,$10,$08` for scroll 1, 2, 3. | [M] |
| C21 | A PAL on the B-board maps tile codes (in 64 byte units) to the graphics ROM banks by layer. `wl24b` (World, USA): bank 0 of `$8000` units: sprites `0-$4FFF`, scroll 3 `$5000-$6FFF`, scroll 1 `$7000-$7FFF`; bank 1 of `$4000`: scroll 2 `0-$3FFF`. A code outside draws nothing. | [M] |
| C22 | `wl22b` (Japan, B-board 88622B-3): the same graphics in three banks of `$4000`: sprites `0-$3FFF`; sprites `$4000-$4FFF`, scroll 3 and 1; scroll 2. | [M] |
| C23 | Street Fighter II's B-boards come with many CPS-B chips (numbers `$0401-$0408`, or none), each with its own register offsets and layer enable bits; `config.rs` holds them. All The World Warrior sets use the PAL `stf29`, and Champion Edition and Hyper Fighting map the same way: three banks of `$8000`; sprites `0-$7FFF`, `$8000-$FFFF`, `$10000-$11FFF` in banks 0, 1, 2; scroll 3 `$2000-$3FFF`, scroll 1 `$4000-$4FFF`, scroll 2 `$5000-$7FFF` in bank 2. Revisions `sf2ee` and `sf2ue` have the CPS-B chip at `$8001C0` instead of `$800140`. | [M] `cps1_v.cpp`, `cps1.cpp` |
| C24 | The six-button cabinet's kick buttons are on a third input port read through the CPS-B chip (register `$36`, on `sf2ee`/`sf2ue` `$3C`): bits 0-2 player 1's short, forward, roundhouse, bits 4-6 player 2's, active low. Champion Edition and Hyper Fighting run the 68000 at 12 MHz (768 clocks a line) and use the chip `CPS-B-21`, which has no number and multiplies: factors written at `$00` and `$02`, the product read at `$04` (low) and `$06` (high). | [M] `cps1.cpp`, `cps1_v.cpp` |

## Sound
| Id | Fact | Source |
|---|---|---|
| C30 | M6295: a command byte with bit 7 names sample 0-127; the next byte's high nibble picks voices 0-3 and its low nibble the attenuation. A byte without bit 7 stops the voices in bits 3-6. A playing voice ignores a start. | [M] |
| C31 | The sample table at the start of the ROM has 8 bytes a sample: start and end address, 3 bytes each (18 bits). Start not below end plays nothing. | [M] |
| C32 | 4 bit ADPCM, high nibble first; 49 step sizes floor(16 * 1.1^n); the magnitude bits add step, step/2, step/4 to step/8, bit 3 is the sign; the index moves by -1,-1,-1,-1,2,4,6,8; 12 bit signal. | [M] |
| C33 | Attenuation 0-8 is 32, 22, 16, 11, 8, 6, 4, 3, 2 thirty-seconds; 9-15 are silent. | [M] |
| C34 | The status byte is `$F0` plus a bit per playing voice. One sample every 132 clocks with pin 7 high, 165 with it low. | [M] |
| C40 | Z80: ROM `0-$7FFF`, a 16 KB bank at `$8000` (two, the file's upper half), RAM `$D000-$D7FF`, YM2151 `$F000-1`, M6295 `$F002`, bank `$F004`, M6295 pin 7 `$F006`, latches `$F008` and `$F00A`. | [M] |
| C41 | The YM2151's interrupt output is the Z80's INT. | [M] |
| C43 | MAME mixes both YM2151 outputs at 0.35 and the M6295 at 0.30 into one speaker. | [M] |

## The rest of the library (issue #286)
Read as above, and for C55 in `src/mame/shared/kabuki.cpp` (BSD-3-Clause, copyright Nicola Salmoria), for C57 in
`src/devices/machine/timekpr.cpp` (BSD-3-Clause, copyright Aaron Giles, smf), for the dials in
`src/devices/machine/upd4701.cpp` (BSD-3-Clause, copyright smf, AJR).

| Id | Fact | Source |
|---|---|---|
| C50 | Every game has its own CPS-B chip (register places, number, layer enable bits) and B-board PAL (tile codes to ROM banks): `boards/capcom-cps1/src/config.rs`. Some chips have no number; some multiply two registers into a third and fourth. The first boards run the 68000 at 10 MHz, later ones and every QSound board at 12 MHz. | [M] |
| C51 | Two star fields lie behind everything (Forgotten Worlds, Strider and their Japanese versions), switched on by two bits of the layer control register, each with its scroll registers in CPS-A. A field is 16 columns, 32 pixels apart, of 256 bytes, taken from every eighth byte of the graphics ROMs: bits 0-4 the star's place in its column (15: no star), bits 5-7 its colour, which goes through 16 steps (15 with bit 7 set), one every 16 frames. The first picture is number 0. | [M][O] |
| C52 | QSound boards (Warriors of Fate, Cadillacs and Dinosaurs, The Punisher, Slam Masters, Muscle Bomber Duo): the Z80 and QSound chip of the CPS2 (P40-P43) at the same clocks. The 68000 shares the Z80's two memories: `$F18000-$F19FFF` and `$F1E000-$F1FFFF`, a byte in the low half of each word. `$F1C000` and `$F1C002` are players 3 and 4, `$F1C004` opens their coin slots, `$F1C006` is the EEPROM. `$F00000-$F0FFFF` reads the Z80's program ROM as it is, encrypted; Slam Masters checks it. | [M] |
| C53 | The EEPROM (93C46) is wired for 128 bytes on the QSound boards and 64 words on Pang! 3. | [M] |
| C54 | Players 3 and 4 have an input port each: right, left, down, up, buttons 1 and 2, coin (bit 6), start (bit 7). Slam Masters has three buttons for each of four players. The quiz games have four buttons and no stick. Forgotten Worlds has a uPD4701A that counts two dials in 12 bits: a write to `$800040` or `$800048` sets one to 0, `$800052`/`$800054` and `$80005A`/`$80005C` read the low 8 and high 4 bits. Magical Pumpkin's handle has four positions on the first two bits of the port, one bit changing at a time. The CPS Changer has two pads; its select buttons are bits 2 and 3 of the system inputs. A shut coin slot is not read. | [M][O] |
| C55 | The Kabuki is a Z80 that decrypts its first 32 KB as it reads them. A key of two sets of bit pair swaps, an address offset and an XOR value belong to each game; opcodes and data are decrypted with different values made from the address. Instructions come from the opcode side as a whole, also where a CPU core reads its opcode a second time. | [M] |
| C56 | Ganbare! Marine Kun uses two raster counters: loaded from their registers at line 0, down one a line; at 0 a level 4 interrupt (level 6 together with the vertical blank) comes the given number of pixel pairs into the line. The CPS2 has the same (P4). | [M] |
| C57 | Ganbare! Marine Kun's work RAM has an M48T35 behind its low bytes: 32 KB kept by a battery, its last eight bytes a clock: control (bit 7 write, bit 6 read: the registers stand still), seconds (bit 7 stops it), minutes, hours, day of the week, date, month, year, in decimal digits. | [M] |
| C58 | Pang! 3's program is encrypted in the low byte of each word from `$80000` on: each byte value stands for another, the same at every address. | [M] |
| C59 | The DIP switches of all titles are in `adapters/arcade-adapter/src/cps1_dips.rs`. The later games have none, or one, that stops the game; their settings are in the EEPROM. | [M] |

# Capcom CPS2 board: hardware facts

Source tags: `[M]` read in MAME 0.289 (tag `mame0289`), all BSD-3-Clause: `src/mame/capcom/cps2.cpp` (copyright Paul Leaman,
Andreas Naive, Nicola Salmoria), `cps2crypt.cpp` (the same and Charles MacDonald), `cps1.cpp`, `cps1_v.cpp`, `cps1.h` (Paul Leaman),
`src/devices/sound/qsound.cpp` (Vas Crabb), `qsoundhle.cpp`, `qsoundhle.h` (superctr, Valley Bell),
`src/devices/machine/eeprom.cpp`, `eepromser.cpp` (Aaron Giles), `src/devices/cpu/m68000/m68000gen.py` (Olivier Galibert); reading
approved by the owner 2026-12-26; facts restated here, no code copied. `[O]` observed in MAME's output or in the games' files. `[H?]` unverified.
Facts C10-C19 (tile layers, palette, row scroll) hold for CPS2 too, except where this section says otherwise.

## Clocks and interrupts
| Id | Fact | Source |
|---|---|---|
| P1 | 68000 with a 16 MHz crystal. RAM wait states are not known, so MAME runs it at 0.7375 of that, 11.8 MHz; this board does the same, to match. Z80 at 8 MHz, QSound chip at 60 MHz. | [M] |
| P2 | Pixel clock 8 MHz, 512 clocks a line, 262 lines, 384 x 224 visible at (64, 16), 59.637 Hz, as CPS1. 755.2 clocks of the 68000 a line at 11.8 MHz. | [M] |
| P3 | The vertical blank (start of line 240) raises interrupt line IPL1, the raster compare IPL2: level 2, 4 or, with both up, 6. Any acknowledge clears both and takes the autovector. | [M] |
| P4 | Two 9-bit line counters (CPS-B `$10` and `$12`) load their reload values at line 0 and count down at every other line. When one is 0, the raster interrupt comes `n` times two pixel clocks into the line, `n` being bits 1-8 of CPS-B `$0E`. A write sets the reload value; with bit 15 set it sets the counter too. Both reload values are `$1FF` at power-on. Reading `$10`, `$12` gives the counter, `$0E` the pixel pairs left to the position (bits 1-8) and the bit 0 written. | [M] |
| P5 | The picture is drawn in strips: when the raster interrupt comes, everything up to and including the current line is drawn with the registers as they are; the rest at the next one or at the vertical blank. The colours are those at the vertical blank for the whole picture. | [M] |

## 68000 memory map
| Id | Fact | Source |
|---|---|---|
| P6 | `$000000-$3FFFFF` ROM. Program fetches (all accesses in program space, PC-relative operands too) see it decrypted, data accesses see it raw (P20). | [M] |
| P7 | `$400000-$40000B`: object output registers (words): 2 is the layer priorities, 4 and 5 the X and Y offset of the sprites. `$660000-$663FFF` and `$664000-1` RAM. `$FF0000-$FFFFFF` work RAM. | [M] |
| P8 | `$618000-$619FFF`: 4 KB shared with the Z80, in the low bytes; the high bytes read `$FF`. | [M] |
| P9 | Two 8 KB banks of object RAM. `$8040E0` bit 0 selects the bank at `$700000-$701FFF` (write only); the other one is at `$708000-$709FFF`, repeated to `$70FFFF`. | [M] |
| P10 | `$800100-$80017F` and `$804100-$80417F`: CPS-A then CPS-B registers. `$900000-$92FFFF` video RAM. | [M] |
| P11 | Inputs, 0 is pressed. `$804000`: player 1 in the low byte (right, left, down, up, buttons 1-4), player 2 in the high byte. `$804010`: player 3 low, player 4 high; with six buttons bits 0-2 are player 1's buttons 4-6 and bits 4, 5 player 2's buttons 4, 5. `$804020`: bit 0 EEPROM data out, 1 test switch, 2 service coin, 8-11 start 1-4, 12-15 coin 1-4; with six buttons bit 14 is player 2's button 6. | [M] |
| P12 | `$804030` reads the volume control: `$E021` is the loudest. `$8040B0-2` read `$FF` (switches of development boards). There are no DIP switches; settings are made in the test menu and kept in the EEPROM. | [M] |
| P13 | `$804040`, high byte: bits 4, 5, 6 are the EEPROM's data in, clock and select. Low byte: bit 3 lets the Z80 run (0 holds it in reset), bits 4-7 open the coin slots 1-4. | [M] |
| P14 | The CPS-B is a CPS-B-21: no number, factors `$00`, `$02`, product `$04` (low), `$06` (high), layer control `$26`, priority `$28-$2E`, palette control `$30`, enable bits `$02`, `$04`, `$08`. | [M] |
| P15 | The EEPROM is a 93C46 with 64 words of 16 bits: a start bit, 2 bits of command, 6 of address. A read shows a 0 bit first. A write takes 1.75 ms, an erase 1 ms, writing or erasing everything 8 ms; meanwhile the data output is 0 when the chip is selected again. New chips are all ones. | [M] |

## Encryption
| Id | Fact | Source |
|---|---|---|
| P20 | The 20 byte key is a string of 160 bits, first bit of a byte the top one; read backwards from bit 157, going round, it gives ten words. Words 0-3 are the 64-bit key; the low 10 bits of word 9, inverted, times `$4000` plus `$4000` is the end of the encrypted range, which starts at 0 (`$FFFF`: a dead board, only `$FF0000` up). | [M] |
| P21 | An opcode word goes through a four round Feistel network whose 96-bit round key comes from the 64-bit key XOR a 64-bit value; that value is the result of a second such network on the low 16 bits of the word's address, its round key made from the 64-bit key alone. Each round has four S-boxes of six inputs and two outputs. The wiring and S-boxes are the chip's, recovered by Andreas Naive from its behaviour. | [M] |

## Video
| Id | Fact | Source |
|---|---|---|
| P30 | The graphics ROMs give 8 bytes at a time with their address lines turned round: in every 2 MB block, unit `u` of the pictures (18 bits, 8 bytes each) is unit `(u << 1 \| u >> 17) & $3FFFF` of the ROMs. | [M] |
| P31 | Scroll layers take their tiles from the second 8 MB of the graphics (codes + `$20000` in 64 byte units). Sprites reach everything: bits 13 and 14 of the Y word are bits 16 and 17 of the code. | [M] |
| P32 | Sprites: 1 024 entries of four words, X, Y, code, attribute; the list ends at a Y word of `$8000` or more or an attribute of `$FF00` or more. X bits 13-15 are the priority. Position = value + 64 or 16 minus the X or Y offset register, 10 bits; attribute bit 7 leaves the offset out. Colour, flips and block size as C15; only an unflipped block's codes stay within 16 across. The last entry of the list is on top. | [M] |
| P33 | The sprite list (the bank `$8040E0` bit 0 names) and the priority register are copied at the vertical blank. | [M] |
| P34 | Sprites go over all layers, pixel by pixel. The priority register has 4 bits for each layer number (0-3, from bit 0). Take the three layers of the drawing order (entries naming the CPS1 sprites taken out) with their priorities p1, p2, p3. A sprite pixel of priority `i` over the layers a pixel shows: priority 0 is hidden by any layer; if `i` is at most every p, likewise; else layer 1 counts when `i` <= p1, layer 2 when `i` <= p2, layer 3 when `i` <= p3, but the lower of two layers does not count where the upper one shows too and has the smaller priority. A sprite pixel hidden by a layer still hides the sprites below it. | [M] |

## Sound
| Id | Fact | Source |
|---|---|---|
| P40 | Z80: ROM `0-$7FFF`, a 16 KB bank at `$8000` (from byte `$8000` of the ROM files on, 16 banks), RAM `$C000-$CFFF` (shared, P8) and `$F000-$FFFF`, QSound data high `$D000`, low `$D001`, register `$D002`, bank `$D003` (bits 0-3), QSound ready in bit 7 of `$D007`. An interrupt 250 times a second, held until taken; the 4 ms count from when the 68000 lets the Z80 out of reset (seen: MAME's shared RAM writes against ours, sfa3). | [M] |
| P41 | The QSound chip (DL-1425) is a DSP16A with a mask ROM that makes one stereo sample every 1 248 of its 30 MHz cycles, 24 038 Hz. Its program: 16 sample voices, 3 ADPCM voices of a third of the rate, an echo, panning through volume tables for a dry and a wet mix, a 95 tap filter on the wet one, delays. The tables and filters are read from the chip's ROM in the set (`dl-1425.bin`), never stored here. | [M] |
| P42 | Samples are bytes, the top half of a word; the ROMs hold them with the bytes of each word exchanged. | [M] |
| P43 | MAME runs the 68000 to the next scan line, raster interrupt or Z80 interrupt, then the Z80 to the same time. What the Z80 writes in the shared RAM is seen by the 68000 only after that. This board takes the CPUs in the same turns. | [M] |

# Irem M72 boards (M72, M81, M82, M84, M85): hardware facts

Source tags: `[M]` read in MAME 0.289 (tag `mame0289`), all BSD-3-Clause, the files and their copyright holders in
`crates/boards/irem-m72/CREDITS.md`; reading approved by the owner 2026-12-26; facts restated here, no code copied.
`[D]` NEC's V20/V30 user's manual (16-bit V series instructions) or Intel's MCS-51 and 8259A documents.
`[O]` observed in MAME 0.289's output, in its debugger, or in the games' files.
One design built up differently: what differs is a setting of the one crate. No game added here runs on an M85 board.

## Boards and program
| Id | Fact | Source |
|---|---|---|
| I1 | V30 at 8 MHz, Z80 and YM2151 at 3.579545 MHz. An M84 with a protected program has a V35 with a 16 MHz input in place of the V30 and the interrupt controller. The M72 may have an i8751 at 8 MHz. | [M] |
| I2 | A line is 512 dots of 8 MHz, a frame 284 lines: 55.0176 a second. Dots 64-447 and lines 0-255 are seen. Line 256 starts the vertical blank; a machine starts there. | [M] |
| I3 | The program ROMs are in pairs, even byte first. The last 16 bytes of the program are also at `$FFFF0`, where the processor starts. The program is 256 KB (`rtype` and `ltswords` families) or 512 KB from 0; `dbreed`'s M81 has 128 KB at 0 and the next 128 KB at `$60000`. Nothing reads as 0. | [M] |
| I4 | Work RAM is 16 KB: `$A0000` (M72, `hharry`), `$40000` (`rtype`), `$90000` (`dbreed` on M72), `$88000` (`dbreed` on M81), `$E0000` (M84), `$D0000` (M82). | [M] |
| I5 | M72 and M81: sprites `$C0000`, colours of the sprites `$C8000` and of the tiles `$CC000`, foreground `$D0000`, background `$D8000`. M72 also: RAM shared with the 8751 `$B0000-$B0FFF`, all 64 KB of the Z80's RAM `$E0000`. | [M] |
| I6 | M84: sprites `$C0000`, raster register `$B0000`, sprite copy `$BC000`; colours `$A0000` and `$A8000`, tiles `$D0000` and `$D4000`, but `rtype2` has its colours at `$C8000` and `$D8000` and the `ltswords` family its tiles at `$80000` and `$84000`. | [M] |
| I7 | M82: line scroll `$A0000`, tile colours `$A4000`, foreground `$AC000`, background `$B0000-$BFFFF`, sprites `$C0000`, second sprites `$C8000`, sprite colours `$CC000`, raster register `$E0000`, sprite copy `$EC000`. | [M] |
| I8 | The V35's protected program has the first byte of each instruction replaced through a 256 byte table in the chip (behind segment, lock and repeat prefixes, whose own bytes are replaced too). Operands and data are plain. The table's entries for bytes the games never use are unknown. | [M] |
| I9 | Which board each set is for: `crates/boards/irem-m72/src/config.rs`. | [M] |

## Ports and interrupts
| Id | Fact | Source |
|---|---|---|
| I10 | Port 0: the two players, right, left, down, up, buttons 4, 3, 2, 1 from bit 0, player 2 in the high byte. Port 2: start 1 and 2, coin 1 and 2, service coin, from bit 0. A closed switch reads 0; the rest read 1. | [M] |
| I11 | Port 4: the two DIP switch banks, active low. Bit 8 is the flip switch in every game. The later games have another coin table, with "2 coins to start, 1 to continue". | [M] |
| I12 | Out 0: command to the Z80. Out 2: bits 0-1 coin counters, bit 2 flips the screen against the flip switch, bit 3 switches the picture off, bit 4 (M72) lets the Z80 run. Out 4 (M72, M81): copies the sprites. Out 6 (M72, M81): raster register. Out `$80/$82` foreground and `$84/$86` background scroll, y then x. Out `$C0` (M72): sample number. M82: `$8C` bit 6 makes the background 128 tiles wide, the high byte of `$8E` turns scroll by line on. | [M] |
| I13 | The V30's interrupts come through a uPD71059 (an 8259A) at ports `$40/$42`: input 0 the vertical blank, for a line, input 2 the raster line. The V35 has them on its own inputs 0 and 2. | [M][D] |
| I14 | The raster register holds the line plus 128 (9 bits). At the start of that line input 2 is requested; a write withdraws it. Nothing matches before the first write. | [M][O] |
| I15 | An event at a time comes before the instruction that starts at that time. | [M][O] |

## Picture
| Id | Fact | Source |
|---|---|---|
| I20 | Two layers of 64 x 64 tiles of 8 x 8 dots, two words a tile. M72 and M81: bits 0-13 of the first word the tile, 14 flip x, 15 flip y; bits 0-3 of the second the colour, 6-7 the group. M82 and M84: the first word is the tile; bits 0-3 of the second the colour, 5 flip x, 6 flip y, 7-8 the group. | [M] |
| I21 | The group says which pens lie above the sprites: 0 none, 1 the upper eight, 2 and 3 all but pen 0. The rest of the foreground lies above the background, under the sprites; pen 0 of the foreground is clear. Except on the M82 a background tile of group 2 stays under the foreground. | [M][O] |
| I22 | The sprites shown are a copy, made when the program asks. | [M] |
| I23 | Tile graphics are four bit planes in four equal parts of the ROM region, the first the lowest bit. The background has ROMs of its own on the M72, else it shares the foreground's. Tile numbers wrap at the ROM's size. | [M] |
| I24 | The layers lie 128 lines down. Shifts to the left, unflipped and flipped: M81 and M84 foreground 4 and 3, background 6 and 0; M82 4 and 0, 6 and 256; `rtype2` 4 and 0 for both. The flipped background of the M81, and both layers of `rtype2`, lie at line 16 instead. These come from comparing with boards, by MAME's authors. | [M] |
| I25 | M82: the wide background starts 258 dots further right. With scroll by line, line `y` takes its x from word `y + 128` (`383 - y` flipped). | [M] |
| I26 | A sprite is four words: y (9 bits, up from line 384 to its bottom), code, look, x (10 bits, plus 256). Look: colour bits 0-3, flip y 10, flip x 11, height 12-13 and width 14-15 as powers of two of 16 dots. Codes go up by 1 downwards and 8 to the right. A sprite takes as many entries as it is wide. The last one is on top. | [M] |
| I27 | The M82's second sprites are always one wide, lie under the first ones, and have ROMs of their own. | [M] |
| I28 | A palette is 256 colours of 5 bits a component: red at 0, green at `$400`, blue at `$800` of its bytes; address line 9 is not connected; the upper bits read 1. | [M] |
| I29 | Lines drawn at a raster interrupt include the raster line and keep the scroll they were drawn with, but the colours are those of the vertical blank. This is how MAME shows it. The hardware looks its colours up as it draws; whether a game changes them within a picture was not looked into. | [M][O] |

## Sound
| Id | Fact | Source |
|---|---|---|
| I40 | Z80: on the M72 64 KB of RAM the V30 fills while it holds the Z80 in reset; on the others 60 KB of ROM and 4 KB of RAM at `$F000`. | [M] |
| I41 | The interrupt byte is `$FF`, with bit 5 low for a waiting command and bit 4 low for the YM2151: `RST $18` for a command, `RST $28` for the YM2151, `RST $08` for both. | [M] |
| I42 | Ports, M72 and M84 alike: 0 and 1 the YM2151. M72: 2 the command, 6 acknowledges it. The others: `$80` the command, `$83` acknowledges it, `$80/$81` write the sample address in units of 32 bytes, `$82` a sample to the converter, which steps the address, `$84` reads the sample there. The non-maskable interrupt comes at 8 MHz / 1024, 7 812.5 a second. | [M] |
| I43 | An M72 with an 8751: that reads the sample ROM through its external address 0, writes the address at 0 and 1, reads the sample number at 2 and acknowledges it there, and sends samples to the converter on port 1. The number comes from the Z80's port `$82`, which has it from the V30's port `$C0` (non-maskable interrupt, read at `$84`); on `airduel` it comes from the V30 straight. | [M] |
| I44 | The V30 sees 4 KB of RAM at `$B0000`, the 8751 the same at `$C000`. A write to the last word interrupts the 8751 until it reads it. The 8751 leaves code there that the program calls. | [M] |
| I45 | `dbreedm72` and `dkgensanm72` have no dump of their 8751. What it does is simulated: the shared RAM reads back inverted, as the start test wants, and when the program reads its last bytes a far jump into the program stands at its start. Samples begin in the 32 bytes where the zeros after the one before stop, found in the ROM. The checksums the service mode's ROM test wants are not known, so that test fails, as in MAME. | [M][O] |
| I46 | The converter is 8 bits around `$80`. YM2151 and samples go into the mix at the same level. The analogue filters are not modelled. | [M] |

## Where this board does not do what MAME does
| Id | Fact | Source |
|---|---|---|
| I47 | INC and DEC of a word in memory at an odd address take 24 clocks; MAME counts 16, what NEC gives for an even one. | [D] |
| I48 | A repeated string instruction has its prefix fetched once. MAME charges the prefix again each time its scheduler stops the processor inside one: for the first 25 s of a machine that is every few clocks, so its memory tests take longer. `rtype` starts its title 13 frames later there, `dbreedm72` 2, other games up to 1. Over 1.3 million instructions of `rtype` and 1.2 million of `dbreed` nothing else differed. | [D][O] |
| I49 | Until the program writes the palette (up to frame 160-300) MAME shows colours of its own making; here the picture is black, the RAM's colours at power-on. | [O] |

# 68000 boards with Atlus' 038 and 013 (DoDonPachi, Air Gallet, Hotdog Storm, Thunder Heroes): hardware facts
Crate `cave-68000`. Tags as above. [M] is MAME 0.289 (`mame0289`): `src/mame/atlus/cave.cpp` and `cave.h` (maps, interrupts, sound sides),
`cave_v.cpp` (priorities), `sprite013.cpp` (sprites), `src/devices/video/tmap038.cpp` (tile layers), `src/devices/sound/ymz280b.cpp`. Clocks are the
68000's unless said otherwise.

## Boards and program
| Id | Fact | Source |
|---|---|---|
| V1 | The 68000 runs at 16 MHz. DoDonPachi (Atlus/Cave) and Thunder Heroes (Primetek) have a YMZ280B that the 68000 runs itself; Hotdog Storm (Marble) and Air Gallet (Gazelle) have a Z80 at 4 and 8 MHz with its own chips. Air Gallet's sets differ in the country its EEPROM holds from the factory: the file `agallet_<country>.nv` of each. | [M] |
| V2 | The maps are in `config.rs`. Each chip has pages of 64 KB of its own. Air Gallet's tests write one word past the end of its RAM, palette and sprite RAM, and read it back. | [M] |
| V3 | A frame is 17 376 microseconds, 278 016 clocks (57.55 Hz): 271.5 lines of 64 microseconds. A picture is 240 lines, Thunder Heroes' 224, at the same time in the frame. | [M], [O] |
| V4 | The picture (layers and palette) is as the end of the frame finds them. The vertical blank, with its interrupt, comes 90 microseconds before that on DoDonPachi, 100 on Air Gallet and 2000 on the other two; the 013 draws its list then, for the picture that ends after it. A flag stands for 2000 microseconds from there. A bus cycle that begins after such a moment belongs to what follows, in the middle of an instruction too: Air Gallet switches its third layer on 11 clocks after the end of a frame, and waits for the flag in a loop. | [M], [O] |
| V5 | There is one interrupt, level 1, for the vertical blank and the YMZ280B. It stands until the program takes its cause: a read of the 013's word 2 takes the vertical blank, a read of the YMZ280B's status the sound. Words 0-3 read the causes, a 0 for one that asks (bit 0 the vertical blank); in word 0, bit 2 is 0 while the flag of V4 stands. | [M] |
| V6 | Air Gallet's 68000 is reset a second time, a millisecond after power-on. MAME does this because the program would not start otherwise; the cause on the board is not known. | [M] |

## Tile layers (038)
| Id | Fact | Source |
|---|---|---|
| V7 | A chip has 32 KB: a map of 32 x 32 tiles of 16 x 16 at 0, a table of lines at `$1000`, a map of 64 x 64 tiles of 8 x 8 at `$4000`. DoDonPachi's third chip has 16 KB, the 8 x 8 map, which repeats. | [M] |
| V8 | A tile is two words: priority in bits 14-15, palette in 8-13, code bits 16-17 in 0-1, then the code. A 16 x 16 tile is four 8 x 8 ones, left to right and top to bottom, and has no upper code bits. | [M] |
| V9 | Three registers. Word 0: scroll x (9 bits), bit 15 clear turns the layer left to right, bit 14 scroll by line. Word 1: scroll y, bit 15 clear turns it upside down, bit 14 choice of lines, bit 13 16 x 16 tiles. Word 2: bits 0-1 the layer's priority, bit 4 switches it off. | [M] |
| V10 | The table of lines has two words a line: how far it is scrolled further, and which line of the layer it shows. The chip looks at the entry one line before its own (one after it when turned). | [M] |
| V11 | The layers' offsets against the sprites: 18, 17 and 16 dots for the three chips, 8 less with 8 x 8 tiles, and 18 lines the other way; 2 more of each when turned. The sprites' scroll registers move the layers too. | [M] |
| V12 | Pixels are 4 bits, the high half of a byte first (DoDonPachi 1 and 2, Hotdog Storm, Air Gallet 1 and 2); 8 bits in groups of two pixels (DoDonPachi 3, Thunder Heroes); or 6 bits, the lower four in one ROM and the upper two in the last quarter of the region (Air Gallet 3). Codes repeat at the size of the region. | [M] |
| V13 | Palettes of a layer: 16 colours on Hotdog Storm and Air Gallet, 64 on Air Gallet's third, 256 on the others. They start at colour 0 (Hotdog Storm), at `$400`, `$800` and `$C00` (Air Gallet) or at `$4000`. | [M] |
| V14 | A colour is 15 bits, green at 10-14, red at 5-9, blue at 0-4. | [M] |
| V15 | Pen 0 is see-through. A tile's own priority comes first, then the layer's, then the number of the chip, the later one on top. | [M] |
| V16 | A sprite is over the tiles whose priority is not above its own. | [M] |
| V17 | Where nothing is drawn the picture has the first colour of the last palette the sprites' base gives: black on all four games. | [M] |
| V18 | Bit 0 of Air Gallet's EEPROM port adds `$40000` to the codes of the third layer. Its ROM has 65 536 tiles, so this changes nothing, and it is left out. | [M] |
| V19 | The monitor of DoDonPachi and Air Gallet is turned to the left, Hotdog Storm's to the right, Thunder Heroes' not at all. | [M] |

## Sprites (013)
| Id | Fact | Source |
|---|---|---|
| V20 | The sprite RAM holds four lists of 1024 sprites of eight words; word 4 of the registers (bits 0-1) chooses one. The whole list is drawn into a picture, a later sprite over an earlier one. | [M] |
| V21 | DoDonPachi's entry: look, code, x, y, size. The others': x, y, look, code, zoom x, zoom y, size. Positions have 10 bits with a sign. | [M] |
| V22 | Look: priority 4-5, palette 8-13, flip x 3, flip y 2, code bits 16-17 in 0-1. Size: units of 16 dots, width in the upper byte, height in the lower, 5 bits each. A code is 256 pixels; the pixels of a sprite follow one another line by line. | [M] |
| V23 | Pixels are 4 bits: the high half of a byte first on DoDonPachi, the low one first on the others. | [M] |
| V24 | A zoom of `$100` is the whole size. Which pixels a smaller sprite shows is as MAME has it. FBNeo takes others, which shows on Hotdog Storm; no document decides. | [M], [O] |
| V25 | With bits 12 or 13 of register word 5, positions are in 64ths of a dot. | [M] |
| V26 | Bit 15 of register words 0 and 1 turns the picture left to right and upside down. | [M] |
| V27 | The chip has time for 448 x 272 x 2 pixels a frame (512 in a line with a picture wider than 360). An entry takes 32 and a sprite its size. Where that is used up it stops. | [M] |
| V28 | Palettes of a sprite have 256 colours on DoDonPachi and Thunder Heroes, 16 on the others. | [M] |

## Cabinet
| Id | Fact | Source |
|---|---|---|
| V30 | Two input ports, pressed is 0. DoDonPachi, Air Gallet and Hotdog Storm: a player each, bits 0-3 the stick, 4-6 the buttons, 7 start, 8 the coin; bit 9 the test switch on the first and the service button on the second. | [M] |
| V31 | Thunder Heroes: both players on the first port (four buttons each), coins, test, service and start on the second, 16 DIP switches on a third. | [M] |
| V32 | The EEPROM is a 93C46 of 64 words. Its port has select, clock and data in bits 9-11; its output is bit 11 of the second input port. | [M] |
| V33 | Bits 12 and 13 of that port count the coins; 14 and 15 open the two coin slots on DoDonPachi and Air Gallet: a slot whose bit is 0 takes no coin. | [M] |
| V34 | Thunder Heroes' switches: 0 flip, 1 demo sounds, 2 language, 3-5 coinage, 6 free play (on is 0), 7 continue, 8-9 lives, 10 bonus life, 11-12 damage, 14-15 difficulty. What 13 does is not known. | [M] |
| V35 | DoDonPachi, Air Gallet and Hotdog Storm have no switches: their settings are made in the test menu and kept in the EEPROM. | [O] |
| V36 | A command to the Z80 is 16 bits wide and raises its NMI. MAME holds the 68000 for 50 microseconds after it, to let the Z80 answer; this is followed, as the programs' timing depends on it. | [M] |
| V37 | Air Gallet's Z80 answers through a queue that the 68000 reads, `$FF` when it is empty. | [M] |
| V38 | The watchdogs are not modelled. | |

## Sound
| Id | Fact | Source |
|---|---|---|
| V40 | YMZ280B: eight voices. An address port and a data port; registers `$00-$1F` by fours (pitch, pitch bit 8 with loop, format and key, level, pan), `$20-$7F` the start, loop start, loop end and end in three bytes, for each voice. | [M] |
| V41 | The chip makes 88 200 steps a second from 16.9344 MHz (192 clocks a step). A voice moves by (pitch + 1)/512 of a sample a step, 8 bits of pitch for ADPCM and 9 for the others, with a straight line between samples. Thunder Heroes' chip runs at 16 MHz. | [M] |
| V42 | Formats: 4-bit ADPCM with the high half first, 8-bit, 16-bit with the low byte first. The ADPCM step starts at 127, stays within 127 and 24 576, and is multiplied by 230, 230, 230, 230, 307, 409, 512 or 614 in 256ths. | [M] |
| V43 | A loop takes the decoder back to the state it had at the loop's start. It runs while the key is down. | [M] |
| V44 | Past its end a voice dies away by 15/16 a sample. | [M] |
| V45 | Pan 0-7: full to the left and (pan - 1)/7 to the right; 8-15 the other way round. 8 is the middle. | [M] |
| V46 | `$FE` chooses the voices that interrupt at their end, `$FF` bit 4 switches the interrupt on, bit 7 the voices. Reading the status tells which voices ended and forgets them. | [M] |
| V47 | The interrupt comes when the last sample is played. MAME finds the end only when it next makes sound (each 320 000 clocks and at each access), up to two samples ahead. DoDonPachi's and Thunder Heroes' programs take a little time for each interrupt, so a counter that steps in idle time differs, and with it scenes after a sound ended. With MAME's schedule put into a copy of this crate the same runs are equal in every frame, or differ only from a sample that ended 182 clocks after such a moment. The chip's own behaviour is kept. | [M], [O] |
| V48 | The 68000 can read the sample ROM through registers `$84-$86` and the data port, a byte behind. | [M] |
| V50 | Hotdog Storm's Z80: 32 KB of ROM, a bank of 16 KB at `$8000` (port 0), RAM from `$E000`; a YM2203 at 4 MHz on ports `$50/$51`, whose timers interrupt, and an M6295 at 2 MHz with pin 7 high on `$60`. The divider by 16 before timer B runs always, so the first period after a start is up to 15 samples short (MAME's `ymfm_fm.ipp`). The YM2151 does the same: in MAME the timer B interrupts of `1941`, `willow`, `strider`, `hharry`, `ltswords` and `imgfight` come where the divider says, not where the timer was started (logged 2027-01-01). The command interrupt lets the timer's in again: when it falls into the first instructions of the music routine, that runs twice and the tune moves on a step. Where this happens depends on microseconds. | [M] |
| V51 | Air Gallet's: RAM from `$C000`, a YM2151 at 4 MHz on `$50/$51`, two M6295 at 2.112 MHz with pin 7 high on `$60` and `$80`. | [M] |
| V52 | Port `$30` reads the command's low byte and `$40` its high one, `$10` writes an answer, `$20` tells whether both ways are free (MAME always says so). | [M] |
| V53 | An M6295 sees two banks of 128 KB, chosen by the two halves of port `$70` (`$C0` for the second chip). | [M] |
| V58 | In the mix the YMZ280B and the M6295 come at full level, the YM2203's FM at 0.8 and its SSG channels at 0.2 each, the YM2151 at 0.3. Before that a YMZ280B voice at its loudest is half of full scale on each side, and so is an SSG channel; the SSG's was found by fitting the three sources to MAME's sound. These are MAME's choice; the analogue side is not modelled. | [M] |
