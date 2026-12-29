# The Spectrum's picture as the beam draws it (issue 300, 2026-12-28)

`zx_spectrum::raster`. What a program changes while a frame is shown (border, ULAplus palette, screen memory, the 128K's screen
bank, the Timex mode) shows from that point of the frame on. Drawing is lazy: the bus draws up to the beam just before such a
change, so a frame nothing changed in costs nothing and is decoded from memory as before.

Tags: `[O]` observed in Fuse (its libretro core, a black box), `[H]` a secondary document, `[?]` a decision.

- **R1 [H]** The frame starts at the interrupt; the first screen byte is fetched in the first contended T-state (14335 on the 48K,
  14361 on the 128K family), a line is 224 or 228 T, and two cells are fetched in every 8 T (the floating bus facts).
- **R2 [O]** A cell's bytes are taken 4 and 6 T into its 8 T group. An attribute rewritten eight times a line for 40 lines
  gives Fuse's picture in every probe.
- **R3 [O]** The border has the resolution of a cell (4 T) and shows a new colour in the first cell taken 8 T after the picture's own
  timing. `scenarios/raster`'s stripes at six delays start at Fuse's pixel on every line compared.
- **R4** The frame's length is exact on average: the interrupt is noticed at the end of an instruction, and the T-states it came
  late by count for the next frame (`ZxSpectrum::take_frame_end`, the host's frames end there). Before, each frame was up to an
  instruction long and the frame position left out the CPU's internal cycles, so a colour change drifted along the line.

## Timex modes (`timex_video`)

Source: `[H]` the Timex video reference (port `0xFF`: bits 0-2 mode, 3-5 hi-res colour, 6 interrupt off) and the ULAplus 1.1
specification (register `0xBF3B`, group 01: the sub-group mirrors port `0xFF`).

- **T1 [O]** Second screen, 8x1 colour cells (attributes at `0x6000` in the bitmap's order) and 512 x 192 with three colour pairs: every
  pixel equal to Fuse's TC2048. A frame with 512-pixel cells in it is 640 x 512 with the border.
- **T2 [O]** The mode changed twice in a line: equal except the last column of those lines, where the write
  lands within a few T of the fetch (1148 of 286 720 half-pixels). Left as it is.
- **T3 [H]** With the palette on, hi-res uses the entries of its attribute byte (BRIGHT, table 1). Not compared: Fuse has no ULAplus.
- **T4 [?]** The modes that show RAM bank 7 do so on the 128K family only.

Probes: `scenarios/raster/make_raster.py` writes them, `compare_raster.py` prints where each colour starts in two pictures.
