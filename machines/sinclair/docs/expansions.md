# Devices on the Spectrum's expansion connector

The bus hook is `zx_spectrum::expansion::Expansion`: a device sees every memory access, may put its own memory over the ROM, answers on
ports, makes sound, pulls the NMI line and takes media. Disk and tape interfaces have their facts in `disk-interface-facts.md`.

Tags: `[M]` measured on the real device by the page's author, `[H]` a secondary description, `[O]` observed in Fuse (a black
box), `[?]` a decision.

## Currah uSpeech (issue 105, 2026-12-28)

Options `uspeech`, `rom_uspeech` (2 KB), `rom_sp0256` (2 KB). Source of P1-P7: https://maziac.github.io/currah_uspeech_tests/.

- **P1 [M]** Any access to address `0x0038` (fetch, read, write, `IN`, `OUT`) switches the device's ROM on or off.
- **P2 [M]** While it is on, its 2 KB ROM repeats over `0x0000-0x3FFF`; the Spectrum ROM is not visible anywhere.
- **P3 [M]** `0x1000-0x1FFF`: a write starts an allophone (low 6 bits); bit 0 of a read is "busy".
- **P4 [M]** `IN` and `OUT` at these addresses do the same as memory accesses. Bits 1-7 of the busy byte mean nothing known (`[?]` 0 here).
- **P5 [M]** `0x3000-0x3FFF`: a write to an even address selects the normal pitch, to an odd one the high pitch. A read does nothing.
- **P6 [M]** The oscillator is about 3.05 MHz; the high pitch is 7% higher. The real one glides to a new pitch in 0.05 to 0.5 s; here it
  changes at once `[?]`.
- **P7 [M]** After an allophone its last sound goes on until the next one is written.
- **P8 [H]** The speech chip (`shared/crates/chips/sp0256`) follows the SP0256 description in Martin Korth's ZX documentation. All 64
  allophones of the AL2 ROM last exactly as long as its table says (`RC_SP0256_AL2=... cargo test -p sp0256`). The noise
  source's algorithm is unknown `[?]`: a 15-bit shift register.
- **P9 [O]** `LET s$="he(ll)oo"` on the real ROMs, here and in Fuse: the loudness has the same course in 50 ms steps, and in the voiced
  parts nine frequency bands up to 5 kHz agree within about 2 dB (the short "h" and "l" within 6).

## AY boxes for the 48K (`ay_box`)

- **Y1 [H]** `melodik`: an AY-3-8910 at the 128K's ports `0xFFFD` and `0xBFFD`. `fuller`: the Fuller Audio Box, `0x3F` selects a register and
  reads it, `0x5F` writes it; its joystick (`0x7F`) is `joystick = fuller`. Source: the World of Spectrum port table.
- **Y2 [?]** Both chips run at half the CPU clock, like the 128K's. `ay_stereo` applies to them.

## ZX Printer (`zx_printer FILE.png`)

- **Z1 [H]** Port `0xFB`. Write: bit 7 the stylus is on, bit 2 stops the motor, bit 1 slows it. Read: bit 0 the next dot is due, bit 6 low
  a printer is there, bit 7 the start of a line; a write clears both pulses.
- **Z2 [H]** 256 dots a line. Sources: Martin Korth's ZX documentation, the World of Spectrum port table.
- **Z3 [?]** Only the exact low byte `0xFB` answers.
- **Z4 [?]** A dot takes 250 T-states, twice that at the slow speed; the belt needs another half line to come round. The paper is written as
  a PNG when the machine ends, and an existing file is refused without `overwrite_outputs`.
- `LPRINT`, `COPY` and `LLIST` from the 48K ROM print what the screen shows.
