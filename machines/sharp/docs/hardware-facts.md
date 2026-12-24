# X68000 hardware facts

Every number the code relies on, by the id its comments cite. Labels: **[D]** the maker's data sheet or manual of the part; **[O]** observed: in a
reference emulator run as a black box, in what Sharp's own ROM does on the emulated machine, or on disks; **[H?]** the public documentation of the
machine as recalled when this was written, no page at hand. A row with [H?] and [O] was recalled first and then seen to be right.

Two emulators were run: MAME 0.289 and PX68k (libretro). Where they disagree the row says so. The probe programs are in `scenarios/`.

## Memory map and reset

| id | fact | label | source |
|---|---|---|---|
| M1 | `$000000-$BFFFFF` main memory, 1 to 12 MiB; above the fitted size a bus error. During a reset the vectors come from the ROM at `$FF0000` | [H?][O] | the four IPL ROMs size and use it |
| M2 | `$C00000-$DFFFFF` graphics memory, `$E00000-$E7FFFF` text memory (four planes of 128 KiB) | [H?][O] | `layers.s` draws the same in both references |
| M3 | Chips from `$E80000`, 8 KiB each: CRTC, video controller and palettes (`$E82000`), DMAC, supervisor area (`$E86000`), MFP, RTC, printer, system port (`$E8E000`), OPM (`$E90000`), ADPCM, floppy controller, SCC, PPI, I/O controller (`$E9C000`) | [H?][O] | the ROM and the games run |
| M4 | An eight-bit chip answers on odd addresses; the even byte beside it reads `$FF` | [H?] | |
| M5 | `$EB0000-$EBFFFF` sprites and backgrounds; `$ED0000-$ED3FFF` battery-backed memory | [H?][O] | `sprites.s` |
| M6 | `$E8E00B` says the model and clock: `$FF` X68000 at 10 MHz, `$FE` at 16 MHz, `$DC` X68030 at 25 MHz | [H?][O] | ROM 1.3 shows "MC68030 (25.0MHz)" |
| M7 | `$F00000-$FBFFFF` character generator, `$FE0000-$FFFFFF` IPL and IOCS ROM | [H?][O] | sizes of the ROM files, the text on the screen |
| M8 | The battery-backed memory takes writes only after `$31` is written to `$E8E00D` | [H?][O] | the ROM's own settings are kept |
| M9 | An access nobody answers is a bus error, as is one to a supervisor area from user mode | [H?][O] | ROM 1.1 to 1.3 look for hardware that way |
| R3 | The battery-backed memory starts with the signature `82 77 36 38 30 30 30 57`; the fitted memory size is the long at `$ED0008` | [H?][O] | what the ROM writes to an empty one |
| R4 | ROM 1.1 to 1.3 set a bus error handler, read the SCSI ROM's entry at `$FC0000` and go to the next drive when it fires. A floppy's first sector is loaded to `$2000` and started when it begins with `BRA.S` (`$60`) | [O] | the ROMs' behaviour here; `boot_disk.py` |

## Processor, time

| id | fact | label | source |
|---|---|---|---|
| C2 | The X68030's processor is the 68EC030: 25 MHz, 24 address lines decoded, no memory management. It runs `PMOVE`, `PFLUSHA` and `PTEST` without a trap, and translates nothing | [D][O] | MC68EC030 User's Manual, recalled; ROM 1.3 runs `PFLUSHA` with no handler set |
| T1 | A 68000 access waits 1 clock at video memory and 2 at the chips | [H?] | chosen: Human68k then reports a processor power of 101 % |
| T2 | The 68030's instruction times are the cache-case ones of the MC68030 User's Manual, section 11; a longword costs 4 clocks in main memory, 8 in video memory, 12 at the chips and 12 in ROM (two words of 6) | [D] recalled; the memory prices [H?] | ROM 1.3 counts `DBF` loops and shows 25.0 MHz only when a taken one costs 6 clocks |

## Picture

