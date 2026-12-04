# Amiga hardware facts

Labels: **[H]** from a named document; **[H?]** from memory, never coded until sourced; **[O]** observed in a reference core by a probe; **[D]** datasheet.
A register or address with no row here stops the machine with a report.

| id | fact | label | source |
|---|---|---|---|
| A1 | Kickstart 1.3 (34.5) is 262144 bytes, SHA-1 `891e9a54...`; 2.04 (37.175) is 524288 bytes, SHA-1 `c5839f5c...`; 1.2 (33.180) is 262144 bytes, `11f9e62c...` | [O] | sizes and hashes of the files on RomM (firmware 280, 281, 279), `docs/firmware.md` |
| A2 | The PUAE core's `--out-ram` (RETRO_MEMORY_SYSTEM_RAM) holds the chip RAM only: 524288 bytes with `puae_chipmem_size=1`, 1048576 with 2; slow and fast RAM are not in it | [O] | `capture_amiga_puae.py`, 2026-12-03 |
| A3 | PUAE's `puae_chipmem_size` counts 512 KiB, `puae_fastmem_size` counts MiB (checked by the dump size and the option list); `puae_bogomem_size` offers 0, 2, 4, 6, 7 (unit unconfirmed, see Task 5 probe) | [O] | same |
| A4 | A boot-block program (`DOS\0`, checksum, root 880, code at offset 12) is run by Kickstart 1.3 on the PUAE A500; a program that switches interrupts and DMA off then writes chip RAM leaves the writes in `--out-ram` (probe p00) | [O] | `scenarios/probes/p00_exec.s` |
| A5 | With the OS off, `VHPOSR` ($DFF006) read as `$E829` at the probe's instruction 4, 300 frames in (a sample, not yet a rule) | [O] | p00 |
| C1 | CIA-A is selected by `$BFE001`-style byte addresses (data on D7-D0, odd addresses), CIA-B by `$BFD000`-style (D15-D8, even addresses); address bits A11-A8 pick the register; only byte accesses are valid | [H] | HRM appendix F "Hardware Connection Details" (amigadev.elowar.com, node 014B) |
| C2 | The 16 registers: PRA PRB DDRA DDRB TALO TAHI TBLO TBHI TODLO TODMID TODHI (B unused) SDR ICR CRA CRB | [H] | HRM appendix F "Chip Register Map" (node 012F) |
| C3 | A port register reads the pin states, whichever way the pin is set; a 1 in DDR makes a pin an output | [H] | HRM F "I/O Ports" (node 0131) |
| C4 | Each timer is a 16-bit read-only counter and a 16-bit write-only latch; the latch loads into the counter on underflow, on force load, and after a write of the high byte while the timer is stopped; a running timer keeps its counter on a high-byte write | [H] | HRM F "Interval Timers", "Input Modes" (nodes 0133, 0139) |
| C5 | CRx bit 0 start/stop (cleared on underflow in one-shot mode), bit 1 PB output on (PB6 timer A, PB7 timer B), bit 2 toggle (1) or pulse (0), bit 3 one-shot (1), bit 4 force-load strobe (reads 0), CRA bit 5 counts CNT (1) or the E clock (0), CRA bit 6 serial output (1) or input (0), CRB bits 6-5 timer B source (00 E clock, 01 CNT, 10 timer A underflow, 11 timer A underflow while CNT high), CRB bit 7 TOD write goes to the alarm | [H] | HRM F "Control Registers" (nodes 0146-0149) |
| C6 | In one-shot mode a write of the high byte transfers the latch to the counter and starts counting whatever the start bit was | [H] | HRM F "One-shot/continuous" (node 0137) |
| C7 | A continuous timer with latch N reloads every N+1 E clocks (counts N..0, the underflow takes the clock after 0) | [H?] | the manual says "count down to zero, generate an interrupt, reload"; the exact period and the one or two clock start delay are to be confirmed by a probe (open) |
| C8 | TOD is a 24-bit counter incremented by a rising edge on its pin; CIA-A's pin is the 50/60 Hz line (vertical sync), CIA-B's the horizontal sync | [H] | HRM F "Time of Day Clock", address maps (nodes 013C, 012E) |
| C9 | The alarm has its own 24 bits at the TOD addresses, written when CRB bit 7 is 1; reads always return the time; the alarm interrupt is requested when the time equals the alarm | [H] | HRM F "Time of Day Clock" (node 013C); the instant of the match (on the increment that reaches it) is [H?] |
| C10 | All TOD registers latch on a read of the high byte and stay latched until the low byte is read; the clock keeps counting under the latch | [H] | HRM F "Time of Day Clock" (node 013C) |
| C11 | Writing a TOD (time) register stops the clock until the low byte is written | [H] | same; whether an alarm write also stops it is [H?] (coded: it does not) |
| C12 | Serial input: SP is shifted in on each rising edge of CNT, after eight the byte goes to SDR and the SP interrupt is requested | [H] | HRM F "Input Mode" (node 013F) |
| C13 | Serial output: timer A (continuous) is the baud generator, data leaves MSB first at half the timer A underflow rate on SP with the clock on CNT, eight CNT pulses then the SP interrupt; a write to SDR starts a byte | [H] | HRM F "Output Mode" (node 0140); the bit/edge phase relation is not given (coded: sixteen timer A underflows per byte) [H?] |
| C14 | ICR: read returns the data bits (TA, TB, ALARM, SP, FLAG) with IR (bit 7) set when an enabled one is pending, and clears them; write sets (bit 7 = 1) or clears (bit 7 = 0) the mask bits named in bits 4-0 | [H] | HRM F "Interrupt Control Register" (nodes 0142-0144) |
| C15 | Reset: ports inputs and port registers 0, control registers 0, timer latches all ones, everything else 0 | [H] | HRM F "RES" (node 0153); the counters' reset value (coded: all ones) and whether TOD runs after reset (coded: yes) are [H?] |
| C16 | FLAG is a negative-edge input that sets the FLAG interrupt bit | [H] | HRM F "Handshaking" (node 0132) |
| C17 | CIA-A port A: PA7/PA6 game port fire buttons (active low), PA5 /RDY, PA4 /TK0, PA3 /WPRO, PA2 /CHNG, PA1 LED, PA0 OVL; SP/CNT are the keyboard data and clock; port B is the parallel port. CIA-B port A: serial lines and parallel control, port B: /MTR /SEL3 /SEL2 /SEL1 /SEL0 /SIDE DIR /STEP; its FLAG is the disk /INDEX | [H] | HRM F "Port Signal Assignments" (node 014A) |
| C18 | CIA-A drives interrupt INT2 (PORTS, level 2), CIA-B drives INT6 (EXTER, level 6) | [H] | HRM F address maps, chapter 7 "External Interrupts" (nodes 012E, 0168) |
| P1 | INTENA/INTREQ writes use bit 15 as set (1) / clear (0) for the bits selected in 14-0; INTENAR/INTREQR read the registers and bit 15 means nothing | [H] | HRM chapter 7 "Interrupt Control Registers", "Set and Clear" (nodes 0164, 0166) |
| P2 | INTENA bit 14 (INTEN) is the master enable: clear, no interrupt is taken; it creates no request | [H] | HRM 7 "Master Interrupt Enable" (node 0167) |
| P3 | Interrupt bits: 0 TBE, 1 DSKBLK, 2 SOFT, 3 PORTS, 4 COPER, 5 VERTB, 6 BLIT, 7-10 AUD0-AUD3, 11 RBF, 12 DSKSYN, 13 EXTER; levels 1 (bits 0-2), 2 (3), 3 (4-6), 4 (7-10), 5 (11-12), 6 (13) | [H] | HRM 7 "Setting and Clearing Bits", Figure 7-4 (nodes 0165-016F) |
| P4 | VERTB is requested at line 0, the start of vertical blank | [H] | HRM 7 "Vertical Blanking Interrupt" (node 0169) |
| P5 | The 68000 level is the highest level among the enabled and requested bits | [H?] | implied by Figure 7-4's priorities; to be confirmed by probe |
| P6 | INTREQR bit 14 reads 0, INTENAR bit 14 reads the master enable | [H?] | the manual says only that bit 15 has no meaning; confirmed by a probe later |
