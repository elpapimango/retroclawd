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
| A22 | Entries looked at on line `y`: 0-15, then 16-23 if bit 7 of `y - 1` is 0, else 24-31. The earlier entry wins a pixel. | [M] |
| A23 | Flip screen turns the whole picture 180 degrees. | [O] (pictures equal MAME's with the switch on) |

## Colour
| Id | Fact | Source |
|---|---|---|
| A24 | 256 colours from three 4-bit PROMs `sb-5` (red), `sb-6` (green), `sb-7` (blue); bits 0-3 weigh `0x0E, 0x1F, 0x43, 0x8F`. | [M] |
| A25 | Lookup PROMs give the colour number: text `0x80 \| sb-0[colour * 4 + pixel]`; background `(bank << 4) \| sb-4[colour * 8 + pixel]`; sprites `0x40 \| sb-8[colour * 16 + pixel]`. | [M] |