| id | fact | label | source |
|---|---|---|---|
| V1 | CRTC registers R0 to R23 from `$E80000`; R0-R3 count characters of 8 dots, R4-R7 lines, R9 is the raster interrupt's line, R10-R11 scroll the text, R12-R19 the four graphic pages | [H?][O] | the ROM's modes, `layers.s` |
| V2 | Crystals 69.55199 MHz (31 kHz) and 38.86363 MHz (15 kHz). In 31 kHz modes a dot is the crystal divided by 6, 3 or 2 for 256, 512 and 768 dots (HRL: 8 and 4), in 15 kHz modes by 8, 4 or 2. The standard frame, 1104 dots by 568 lines, is 31.500 kHz and 55.46 Hz | [H?] | MAME runs it at 55.86 Hz; 55.46 is the documented figure |
| V3 | The display starts 5 characters after R2 and ends 5 after R3; it starts one line after R6 and ends one after R7 | [H?][O] | the pictures' sizes and positions agree with both references |
| V4 | Only R20 and R21 read back; the others read 0 | [H?] | |
| V5 | Graphics memory is 256 K words. By R20 bits 8-11 its 2 MiB window shows four pages of 4 bits, two of 8, one of 16, or one page of 1024 x 1024 dots with 4 bits | [H?][O] | `layers.s` |
| V6 | R21 bit 9 protects the text bits set in R23; bit 8 sends a write to all planes named in bits 4-7 | [H?][O] | the ROM's text output |
| V7 | Raster copy: in each horizontal retrace while the operation port's bit 3 is set, four lines of the text planes named in R21 bits 0-3 go from block R22 high to block R22 low | [H?][O] | the ROM's scrolling |
| V8 | In 65536 colours the dot's high byte picks its half of the colour from the palette's odd words, the low byte from the even ones; bit 0 of the byte picks the byte of the word | [H?][O] | PX68k shows the same picture; MAME another (all blue), so it stands two to one |
| V9 | `$E82500`: bits 12-13 sprites, 10-11 text, 8-9 graphics, 0 the front; bits 0-7 name the graphic page in each of the four places | [H?][O] | four scenes of `layers.s`, both references |
| V10 | A colour is `GGGGG RRRRR BBBBB I`; I is the lowest bit of all three. The contrast (0-15) at `$E8E001` scales it | [H?][O] | `layers.s` |
| V11 | `$E82600` bit 12: special priority or translucency in an area. Bit 10 set: the area is the front page's dots with the lowest bit of the colour code set, and that bit is then not part of the code: code 1 is clear. Bit 10 clear: the lowest bit of the palette's colour | [O] | by the code: both references. By the colour: see `x68000-gaps.md` |
| V12 | Bit 11 set makes the area translucent: bit 9 with the next graphic page, bit 8 with text and sprites; the mean of each colour part | [H?] | the references disagree: `x68000-gaps.md` |

## Sprites and backgrounds

| id | fact | label | source |
|---|---|---|---|
| S1 | 128 sprites of four words from `$EB0000`: X, Y (both plus 16), flips, palette and pattern, priority; at most 32 on a line, the lowest numbers first | [H?][O] | `layers.s`, 32 on the screen |
| S2 | Registers from `$EB0800`: the scroll of two backgrounds, control, and four that place the picture against the CRTC's | [H?][O] | games |
| S3 | Patterns from `$EB8000`: 16 x 16 dots in 128 bytes, the left half first; the two maps at `$EBC000` and `$EBE000` lie over the upper patterns | [H?][O] | `sprites.s` |
| S4 | In 512-dot modes there is one background, of 16 x 16 blocks; in 256-dot modes two, of 8 x 8 | [H?][O] | games |
| S5 | No sprites in the 768-dot modes | [H?] | |
| S6 | Overlapping sprites: the lower number is in front whatever the priorities say, and only then is the winner's priority compared with the backgrounds. A sprite behind a background hides the sprites after it | [O] | `sprites.s`: the same in both references for all 16 pairs of priorities |

## Interrupts, DMA, disks

| id | fact | label | source |
|---|---|---|---|
| I2 | The MFP's inputs: 2 the power switch, 3 the OPM, 4 the display period (also timer A's count), 6 the raster line, 7 the horizontal sync | [H?][O] | the ROM and the games wait on them |
| I3 | `$E9C001`: bit 7 floppy controller, 6 drive, 5 printer, 4 hard disk; bits 0-3 enable them. Level 1; the vector base is `$E9C003` | [H?][O] | disk changes and loads |
| D1 | DMA channel 0 floppy, 1 hard disk, 2 expansion, 3 ADPCM | [H?][O] | loads and voices |
| F1 | 2HD: 77 cylinders, 2 heads, 8 sectors of 1024 bytes at 500 kbit/s, 360 turns a minute | [D][O] | the disks |
| F4 | A program can eject a disk (`$E94005`) | [H?] | |

## Sound

| id | fact | label | source |
|---|---|---|---|
| A1 | The ADPCM chip runs at 8 or 4 MHz (the OPM's output CT1), divided by 1024, 768 or 512 (PPI port C bits 2-3); bits 0-1 of port C silence a side | [H?][O] | games' voices are at the reference's pitch |
| A2 | The OPM runs at 4 MHz: key code `$4A` is 440 Hz x 4 / 3.579545 = 491.68 Hz | [D][O] | `tone.s`: 491.56 Hz here, 491.64 Hz in MAME |
| A3 | The levels of the two chips in the mix are chosen so that games are as loud as in MAME | [O] | Galaga '88 1.000, Fantasy Zone 1.038 of its level |

## Keyboard, mouse, joysticks

| id | fact | label | source |
|---|---|---|---|
| K1 | The keyboard talks to the MFP's serial port at 2400 baud, clocked by timer B; a key sends its code, with bit 7 when it is let go | [H?][O] | the ROM reads it |
| K2 | `$E8E007` bit 3 lets it send | [H?][O] | the ROM sets it |
| K3 | Commands to it set the repeat's delay (200 ms + n x 100) and period (30 ms + n x n x 5) and the seven lamps | [H?] | |
| K4 | The shifted characters are those of the Japanese layout: Shift+2 is `"`, Shift+0 nothing | [H?][O] | `keys.s` prints them |
| K5 | The mouse sends three bytes (buttons and overflows, X, Y) at 4800 baud each time the SCC's channel B lets RTS fall | [H?][O] | `mouse.s` |
| K6 | The joystick ports are the PPI's ports A and B, low when pressed: bits 0-3 up, down, left, right, 5 and 6 the buttons; port C bits 4 and 5 cut them off | [H?][O] | `keys.s` |
