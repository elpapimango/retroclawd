# Commodore PET: hardware facts

Tags: `[H]` published documentation (the 6520, 6522 and 6545 data sheets, Commodore's PET schematics and memory maps), `[R]` read from the machine's own ROM,
`[O]` observed in VICE 3.10's `xpet` run as a black box, `[H?]` not settled.

| Fact | What | Source |
|---|---|---|
| PM1 | RAM from 0, video RAM at `$8000` (1 KB, 2 KB on the 8032), ROM from `$B000` (`$C000` on the first two), PIA 1 at `$E810`, PIA 2 at `$E820`, VIA at `$E840`, CRTC at `$E880`. | [H] |
| PM2 | An address with nothing behind it reads the last byte on the bus: the high byte of the address. | [H]; BASIC's memory test needs it |
| PK1 | The keyboard is 10 rows of 8: PIA 1 port A bits 0-3 pick the row, port B reads it low. | [H] |
| PK2 | The editor ROM scans row 9 to row 0 and its key table runs the same way: the matrices in the code are those tables. | [R]; every character typed |
| PI1 | IEEE-488: data out on PIA 2 port B, in on port A; `NDAC` and `DAV` out on its CA2 and CB2, `ATN` and `NRFD` out on the VIA's port B, `EOI` on PIA 1 CA2. Low is true. | [H] |
| PI2 | A byte: the talker waits for `NRFD` high, pulls `DAV`, the listener lets `NDAC` go, the talker lets `DAV` go, the listener pulls `NDAC` again. | [H] |
| PI3 | While `ATN` is low the bytes are commands: `$20` listen, `$40` talk, `$60` secondary address, `$E0`/`$F0` close and open, `$3F`/`$5F` end. | [H] |
| PI4 | `EOI` with the last byte. A device with nothing to say stays silent and the KERNAL's own timer ends the wait. | [H] |
| PV1 | The first models: 64 clocks a line, 260 lines (16640 clocks, 60.1 Hz), 25 rows of 8 lines. | [H]; same pictures [O] |
| PV2 | From the 4032 on a 6545 makes the timing from what the editor ROM writes; before that it counts as the first models do. | [H] [R] |
| PV3 | The 80-column machine fetches two characters a clock. | [H] |
| PV4 | Bit 12 of the CRTC's start address, clear, shows the whole screen reversed. | [H] |
| PV5 | On the first PET the line that is `EOI` also blanks the screen. | [H] |
| PV6 | Lines of a character row beyond the eighth are dark, under a reversed character too. | [O] |
| PS1 | Sound is the VIA's shift register going round on `CB2`, a bit every two underflows of timer 2: with 100 and the pattern 15 it is 613 Hz. | [H]; 613.0 Hz [O] |
| PT1 | The tape's signal is PIA 1 CA1, the motor its CB2, the sense switch port A bit 4. | [H] |
| PT2 | The tape moves while the motor is on and the program listens (the CA1 interrupt is on). The key of the recorder always counts as down. | our choice: nobody presses it |
| PB1 | BASIC's pointers: start of variables at `$7C` (BASIC 1) or `$2A`; a program begins at `$0401`. | [R] |

## Checked against VICE

- All 256 characters of both sets on the 2001, 3032, 4032 and 8032: no pixel differs, but for the 2001's count of free memory (VICE's has 8 KB, ours 32).
- The same sound program: same pitch, same overtones.

## Open

- The 2001 cannot load from the disk drive: the IEEE-488 routines of BASIC 1 are faulty, and VICE patches the ROM to make them work. We leave the ROM alone.
- No recording to tape, no second drive, no printer, no expansion ROM sockets, no 8096.
