# The ZX80's and ZX81's picture (2026-12-28, issue 301)

Code: `crates/machines/zx81/src/beam.rs`. The CPU "runs" the display file at `0xC000` and above; the video circuit takes each byte it fetches there and
sends eight dots to the television. The option `display = beam` (the default) draws that; `memory` decodes the display file at the end of the frame, as
before 2026-12-28.

Tags: `[H]` Martin Korth's ZX documentation (https://problemkaputt.de/zxdocs.htm), `[R]` the ROMs, `[O]` measured here, `[?]` a decision.

- **D1 [H]** A fetch with A15 high and bit 6 of the byte clear gives the CPU a `NOP` and shows a character; bit 7 inverts it. With bit 6 set the byte
  is executed and the screen stays white.
- **D2 [H]** 207 T-states a line, two dots a T-state.
- **D3 [H]** With I below `0x40` the pattern is at `(I & 0xFE) * 256 + character * 8 + row`; the row counter goes up at each line's end and is held at 0
  during the vertical sync.
- **D4 [H]** With I from `0x40` to `0x7F` the pattern comes from RAM at the address I and R form ("true hi-res"). Many RAM packs could not do this;
  here every RAM can `[?]`.
- **D5 [H]** An accepted maskable interrupt starts a new line and resets the line counter; it is asserted while bit 6 of R is 0.
- **D6 [H]** The NMI comes at the start of the 15-16 T-states of line sync, and the CPU waits for the end of it. So the routine after a `HALT` is in
  step with the line to the cycle, and a program in SLOW loses the time.
- **D7 [H]** A keyboard read (`IN` with A0 low) starts the vertical sync, on a ZX81 only with the NMIs off; any `OUT` ends it. The sync is shown black, so
  `LOAD` and `SAVE` give their stripes.
- **D8 [?]** Only a sync of three lines or more moves the picture to the top (the ROM's takes 1235 T-states, a tape pulse about 490). Without one the
  picture starts over after 340 lines.
- **D9 [O]** The ROM's first character is at dot 142 of a line, and at line 61 (50 Hz) or 37 (60 Hz) from the start of the sync; on the ZX80 one line lower.
  The window of 256 x 192 plus the border is fixed there, so a program that centres its picture elsewhere is seen elsewhere.
- **D10 [O]** The ZX81's ROM makes 310 lines a frame at 50 Hz. The host still paces by 312 (`zx81-timing-gap.md`).

Checks: with the standard display, the beam's picture is the decoder's bit for bit on both machines at 50 and 60 Hz (a unit test, with `RC_ROMS`), and
`scenarios/zx81/make_hires.py` makes a program with a 256 x 192 bitmap whose every line takes 207 T-states. It shows
the whole bitmap here. No reference confirmed that picture: ZEsarUX 13.0 with `--wrx` runs the program but repeats the first byte across each line, and
the EightyOne libretro core stayed at the cursor.

## ZX80 (`sinclair-zx80`)

- **Z1 [H]** The same video circuit without the NMI generator: the picture is there only while the ROM waits for a key, and goes blank as a program
  computes. 4K ROM, repeated; characters at `0x0E00`.
- **Z2 [R]** Tape: the ZX81's pulses, no name, memory from `0x4000` up to `E_LINE` (`0x400A`). `LOAD` reads from `0x0206`, stores from `0x0220` and goes on
  at `0x0203`; `SAVE` begins at `0x01B6`.
- **Z3 [R]** An `.o` or `.80` file given as a snapshot is placed at `0x4000` with the registers as the ROM's start-up leaves them.
- **Z4 [H]** The keyboard is the ZX81's with `"` on Shift+Y and `*` on Shift+P.
