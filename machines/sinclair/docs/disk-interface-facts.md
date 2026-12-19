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

## Not covered here

Beta Disk / TR-DOS (WD1793 on the Pentagon and Scorpion families) is for clones and out of scope. DISCiPLE, +D, Opus and Didaktik
need their own documents; none was looked for.
