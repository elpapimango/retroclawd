# ColecoVision: hardware facts

Tags: `[H]` published documentation (the ColecoVision FAQ and technical notes, the TMS9918A data manual), `[O]` observed in a reference
emulator run as a black box, `[H?]` not settled. The TMS9918A's own facts (T1-T9) are in `machines/sega/docs/sms-facts.md`.

| Fact | What | Source |
|---|---|---|
| CV1 | Memory: BIOS `$0000-$1FFF`, nothing `$2000-$5FFF`, 1 KB of RAM repeating through `$6000-$7FFF`, cartridge `$8000-$FFFF`. | [H] |
| CV2 | The Z80 runs at 3.579545 MHz (the colour clock) with one wait clock in every opcode fetch. | [H] |
| CV3 | The VDP's interrupt line goes to the Z80's NMI pin: one NMI at each rise, none again until the status register has been read. | [H] |
| CV4 | Ports, decoded by A7-A5: `$80` write selects the keypads, `$C0` the sticks; `$A0` the VDP (A0 = 1: control); `$E0` write the SN76489, read a controller (A1 = 0: the first, 1: the second). | [H] |
| CV5 | A controller's lines are high at rest. Stick: bits 0-3 up, right, down, left, bit 6 the left button. Keypad: bits 0-3 a code (`0`-`9`, `*`, `#`: `A D 7 C 2 3 E 5 1 B 9 6`), bit 6 the right button. | [H] |
| CV6 | A MegaCart has 16 KB banks: the last one at `$8000-$BFFF`; a read of `$FFC0-$FFFF` puts the bank of its low address bits at `$C000`. | [H] |
| CV7 | The SN76489 holds the CPU for about 32 clocks at a write (its READY line on WAIT). | [H] |
| CV8 | The reset button resets the CPU; RAM, video and sound chip keep their contents. | [H?] |
| CV9 | The sound chip is Texas Instruments' SN76489A: a noise register of 15 bits, white noise from its bits 0 and 1; a tone period of 0 counts 1024. | [H] |
