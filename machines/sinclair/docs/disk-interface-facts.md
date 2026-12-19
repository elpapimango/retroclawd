# Disk and storage interfaces: hardware facts (2026-12-18)

Facts for issue #102 (Interface 1 and Microdrive, the +3e 8-bit IDE interface, ZXMMC). Every row has a source. Tags:
`[D]` a manufacturer's or designer's own document (manual, schematic, register spec), `[H]` a secondary description,
`[H?]` recalled or unconfirmed, not to be used in code until a source is found. No emulator source was read.

## +3e 8-bit IDE interface

Source: the interface schematic on the +3e site, `https://worldofspectrum.org/zxplus3e/images/schematic.gif` (page
`https://worldofspectrum.org/zxplus3e/interface.html`, which says the design is Pera Putnik's simple 8-bit interface "with
some slight addressing modifications"). The wiring below is read from the picture (a 74LS10 and the Z80 socket pinout).

| # | Fact | Tag |
|---|---|---|
| I1 | The IDE data lines are the Z80's D0-D7 only: the interface is 8 bit. IDEDOS on such an interface returns IDENTIFY data as the low byte of each word (`https://worldofspectrum.org/zxplus3e/idedos.html`, IDE_IDENTIFY). | D |
| I2 | IDE register select A0, A1, A2 are the Z80's A8, A12, A13. | D (schematic) |
| I3 | IDE `/IOR` is the Z80 `/RD`, IDE `/IOW` is the Z80 `/WR`. | D (schematic) |
| I4 | IDE `CS1` is tied to +5 V (never selected: the control block registers are not reachable). | D (schematic) |
| I5 | IDE `CS0` (active low) is the output of a 3-input NAND of (NOT A4, NOT /IORQ, /M1): the drive's command block is selected when `/IORQ` is low, `/M1` is high (so not an interrupt acknowledge) and A4 is low. No other address line takes part: every port with A4 = 0 selects the drive, and the register is chosen by A8, A12, A13. | D (schematic; wiring of pins 1-13 traced from the picture, a 74LS10) |
| I6 | The interface resets the drive from the Spectrum's `/RESET` through a BC327 and a 100 K resistor. | D (schematic) |

Open: the exact port numbers IDEDOS uses (any with A4 = 0 works by I5), the ATA command subset IDEDOS issues (to be read from the
ROM's behaviour at run time), CF card 8-bit mode (SET FEATURES 01h, `[H?]`: ATA-3, `https://www.pjrc.com/docs/specs/disk/ata3r6_6.html`
is the register and command reference to check it against), timing (the ROM polls status, so none is needed first).

## ZXMMC (SD/MMC over SPI)

Source: the designer's pages, `http://www.probosci.de/zxbada/zxmmc/` and `.../cpld.html` (register spec of the CPLD).

| # | Fact | Tag |
|---|---|---|
| M1 | Address decode is A7-A0 only ("fully decoded"); ports `$1F` and `$3F` must be free on the host. | D |
| M2 | `$1F` write: card chip select, D0 = card 0, D1 = card 1, both active low; both cards cannot be enabled at once. | D |
| M3 | `$3F` read and write: the 8-bit SPI transmit/receive register. One byte is one IN or OUT. | D |
| M4 | Basic version only has M2 and M3. The full version adds Kempston input on `$1F` read, RS-232 on `$5F`/`$7F`, and an NMI enable (D3 of the `$1F` write); not needed for the +3e. | D |
| M5 | Timing: a byte transfer takes 16 T-states (an older firmware 17); OTIR and INIR are 21 T-states each. | D |

Open: the MMC/SD SPI command set is the card's standard protocol (the SD Simplified Specification covers it; to cite when implemented).
Whether a read of `$3F` returns the byte shifted in by the previous write (full duplex, as SPI does) or by a fresh exchange: the
register spec says "SPI TX/RX register"; confirm with the ROM's use.

## Interface 1, Microdrive, RS232 and network

Source: *ZX Interface 1 and Interface 2 service manual*, Thorn EMI Datatech for Sinclair Research, October 1985
(`https://k1.spdns.de/Vintage/Sinclair/82/Peripherals/Interface%201%20and%20Microdrives%20(Sinclair)/ZX%20Interface%20I%20and%20Interface%20II%20Service%20Manual.pdf`).
The PDF has a text layer; page numbers are the manual's own.

| # | Fact | Tag |
|---|---|---|
| F1 | The gate array IC1 (8.0 MHz oscillator) controls the microdrives, the RS232 link and the network; the ROM IC2 is 8 KB (p. 1.1-1.2). | D |
| F2 | ROM paging: when the Spectrum ROM jumps to address 8 (its error restart) the address decoder IC3 sets a latch that enables the Interface 1 ROM and disables the Spectrum ROM (p. 1.2, 1.2.1-1.2.2). The manual does not say what pages it out again. | D |
| F3 | An Interface 1 can disable the Interface 1 ROM and the Spectrum ROM when another device (Interface 2 cartridge) asserts ROMCS2 on its expansion connector (p. 1.2, 1.3.1). | D |
| F4 | Ports (p. 1.3, 1.4.6): `$EF` (239) read = status: BUSY, DTR, GAP, SYNC, WRITE PROTECT (bits 4 to 0 by the table's columns); `$EF` write = control: WAIT (bit 5), CTS, ERASE, R/W, COMMS CLK, COMMS DATA (bits 4 to 0). `$E7` (231) = microdrive data (reading it without the drive running crashes the machine, per the manual). `$F7` (247) read = bit 7 TXDATA (the RS232 data input), bit 0 NET input; write bit 0 = net output / RxDATA. The manual's table is a scan and the bit columns are read from its position on the page. | D (read from table) |
| F5 | Microdrive: eight drives on one ribbon cable, only one in use at a time; selection by a shift register in the drives: COMMS DATA is shifted in with COMMS CLK (p. 1.5-1.6, 2.4-2.5). | D |
| F6 | Microdrive data is two tracks, one byte per track alternately, software sees one double-length track; recording is FM (a transition at the start of every bit cell, a one has another in the middle); write erases first by a head displaced from the write head, the erase is timed by IC1 (p. 1.6-1.7, 2.3, 2.9, 2.13). | D |
| F7 | Write protect (WR PROT, bit 0 of the `$EF` status read): normally low; a selected drive pulls it high when its write-protect microswitch is closed (a cartridge with its tab in place). Low means no cartridge or a broken-off tab: the cartridge cannot be written (p. 1.6, 2.7). | D |
| F8 | RS232 and network share IC1's output pin: COMMS OUT high selects RS232, low selects the network (1.5.1). RS232 lines: Rx DATA, Tx DATA, CTS, DTR. The network is a single wired-OR line (common emitter), up to 64 stations (1.6, intro). | D |

Open (nothing found yet for these; they must not be guessed):
- The port decode mask. The manual lists the three addresses only (`$E7`, `$EF`, `$F7`), not which address lines the gate array ignores.
- What pages the Interface 1 ROM out (`[H?]`: a fetch at `$0700`, and paging in also at `$1708`; both recalled, not sourced).
- The microdrive tape's cartridge geometry, sector layout, the timing of GAP and SYNC against the byte clock, and the loop length (the
  *Companion to the Sinclair ZX Microdrive and Interfaces* is on archive.org and describes the sector format; the `.mdr` image format is on the World of Spectrum FAQ).
- RS232 and network bit timing: `BAUD = 3500000 / (26 * baud) - 2` is the ROM's own divisor (secondary, `https://worldofspectrum.org/faq/reference/peripherals.htm`), the wire protocol is not given in the manual's system description.
- The Interface 1 ROM itself is the best remaining primary source: its code shows how it drives the ports (read it through `rcdis`, no emulator is involved). ROMs on this machine: `if1-v1.rom`, `if1-v2.rom` in the ZEsarUX folder (not copied).
## Interface 1 ROM, read with `rcdis` (2026-12-18)

Source: the Interface 1 ROM itself, 8192 bytes, disassembled with `rcdis --cpu z80 --org 0` (linear). Two versions agree on every
item below: `if1-v1.rom` (SHA-1 `4ffd9ed9c00cdc6f92ce69fdd8b618ef1203f48e`) and `if1-v2.rom`
(SHA-1 `5cfb6bca4177c45fefd571734576b55e3a127c08`), both from the ZEsarUX 13.0 folder. Tag `[R]` = read in the ROM's code (what the
program does, so what the hardware must answer); it is evidence of behaviour, not a statement of the hardware's internals.
Linear disassembly mixes data into code, so addresses are exact only where the surrounding code is clear.

