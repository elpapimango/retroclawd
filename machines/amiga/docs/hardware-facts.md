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
| G1 | Chip RAM at `$000000`; on the A500 with 512 KiB chip RAM it repeats through `$1FFFFF` (a word written at `$50100` reads back at `$D0100`, `$150100`, `$1D0100`) | [O] | probe p04_mirror (PUAE, A500, KS 1.3) |
| G2 | At reset the ROM answers at `$000000` (the overlay); CIA-A PA0 (OVL) is pulled up, the system drops the overlay by driving PA0 low as an output; writes to `$000000` while the overlay is on do not reach RAM | [H] | HRM chapter 7 "Reset and Early Startup Operation" (node 0171); the extent of the overlay window (coded: all of `$000000-$1FFFFF`) is [H?] |
| G3 | Custom registers at `$DFF000-$DFFFFF`, repeating every 512 bytes; the register is A8-A1 | [H] | HRM appendix D (node 00D3); the repeat is [H?] |
| G4 | CIA-A on the odd byte lane when A12 = 0, CIA-B on the even byte lane when A13 = 0; the register is A11-A8 | [H] | HRM appendix D, "8520-B (even-byte addresses only) / 8520-A (odd-byte addresses only)" (node 00D3) |
| G5 | The word read of a CIA address returns CIA-B in D15-D8 and CIA-A in D7-D0 | [H?] | coded; the unused lane (coded: ones) and the word write (coded: the owning lane's byte only) wait for a probe |
| G6 | The 256 KiB Kickstart is at `$FC0000-$FFFFFF`; it repeats at `$F80000-$FBFFFF` and at `$E00000-$E7FFFF` (words at `$F80000+k*$10000` for k = 0-3 equal those for k = 4-7; `$E00000` and `$E40000` equal the ROM's first word); the overlay shows the same image | [O] | probes p02_map and p04_mirror (PUAE) |
| G7 | Slow RAM at `$C00000`; a 1 MiB installation answers through `$CFFFFF`; `$D00000-$D7FFFF` reads `$FFFF` when no RAM is there | [O] | probes p02_map, p03_ram (PUAE with 1 MiB slow) |
| G8 | Zorro II memory space `$200000-$9FFFFF`; with a 1 MiB fast board configured at `$200000` it answers through `$2FFFFF`; the rest reads as the last bus word | [O] | probe p03_ram (PUAE) |
| G9 | A read of an address no device answers (e.g. `$F00000`, `$E80000` with no board, `$300000` with no fast RAM) returns the last word that crossed the data bus (the CPU's prefetch) | [O] | probes p02_map, p03_ram: values `$60F6` and `$D1FC` are the next instruction words of the probe programs |
| G10 | `$A00000-$BEFFFF` and the unused part of the slow window read as ones | [O] | p02_map read `$FFFC` at `$A00000`, `$B80000` and `$BF0000`, `$FFFF` at `$D00000`; the two low bits of `$FFFC` at `$A00000-$BF0000` are unexplained, coded as `$FFFF` [H?] |
| G11 | A byte write to a custom register puts the byte on both lanes of the word | [H?] | 68000 behaviour, to be confirmed by probe |
| G12 | The real-time clock window `$DC0000-$DCFFFF` is absent on the A500 with no clock card; reads there return the last bus word (coded) | [H?] | HRM appendix D "not accessible on all systems"; p02_map showed `$F600`, bytes of a prefetch word, not the same as the rule, to be explained |
| M1 | OCS Agnus decodes 512 KiB of chip RAM; 1 MiB needs the ECS Agnus (slice 8), 2 MiB AGA/Alice | [H] | HRM appendix D (node 00D3), chapter 1 "Chip RAM" |
| M2 | The slow (internal expansion) window is `$C00000-$D7FFFF`, 1536 KiB | [H] | HRM appendix D |
| M3 | Zorro II memory space is `$200000-$9FFFFF`, 8 MiB; a board is a power of two from 64 KiB to 8 MiB | [H] | HRM appendix D, `libraries/configregs.h` (E_MEMORYBASE, E_MEMORYSIZE, ERT_MEMMASK; the Includes and Autodocs 2.0 pages of amigadev.elowar.com, node 00F6) |
| M4 | Autoconfig: the first board presents its 32-byte ExpansionRom at `$E80000`, one nibble per word in D15-D12; er_Type is not inverted, every other nibble is read inverted; the system writes the base address bits 23-16 at `ec_BaseAddress` (offset `$48`), low nibble first at `$4A`, then the full byte at `$48`; `ec_Shutup` at offset `$4C` | [H] | `libraries/configregs.h` (node 00F6) |
| M5 | er_Type: bits 7-6 = 11 Zorro II, bit 5 MEMLIST (link the RAM into the free list), bit 4 diag valid, bit 3 chained, bits 2-0 size (0 = 8 MiB, 1 = 64 KiB, 2 = 128 KiB ... 7 = 4 MiB) | [H] | `libraries/configregs.h` |
| M6 | Once assigned, the board no longer answers at `$E80000` (the next board in the chain would; there is none) | [H] | configregs.h "ConfigIn/ConfigOut" description; what the window returns then is G9 |
| M7 | The board's manufacturer number is the test ID 2011 (`$07DB`) the includes reserve; Kickstart's configuration does not look at it | [H?] | coded; a probe will show the base Kickstart 1.3 assigns (open) |

## Blitter (T)

Tags as elsewhere: [H] manual, [O] observed in PUAE through probe `p15_blit` (127 cases, `scenarios/gen_blit_probe.py`; `tests/blitter_vs_puae.rs` compares byte for byte).

| Id | Fact | Source |
|---|---|---|
| T1 | A blit starts when BLTSIZE is written, only with DMACON DMAEN and BLTEN set. Height = bits 15-6 (0 = 1024), width = bits 5-0 (0 = 64) | [H] |
| T2 | DMACONR bit 14 (BBUSY) is set while a blit runs, bit 13 (BZERO) holds the zero flag; the BLIT interrupt (level 3) is raised at the end | [H] |
| T3 | Clocks per word: 4 base, +2 with B, +2 when both C and D are used; line mode 8 per pixel. Executed at once here and the end is scheduled (clocks/2 colour clocks): CPU or display reads of the destination during a blit are a gap | [H] |
| T4 | Area mode matches PUAE word for word on all channel combinations, shifts, masks, descending, fill, modulos. D is written one word after its sources of the next word are read (a C and D overlap showed it) | [O] |
| T5 | Shifts: A and B barrel shifters take the bits shifted out of the previous word; masks AFWM/ALWM are applied before the shift; descending swaps the direction | [H] [O] |
| T6 | Fill (descending only): inclusive and exclusive, carry-in from BLTCON1 bit 2, applied after the logic function | [H] [O] |
| T7 | Line mode: BLTCON1 bit 4 CLEAR = Y-major, SET = X-major (opposite of a first reading of the manual); bit 3 = minor step goes up/left, bit 2 = major step goes up/left; SIGN is bit 6, ONEDOT bit 1 | [O] |

## Beam, copper, display, registers (B, K, D, R)

[O] = observed in PUAE through the probes named; [H] = HRM.

| Id | Fact | Source |
|---|---|---|
| B1 | PAL line = 227 colour clocks (hpos 0-226), frame = 313 lines (V 0-312), LOF always 1 non-interlaced; frame = 71051 cc = 142102 CPU clocks = 49.92 Hz | [O] p10, p11, p12 |
| B2 | VPOSR bit 15 = LOF, bits 14-8 = chip ID (0 for OCS PAL), bit 0 = V8; VHPOSR high byte V7-V0, low byte hpos in colour clocks | [O] p10 |
| K1 | The copper executes on odd colour clocks only; MOVE takes 2 fetches. WAIT compares `(V7-V0<<8 | hpos&$FE) & (BFD,$8000 | ir2&$7FFE) >= ir1 & mask`. Registers below $40 halt it, $40-$7E need CDANG; it restarts from COP1LC at vpos 0 | [H] |
| D1 | The reference canvas is 720 x 287 raster pixels (raster = 4 px per colour clock) starting at raster x 218 of line 26, the line wrapping at the right edge; the Kickstart 1.3 insert-disk screen then matches pixel for pixel (colours within 6 per channel: the reference's 4-bit to 8-bit curve differs from x*17) | [O] ks13 goldens, `compare_frame.py` |
| D2 | Bitplane DMA: lores group of 8 cc with slot order -,4,6,2,-,3,5,1, hires 4 cc with 4,2,3,1; groups start at DDFSTRT while the group start <= DDFSTOP. Display pixel (lores) = 2*DDFSTRT+17 | [H] [O] |
| D3 | The reference's two right-most canvas columns are black; the cause is not known, reproduced in `Amiga::frame` | [O] |
| D4 | Disk: deselected drives read ones on PA5-PA2; selected with motor off RDY = the ID bit (0), TK0 low at track 0; motor on with no disk RDY = 1; no disk keeps /CHNG low (Kickstart's trackdisk waits forever otherwise); stepping on a /STEP falling edge, DIR high = outward | [O] p14 (probe ran with the probe ADF inserted) |
| R1 | Reads of write-only or unused custom registers return $FFFF (242 of 256 offsets) | [O] p13 |
| R2 | CLXDAT reads $8000, SERDATR $3800, JOYxDAT/POTxDAT 0 with nothing moving | [O] p13 |

## 68000-family behaviour seen in the reference (CPU, 2026-12-04)

[O] = observed in PUAE (`puae_cpu_model`, `puae_fpu_model`; A1200, Kickstart 3.1) with `scenarios/probes/p20_cpu_id.s` and the generated `p21_unimpl.s` (`gen_unimpl_probe.py`, 83 cases, each run in supervisor mode with every vector pointing at one handler that records the frame's format/vector word). The core `rc-m68k` follows these rows.

| Id | Fact | Source |
|---|---|---|
| X1 | The boot block runs in user mode; `MOVEC` needs `Supervisor()` (exec LVO -30, routine in A5) | [O] p20 |
| X2 | 68040 CACR keeps bits 31 and 15 only (writing $80008000 reads back $80008000); on the default 68EC020 it reads 0 | [O] p20 |
| X3 | A 68040 runs every 68030 integer instruction: CHK2, CMP2, CAS, CAS2, 32- and 64-bit MULx.L/DIVx.L, PACK, UNPK, MOVEP, bit fields, EXTB, TRAPcc, LINK.L. Only CALLM and RTM take vector 4. (Vector 61, unimplemented integer instruction, is the 68060's) | [O] p21 |
| X4 | 68040 MOVEC: TC ($003), ITT0/1, DTT0/1 ($004-$007), MMUSR ($805), URP ($806), SRP ($807) work; CAAR ($802), PCR ($808) and BUSCR ($008) take vector 4 | [O] p21 |
| X5 | 68040 line F: MOVE16 ($F6xx), CINV/CPUSH ($F4xx), PFLUSH ($F500-$F51F), PTEST ($F548-$F54F, $F568-$F56F) execute; $F520-$F53F and the 68030 PMMU instructions (`pmove`, `pflusha`, `ptest`) take vector 11 | [O] p21 |
| X6 | A 68040 with no FPU takes vector 11 with frame format 4 ($402C) for every FPU instruction; a 68030 with no FPU takes format 0 ($002C) | [O] p21 |
| X7 | With the FPU enabled (`puae_fpu_model=auto`, or 68882 on a 68030) every FPU instruction runs on the 68040 too, FSIN and FDADD included: the reference does not model the silicon's unimplemented-FPU-instruction trap | [O] p21 |
| X8 | `FDBcc` with extension $0000 takes vector 11 on every model in the probe (an artefact of the probe's operands, not investigated) | [O] p21 |
| X9 | 68040 MMU, supervisor mode, 4 KiB and 8 KiB pages (TC $8000 / $C000, TC reads back as written), tables root > pointer > page built by hand: a read walks the tables and sets U in the root, pointer and page descriptors (descriptor $xxx3 becomes $xxxB, page $1 becomes $9); the first write sets M ($19); a write to a W page, and any access to an invalid page, take vector 2; an indirect page descriptor ($xxx2) is followed; after the descriptor changes the old translation stays until PFLUSH `(a0)` or PFLUSHA | [O] p22 |
| X10 | `PTESTR`/`PTESTW` leave in MMUSR: the page address (bits 31:12), R $1, U1/U0 and CM from the descriptor, W $4 for a write protected page (also for PTESTR), M $10 once modified, $0 for an invalid page or an invalid upper level; an address under a transparent translation register gives $3 (T and R, no address) | [O] p22 |
| X11 | A refused read stacks a format 7 frame (30 words) with PC = the faulting instruction, SSW $0405 + read bit (`$0505`), fault address at +$14 and again at +$18 (write-back 3 address), EA at +$8 = 0, everything else 0 | [O] p22 |
| X12 | A refused write is posted: the instruction completes (its flags are in the stacked SR, e.g. N for MOVE.L #imm), the stacked PC is the next instruction, SSW $0405, write-back 3 status $85 (valid, long, TM 5) at +$E, its address at +$18 and its data at +$1C | [O] p22 |
| X13 | An FPU instruction (coprocessor 1: $F200-$F3FF) with no FPU on a 68040 stacks a 16-byte format 4 frame at vector 11: SR, PC of the next instruction (after the extension word: +4 for general, FBcc.w and FScc/FDBcc/FTRAPcc, +6 for FBcc.l, +2 for FSAVE/FRESTORE, plus the operand's extension words), `$402C`, the effective address of a memory operand (0 for none), the PC of the FPU instruction. A line F opcode of no coprocessor (`$F000`) stacks the plain 6-byte format 0 frame | [O] p23 |
| X14 | A1200 (AGA, PUAE, Kickstart 3.1 40.68): `VPOSR` reads $A300 (chip ID $23 in bits 14-8, PAL), `DENISEID` $00F8 | [O] p24 |
| X15 | A1200 Gayle window: bytes at `$DE1000` return the identification byte one bit per read in bit 7, most significant first, bits 1,1,0,1,0,0,0,1 ($D1), 0 after the eighth, a write to `$DE1000` restarts it; words at `$D80000-$DBFFFF`, `$DD0000` read $FFFF, bytes at `$DA0000-$DA3FFF` $FF; the other register bytes sampled (`$DA8000`, `$DA9000`, `$DAB000`, `$DAC000`, `$DD2000`, `$DE0000`, `$DE2000`) read 0, `$DAA000` reads $6C. `$A00000-$BEFFFF` (PCMCIA) reads the opcode in the instruction register in PUAE: this machine reads ones there ([H?], the boot code compares the first bytes with $91, 5, $23 and needs a mismatch) | [O] p24 p25 |
| X16 | `$F00000-$F0FFFF` in PUAE holds its own UAE boot ROM (an emulator artefact, 64 KiB of 68020 code and tables); `$F10000-$F7FFFF` floats. Real hardware has nothing there; this machine reads ones in `$F00000-$F7FFFF` so the boot code's diagnostic-cartridge check (`cmpi.w #$1111,($F00000)`) fails as it does with no cartridge | [O] p25 p26, [H?] |
| X17 | 68040 MMU from user mode (`p27`): URP and SRP are separate trees chosen by the function code (a user read of a page gets the URP tree's data); a page with S set faults for user access (vector 2, the frame as for a supervisor fault) and reads for supervisor; PTEST with DFC 1 walks the URP tree and reports S ($80) in MMUSR; a global page (G, $400) survives `PFLUSHN (a0)` and `PFLUSHAN`, a plain one does not, `PFLUSH (a0)` and `PFLUSHA` remove both; W in a pointer descriptor write-protects the pages below it; a user write sets M in the user tree's descriptor only | [O] p27 |
| S1 | Eight sprite channels; SPRxPOS/CTL/DATA/DATB at `$140+8n`, pointers `SPRxPT` at `$120+4n` (19 bits, even); writing CTL disarms the sprite, writing DATA arms it | [H] HRM Sprite Hardware, [O] p28 |
| S2 | Sprite DMA (DMACON bit 5) starts every frame by reading a control pair (VSTART/HSTART, VSTOP/control) per channel, from line 25 on; the channel waits for VSTART, then reads two data words a line until VSTOP, where the next pair is a control pair; a zero pair ends the usage | [H] HRM, [O] p28 p29 |
| S3 | First sprite DMA line is 25: a VSTART below it never starts the sprite (the header is read on line 25, VSTART is never reached) | [O] p29 |
| S4 | The slot of channel n in the horizontal blanking is a proposal (colour clock `$14 + 2n`); not observable without CPU wait states from chip DMA, which are not modelled | [H?] |
| S5 | VSTART and VSTOP are 9 bits (bit 8 in CTL bits 2 and 1): a sprite crosses line 256, and starts on 266 | [H] HRM, [O] p29 |
| S6 | The stop line ends a usage even when the start line was not reached: with VSTOP before VSTART the channel reads the next control pair at VSTOP and the first sprite is never drawn | [O] p29 |
| S7 | Manual mode (sprite DMA off, the CPU writes POS, CTL, DATB, DATA): the sprite is drawn on the lines inside the display window | [O] p29 |
| S8 | Sprite horizontal position: HSTART 9 bits (POS bits 7-0 and CTL bit 0), one lores pixel to the left of the playfield pixel with the same number (`X_OFFSET`); picture identical to the reference over every probe | [O] p28 |
| S9 | CLXDAT: read and clear, bit 15 reads 1. With one playfield, bit 1+g (odd planes with sprite group g) needs both the odd and the even sets to match, bit 5+g (even planes) only the even set; a set with no enabled plane matches everywhere; sprite pairs bits 9-14; bit 0 only in dual playfield. Attached odd sprites join the group when CLXCON bit 12+g is set. 19 CLXCON values x 8 single sprites, no mismatch | [O] p28 |
| S10 | With one playfield the playfield's place among the sprites is PF2P (BPLCON2 bits 5-3, 4 and up behind all); PF1P changes nothing | [O] p28 |
| S11 | No sprite is drawn, and none collides, outside the vertical display window (DIWSTRT/DIWSTOP lines) | [O] p29 |
| Y1 | Four audio channels; registers `AUDxLCH/LCL/LEN/PER/VOL/DAT` at `$A0 + 16 n` (+0, +2, +4, +6, +8, +$A); a channel's DMA runs when DMAEN and its DMACON bit are set; each channel has one DMA slot a line, so it reads at most one word (two samples) a line; the slots at colour clocks 13, 15, 17, 19 are a proposal from the memory chapter's slot table, not observable without chip-bus contention | [H] HRM audio chapter, [H?] slot positions |
| Y2 | A word holds two samples, high byte first, one per period; the period is counted in colour clocks (one tick = 1/3546895 s PAL); the first word read after DMA is enabled starts playing at once, the next word is read as soon as the buffer is empty | [H], [O] p31 |
| Y3 | The channel's interrupt (INTREQ bits 7-10) is raised when the pointer and length are loaded from the location and length registers: at the first word after DMA is enabled and at every word that starts a new block (the length counter ran out); the registers can then be rewritten for the next block. AUDxLEN 0 means 65536 words. Interrupt counts over 13 runs of CIA-A timer A (65536 E clocks each): 8558 in the reference, 8557 here (period 124, 2-word blocks) | [H], [O] p30 |
| Y4 | A period below 113 plays at 113 (one word a line is two samples per 227 clocks): periods 60 and 100 give the pitch of 113 (about 490 Hz for a 64-sample cycle), not the nominal 924 and 554 Hz; the manual's limit is 124 (NTSC) / 123 (PAL) | [O] p31 |
| Y5 | Output = sample (signed byte) x volume x 2, so volume 64 is 127 x 128 = 16256 at the peak and 63 is 127 x 126; volumes above 64 are 64; the volume is linear (1, 8, 16, 32, 48, 63, 64 measured) | [O] p31 |
| Y6 | Channels 0 and 3 are the left output, 1 and 2 the right (the printed manual; its web version swaps them). The reference's default stereo separation leaks 23 % into the other side: pinned to 100 % in `capture_amiga_puae.py` | [H] printed HRM, [O] |
| Y7 | ADKCON bits 0-2 (ATVOL) and 4-6 (ATPER): channel n attached plays nothing and its words, one per its period, become the volume (bits 6-0) or the period (16 bits) of channel n + 1; with both bits the words alternate volume, period; bits 3 and 7 silence channel 3. RMS and pitch of a volume-modulated and a period-modulated tone agree with the reference (11025 against 11130, 16194 against 16256) | [H], [O] p31 |
| Y8 | Manual mode (no DMA): a write to `AUDxDAT` starts the word at once and requests the channel's interrupt at once; later words are requested every two periods (558 clocks measured for a period of 300 including the probe loop, 557 here) | [O] p30 |
| Y9 | Output filters of the A500: a one-pole low-pass at 4470 Hz always, and two more one-poles at 4200 Hz each while the power LED is lit (CIA-A PA1 low; lit after reset). Gains measured with sine tones, LED off / on: 447 Hz 0.995 / 0.985, 1788 Hz 0.929 / 0.791, 3575 Hz 0.781 / 0.449, 7151 Hz 0.53 / 0.135 (ours is 9 % lower at 7 kHz with the LED off) | [O] p31 |
| Y10 | UART: `SERPER` (bits 14-0: clocks a bit - 1; bit 15: 9 data bits), `SERDAT` write, `SERDATR` read: bit 13 transmit buffer empty, bit 12 shift register empty, bit 11 RXD (high with nothing connected), reads $3800 idle; a byte written to an idle UART goes to the shift register and requests the TBE interrupt (INTREQ bit 0) at once, a second waits in the buffer (TBE 0) until the first has gone. The reference empties the shift register after about 9 x SERPER - 630 clocks (probe p30b) instead of 10 bit times: not followed, nothing is connected | [H], [O] p30b |
| Y11 | A square tone on channel 0 (period 200, volume 64, LED off): RMS 15959.2 on the left, 0 on the right, fundamental 275.6 Hz by the autocorrelation rule (the reference's own tones run 0.3 % slow against the nominal 277.1 Hz) | [O] p31 |

Not observed: the 68040 MMU tables (PUAE's translation was not probed), the exact line F frame size, the 68008 (no reference core has one).