| # | Fact | Tag |
|---|---|---|
| R1 | The byte at ROM offset `$0700` is a bare `RET`, and the ROM reaches it by `JP $0700` (offset 0) and by pushing `$0700` as a return address (offset `$00B3`). The ROM leaves for the Spectrum ROM through that `RET`: this fits F2's missing half, "a fetch at `$0700` pages the Interface 1 ROM out". Not yet a hardware statement. | R |
| R2 | The ROM starts at offset 8 with `LD HL,(CH_ADD)` (`$5C5D`), the error-restart entry, which fits F2's "paged in on a jump to address 8". Page-in at `$1708` stays `[H?]`. | R |
| R3 | Status bits of an `IN A,($EF)`, as the code tests them: `AND 1` before writing (write protect: the ROM raises an error when it is clear), `AND 2` = SYNC (waited for after GAP), `AND 4` = GAP, `AND 8` = DTR (RS232 wait loop). This confirms the bit columns read from the manual's table in F4. | R |
| R4 | Values the ROM writes to `$EF`: `$EE` (idle, used everywhere to end an operation), `$E6` and `$E2` (before and after writing a block: `$E2` while writing, `$E6` at the end), `$EF`, `$ED`, `$EE`, `$EC` (the drive-select clock, R5), `$FE` (RS232 receive wait) and `$CE` (network receive). Bit 2 = R/W (0 write), bit 1 = COMMS CLK as F4 says. | R |
| R5 | Selecting a drive (offset `$1570`): eight clock pulses, each is a write of `$EF` or `$EE` (COMMS DATA, bit 0 of `$EF`, high for every drive but the chosen one, low for the chosen one) followed by `$ED` or `$EC` (CLK low), 135-cycle waits between (`LD BC,$0087` then a countdown). The count of pulses placed before the low bit selects the drive; the code writes `$F7` with 1 (RS232 mode) or 0 around it. | R |
| R6 | Finding a block on tape (offset `$165A`): read `$EF` until GAP (bit 2) has been set 8 times in a row, then until it has been clear 6 times in a row; write `$EE`; then read `$EF` up to `$3C` times waiting for SYNC (bit 1) to go high. When SYNC is seen the ROM starts reading `$E7` at once with `INIR`. Every read of `$E7` is a byte: the gate array holds the Z80 until a byte is ready. | R |
| R7 | Block sizes the ROM moves: a header read is 15 bytes (`$0F`, `INIR` from `$E7`); a header write is 27 bytes (`$1B`, `OTIR`) = 12-byte preamble + 15-byte header block; a data write is 30 bytes (`$001E`) for a header-sized block and 543 bytes (`$021F`: 31 + 256 + 256) for a full data block; the format routine writes the header, then `$FC` fill bytes: 256 + 256 + 102 = 614. The format verifier reads the 15-byte header and then expects 256 + 256 + 100 bytes of `$FC`. Before a write the ROM tests write protect (R3) and issues `$E2`; it ends with `$E6`. | R |
| R8 | RS232 receive (offset `$0B95`): the ROM samples bit 7 of `$F7` with no hardware timing at all: a start bit is four consecutive low reads, then it counts the time of a bit with a countdown calibrated by the divisor in `$5CC3` (BAUD, as F8 says). So the wire timing lives in the ROM's loops, not in the hardware: the emulation has to deliver bits at the host's own pace and let the ROM's loops line up. | R |

## Still open after the ROM

- **Port decode mask** (which address lines the gate array ignores). The ROM only uses `$E7`, `$EF`, `$F7`; the mask is a hardware fact and the ROM cannot show it. Needs the gate-array pin description or a clone's schematic.
- **Microdrive timing**: the number of bytes in the loop, bytes a second, the length of the gap in bytes, the length of the sync pulse. R6-R7 give byte counts per block but not the tape speed. Needs the *Companion to the Sinclair ZX Microdrive and Interfaces* or the `.mdr` description on the World of Spectrum FAQ.
- **Page-in at `$1708`** and the exact moment the ROM leaves after `$0700`: needs the manual's wording or a primary description of the decoder IC3; the ROM only agrees with it.
- **Network** (`$CE`, `$F7` bit 0): the receive loop is in the ROM; the cable and scout timing is not described by the manual's system section.


## Not covered here

Beta Disk / TR-DOS (WD1793 on the Pentagon and Scorpion families) is for clones and out of scope. DISCiPLE, +D, Opus and Didaktik
need their own documents; none was looked for.
