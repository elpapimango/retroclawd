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
| P7 | An interrupt request the processor raises itself (a write to INTREQ that sets an enabled bit, or to INTENA that enables a requested one) is not seen by the interrupt sample of the instruction that wrote it: one more instruction runs, then the interrupt is taken. A request the write clears is gone at once | [O] p63 | probe `p63_ipl_latency.s`: a write of $8020 to INTREQ followed by `nop`s; the return address of the level 3 handler is 5 words past the write (the 4-word write and one `nop`) in PUAE for every colour clock alignment tried (0-2 `lsl.w #1,d0` before it), 4 words (none) before this fact |
| P8 | The processor samples the interrupt level one colour clock (two 68000 clocks) before the end of an instruction, so a request a chip raises in that last colour clock waits for the next instruction's sample | [H] | MC68000 User's Manual 6.3.2 (interrupts are recognised between instructions; the level is sampled during the last clocks); the two clocks are not measured: probe p63 does not tell them from none |
| P9 | A read of INTREQR ($01E) or DMACONR ($002) sees the chip side as it is at the end of its read cycle, not at the start of the instruction: a request raised or a blit finished earlier in the same instruction is visible. The 68EC020 does it too, at the end of its read cycle (fact CT8) | [H?] | the access time inside the instruction is the model's: 4 clocks into the cycle. Obliterator (Squadream) polls INTREQR for VERTB with the interrupt enabled: with the sample at the start of the instruction its poll never sees the request and the demo stays black; PUAE's poll sees it in 0-133 of 400 frames, by loop length (probe `p62_ipl_poll.s`, which depends on the frame phase, so only the order of magnitude is compared) |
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
| T10 | Line mode writes the destination whatever BLTCON0's USED bit says: with BLTCON0 = $5A4A (A and C used, D not) the reference draws the line through the D pointer like a line with USED set. State of the Art (Spaceballs) draws all its vectors that way; with USED honoured its filled vector scenes were empty | [O] p15 cases 127-132 (`gen_blit_probe.py`, 133 cases now) |
| T11 | An area blit starts in the bus cycle of the write to BLTSIZE (or BLTSIZH), not at the start of the instruction, and its busy flag (DMACONR bit 14) drops, counted in 68000 clocks from the write, after `4n - 8` clocks for n words with only C, only D or no channel, `4n - 12` with A (with or without C or D), `6n - 12` with B (alone or with A, C or D, B+C+D excepted) or both C and D, and `8n - 12` with B, C and D. Measured to within one 4-clock step on all 48 cases of p66 (16 channel combinations at 4, 8 and 12 words, 0-21 nops of padding, one read of DMACONR, the program in fast RAM so the processor takes no chip bus cycle). Several polling reads in a row delay the blit and show later edges; the processor in chip RAM too (it shares the bus). The model is the fit above: 4 clocks (8 with only C or D or none) on top of the per-word count of fact T3. Not measured: line blits, the effect of the processor's own bus use, the A1200. p64 (the BLIT bit of INTREQR) agrees in 190 of 192 reads, p65 (DMACONR) in all | [O] p64, p65, p66 |
| T12 | A1200 (68EC020): a blit without BLTPRI gives the processor bus cycles when it uses every cycle of the bus, which is channel A together with C or D (AD, AC, ACD, ABD, ABC, ABCD; the other ten channel mixes keep a free cycle and lose nothing). A processor polling DMACONR makes such a blit 27 % longer (2.55 colour clocks a word for A to D against 2.05). The model: an access waits three colour clocks, takes one, and the blit ends one later | [O] 16 channel mixes timed with CIA A in PUAE, with and without BLTPRI and with rare polling; ours within 2 % |

## Beam, copper, display, registers (B, K, D, R)

[O] = observed in PUAE through the probes named; [H] = HRM.

| Id | Fact | Source |
|---|---|---|
| B1 | PAL line = 227 colour clocks (hpos 0-226), frame = 313 lines (V 0-312), LOF always 1 non-interlaced; frame = 71051 cc = 142102 CPU clocks = 49.92 Hz | [O] p10, p11, p12 |
| B2 | VPOSR bit 15 = LOF, bits 14-8 = chip ID (0 for OCS PAL), bit 0 = V8; VHPOSR high byte V7-V0, low byte hpos in colour clocks | [O] p10 |
| K1 | The copper executes on odd colour clocks only; MOVE takes 2 fetches. WAIT compares `(V7-V0<<8 | hpos&$FE) & (BFD,$8000 | ir2&$7FFE) >= ir1 & mask`. Registers below $40 halt it, $40-$7E need CDANG; it restarts from COP1LC at vpos 0 | [H] |
| D1 | The reference canvas is 720 x 287 raster pixels (raster = 4 px per colour clock) starting at raster x 218 of line 26, the line wrapping at the right edge; the Kickstart 1.3 insert-disk screen then matches pixel for pixel (colours within 6 per channel: the reference's 4-bit to 8-bit curve differs from x*17) | [O] ks13 goldens, `compare_frame.py` |
| D2 | Bitplane DMA: lores group of 8 cc with slot order -,4,6,2,-,3,5,1, hires 4 cc with 4,2,3,1; groups start at DDFSTRT while the group start <= DDFSTOP. Display pixel (lores) = 2*DDFSTRT+17 | [H] [O] |
| D3 | The reference's two right-most canvas columns are black on the OCS A500 only (the A500 Plus shows the border colour there: Workbench 2.04 on grey, 0 pixels differ); the cause is not known, reproduced in `Amiga::frame` | [O] |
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
| S12 | A sprite is clipped to the horizontal display window too (no pixel outside DIWSTRT/DIWSTOP, and none collides), on the A500, the A500 Plus and the A1200; on the A1200 BPLCON3 BRDSPRT (bit 1) with BPLCON0 ECSENA (bit 0) shows it in the border (BRDSPRT alone, or ECSENA alone, does not; the A500 Plus ignores BRDSPRT). Fact V6 had it the other way, from sprite tests that never reached the border | [O] p75_clip, p75_brdsprt (A1200), p75_right (A500): 0 pixels differ in the rows with sprites |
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
| F1 | The raw track is 6334 words (12 668 bytes) from the index pulse: 350 words of gap, then 11 sectors of 544 words. A sector is two words of MFM zeros, the sync pair `$4489 $4489`, the header info long (`$FF`, track = 2 x cylinder + side, sector, sectors to the gap) as an odd-bit long and an even-bit long, the 16-byte label (zero) as four odd longs then four even longs, the header checksum and the data checksum (the XOR of the masked raw longs, each stored odd then even), then 512 data bytes as 128 odd longs followed by 128 even longs. Our encoding of track 0 of a disk equals the reference's bit for bit in all 11 sectors | [O] p32 test 1, scenarios/compare_track.py; [H] HRM disk chapter |
| F2 | One raw word passes the head every 112 colour clocks (131 072 raw bits would take 202.7 ms at the nominal 2 us a bit; the reference turns the track in exactly 6334 x 112 = 709 408 colour clocks): reads of 400 and 1600 words took 112.1 and 112.06 clocks a word, writes of 6400 words 112.0; the index pulses came 709 395 +- 20 clocks apart | [O] p32b, p33, p34 |
| F3 | A disk DMA of n words, from the second DSKLEN write to DSKBLK, takes about 112 n + 90 colour clocks (the first word completes within one word time; the spread of the reference's runs is +- 100 clocks) | [O] p32b |
| F4 | Two DSKLEN writes in a row with bit 15 set start the DMA (bit 14 = write, bits 13-0 = words); one write does nothing (the buffer stays untouched, no DSKBLK); a write with bit 15 clear stops it. A length of 0 raises DSKBLK about one word time later and moves nothing. DSKBLK is raised after the last word | [O] p32 tests 7-8 |
| F5 | With WORDSYNC (ADKCON bit 10) the read DMA waits for a word equal to DSKSYNC and starts with the word after it: a sector read at `$4489` begins `$4489 $552A ...` (the second sync word of the pair, then the header) | [O] p32 test 2 |
| F6 | DSKSYN (INTREQ bit 12) is raised when a disk word equals DSKSYNC with WORDSYNC set. Without WORDSYNC the reference did not raise it in a 8192-word read, but its words were not aligned to the sync bits (a 14-bit offset), so it is unobserved for aligned words | [O] p32; [H?] without WORDSYNC |
| F7 | DSKBYTR: bit 15 a byte has arrived since the last read (the read clears it), bit 14 disk DMA is on, bit 13 it is a write DMA, bit 12 the last word equals DSKSYNC, bits 7-0 the byte. A byte arrives every 56 colour clocks (the high byte of a word, then its low byte); reads 12 clocks apart see one new byte in about four | [O] p32 burst reads |
| F8 | The drive is ready (/RDY, CIA-A PA5, low) 1 342 740 colour clocks (378.5 ms) after the motor is switched on with a disk in; before that PA5 is high. With the motor off and the drive selected, PA5 answers the identification bit, low; PRA reads `$CC` (/RDY and /TK0 low, /WPRO and /CHNG high, with the disk in at track 0), `$EC` right after motor on | [O] p34 |
| F9 | The index pulse (CIA-B FLAG, ICR bit 4) comes once a revolution while the motor runs; where it falls relative to motor on is arbitrary in the reference (66.5 ms after /RDY in one run); this machine puts the first one 45 ms after motor on and every 200 ms from then | [O] p34; [H?] the phase |
| F10 | The index pulse is the negative edge of FLAG; reading ICR clears it. The position of the first sector from the index is word 350 (the DMA from an index pulse sees the first sync pair 352 words later, within one word of start latency) | [O] p32 test 10 |
| F11 | /CHNG (PRA bit 2) is low while no disk is in the drive and after a disk has been taken out or put in, until the next step pulse with a disk in. A disk that was in the drive at power-on does not assert it (the reference shows PRA `$CC` before and after steps) | [H] HRM appendix E pin 11; [O] p34 for the power-on case |
| F12 | /WPRO (PRA bit 3) is low for a write-protected disk. A write DMA to a protected disk records nothing but still ends with DSKBLK | [H] HRM; [H?] the DMA behaviour |
| F13 | The write DMA (DSKLEN bit 14) takes words from DSKPT at the read rate and lays them on the track from the position under the head; 6400 words took 715 975 clocks in the reference, 716 900 here | [O] p33 |
| F14 | After a write DMA this machine decodes the sectors it finds on the track (header and data checksums, track number and sector number checked) into the disk image and counts the bad ones; the bits that are not sectors stay on the raw track until the head moves. The reference keeps the raw track as it was written, so a track written with a bad checksum reads back unchanged in both until the head moves, and only ours loses it from the image | [O] p33 for valid data; [H?] the rest |
| I1 | A key goes to the computer as one byte on CIA-A's serial port (SDR, ICR bit 3 = INT2): the raw key code with bit 7 set for a release, rotated left one bit and inverted. A pressed and released key `A` (raw $20) gave $BF then $BE in the reference and here | [O] p35 |
| I2 | Raw key codes: `\`` $00, 1-9 $01-$09, 0 $0A, `-` $0B, `=` $0C, `\` $0D, Q-P $10-$19, `[` `]` $1A $1B, A-L $20-$28, `;` `'` $29 $2A, ISO `#` $2B, ISO `<` $30, Z-M $31-$37, `,` `.` `/` $38-$3A, Space $40, Backspace $41, Tab $42, Enter $44, Esc $45, Del $46, cursor up/down/right/left $4C-$4F, F1-F10 $50-$59, Help $5F, Shift L/R $60 $61, Caps $62, Ctrl $63, Alt L/R $64 $65, Amiga L/R $66 $67, the numpad $0F $1D-$1F $2D-$2F $3C-$3F $43 $4A $5A-$5E | [H] HRM keyboard appendix; A and Esc only [O] |
| I3 | The keyboard clocks a byte out one bit at a time (about 60 us a bit); this machine uses 213 colour clocks a bit, so a byte takes 1704 colour clocks (0.48 ms) | [H?] |
| I4 | The keyboard holds ten codes while the system has not acknowledged; an eleventh is dropped (the real keyboard sends a buffer-overflow code $FA instead, not modelled) | [H] HRM; overflow code [H?] |
| I5 | The system acknowledges a byte by putting the serial port in output mode (CRA bit 6) for at least 85 us and back; without it the keyboard sends nothing more (no resync timeout modelled); this machine takes the falling edge of CRA bit 6 as the handshake, whatever its length | [H] HRM; length [H?] |
| I6 | The power-up key stream ($FD, $FE) and the reset warning are not sent; Kickstart 1.3 and 2.04 start without them | [H?] |
| I7 | Port 0 (the mouse port) is `JOY0DAT`, port 1 (the joystick port) is `JOY1DAT`; the retropad of the reference is its Amiga port 2 (`JOY1DAT`), its mouse port 1 (`JOY0DAT`) | [O] p35 |
| I8 | The mouse counters: `JOYxDAT` bits 7-0 are X and 15-8 Y, 8-bit and wrapping: a move of (+5, -3) read $FD05, then +100 in X read $FD69; fire (the left button) is CIA-A PRA bit 6 for port 0 and bit 7 for port 1, low when pressed | [O] p35 |
| I9 | A joystick read through `JOYxDAT` decodes as right = bit 1, left = bit 9, down = bit 1 xor bit 0, up = bit 9 xor bit 8. The reference puts a direction in the counter bytes: right X = $FF, down X = $01, right+down X = $02, left Y = $FF, up Y = $01, left+up Y = $02 (a joystick on port 1: up $0100, right $00FF, left+down $FF01); this machine reads the same | [O] p35 |
| I10 | A joystick's first button is PRA bit 6 (port 0) or 7 (port 1), low when pressed | [O] p35 |
| I11 | The right mouse button is POTGOR bit 10 (port 0, DATLY) or bit 14 (port 1, DATRY), the middle button bit 8 (DATLX) or bit 12 (DATRX), each low when pressed and the pin is an input: right = $4500 -> $4100 and middle $4500 -> $4400 in the reference. A pressed button also wins over a pin that POTGO drives high: with both held, POTGO = $FF00 reads $5000 (released $5500); the CD32's ROM reads its pads this way | [O] p35, p86 |
| I12 | The pot counters `POT0DAT`/`POT1DAT` read 0 with nothing connected (fact R2) | [O] |
| I13 | The clock chip is at `$DC0000`: one 4-bit register every four bytes, readable on the odd bytes (bytes 4n+1 and 4n+3 return register n, the others float the bus). The reference has a clock that returns the host's time; the register layout of the RP5C01 (time digits in bank 0) fits what it returned | [O] p37; layout [H] RP5C01 data sheet |
| I14 | Register 13 (MODE): bits 1-0 select the bank (0 time, 1 alarm/12-24/leap, 2 and 3 RAM), bit 3 enables the clock, bit 2 the alarm. A write of a digit in bank 0 sets that digit. The reference's write-back could not be read from the probe (a write of 5 to the seconds register read back 0); this machine follows the data sheet | [H]; write-back [H?] |
| I15 | RESET (register 15): bit 3 clears the alarm, bit 2 the divider | [H?] |
| I16 | In 12-hour mode (bank 1 register 10 bit 0 clear) hour tens bit 1 is the PM flag; weekday 0 = Sunday | [H] |
| I17 | An NTSC frame is 263 lines (VPOSR max V $106 = 262, LOF set), lines of 227 and 228 colour clocks alternating: 59 832 colour clocks, 119 664 CPU clocks; the CPU clock is 7 159 090 Hz, the colour clock 3 579 545 Hz. VPOSR reads $9001 at the end of a frame (bit 12 set: the NTSC Agnus identity $10) | [O] p10; the clock [H] |
| I18 | The NTSC canvas is 720 x 242 pixels, from raster line 21 and pixel 218; the Kickstart 1.3 insert-disk screen in NTSC is identical to the reference's (0 of 174 240 pixels differ) | [O] |
| I19 | The clock chip counts its seconds in the video standard's colour clocks | [H?] |
| I20 | Kickstart 2.04 writes `BEAMCON0` ($1DC) on the OCS A500 and carries on: the writes go nowhere; it then reaches the insert-disk screen and builds the memory list the reference does (three nodes, equal attributes, lower and upper limits; SysBase 24 bytes lower in the reference, cause not found). Its picture needs the hires bitplane engine (Task 5) | [O] p39 |

## Picture modes and ECS (V, Task 5; probes p40-p45, generator `scenarios/gen_picture_probe.py`; every row [O] against PUAE 0 of 206 640 pixels differ unless said)

| # | Fact | Source |
|---|------|--------|
| V1 | Hires: the shifters start a group at hires pixel `4 * cc + 6` (cc = the colour clock of the last word of the group), as lores does (lores pixel `2 * cc + 3`). A hires block fetches eight colour clocks from DDFSTRT (two words of each of four planes: slots 4,2,3,1 twice), the last block starting at or before DDFSTOP; a lores block is one group of eight. A hires plane word lasts 16 hires pixels, a lores one 32 (a bit is two). | [O] p40_hires4, p40_hires2 |
| V2 | BPLCON1 scroll: a unit is one lores pixel (two hires pixels) in both resolutions; hires uses three bits per playfield (bits 2-0 and 6-4: a set bit 3 or 7 does nothing), lores four | [O] p40_hs_* (0007, 0008, 0009, 000A, 000F, 0070, 0080, 00A0), p40_lores_scroll |
| V3 | Dual playfield (BPLCON0 bit 10): odd planes are playfield 1 (colours 1-7, 0 transparent), even planes playfield 2 (colours 9-15); BPLCON2 bit 6 puts playfield 2 in front; sprites sit by PF1P (bits 2-0) and PF2P (bits 5-3), and a sprite group below a playfield's value shows over it; scroll per playfield by BPLCON1; in hires too | [O] p41_dualpf, p41_dualpf_pri, p41_dualpf_hires, p41_dual_scroll, p41_dual_pri_values |
| V4 | Hold-and-modify (BPLCON0 bit 11, five or six planes, lores): the top two planes choose: 00 the palette colour of the low four bits (planes 1-4), 01 sets blue, 10 red, 11 green to those four bits and keeps the other two channels of the pixel before; the line starts from colour 0; a 5-plane HAM works the same way with the missing plane as 0 | [O] p42_ham, p42_ham5, p42_ham_scroll |
| V5 | Extra-half-brite (six planes, no HAM, no dual playfield): index 32-63 is colour 0-31 with each 4-bit channel shifted right one bit (then expanded to 8 bits as ever), not the 8-bit colour halved | [O] p43_ehb |
| V6 | Superseded by S12: a sprite is cut by the horizontal display window as well as the vertical one | [O] p75 |
| V7 | A hires line fetched with DDFSTRT $30 and DDFSTOP $D0 shows its words to the right edge of the canvas; the DDFSTOP $D8 and $E0 variants fetched the same words in the reference (the last block is the one that starts at or before DDFSTOP). One probe with DDFSTOP $D8 differed by 584 pixels at the right edge before the fetch block was made eight colour clocks wide (V1) | [O] p40_w_00D0 |
| V8 | Hires pixels are drawn at their own resolution: four to a colour clock, the canvas is 720 pixels wide | [O] p40_hires4 |
| V9 | Interlace (BPLCON0 bit 2): while it is set each frame flips LOF, the long field (313 lines PAL, 263 NTSC) alternating with the short (312, 262). The reference's canvas is then 720 x 574 (PAL): the long field fills the even output lines, the short the odd ones (weave), the last odd line is blank (the short field has no line there). Without a change of the bitplane pointers by the program both fields show the same lines. | [O] p44_interlace (0 of 413 280 pixels differ with tolerance 6) |
| V10 | The reference's interlaced picture has its colours 2-3 per channel off the non-interlaced conversion (e.g. $0F6 is (0,102,68) here, (0,101,66) there); within the comparison tolerance, cause unknown | [O] p44_interlace |
| V11 | The A500 Plus' ECS chips: VPOSR identification $20 (PAL) or $30 (NTSC) in bits 14-8, DENISEID ($DFF07C) reads $FFFC | [O] p45_ecs (A500PLUS model, Kickstart 2.04) |
| V12 | The A500 Plus has 1 MiB chip RAM; `$100000` mirrors `$0` (the chip window wraps by its size) and `$80000` is chip RAM | [O] p45_ecs |
| V13 | BEAMCON0 ($1DC) is accepted on the ECS and AGA chips; its PAL bit is V20, the programmable beam V25-V28. DIWHIGH is modelled since V19 | see those |
| V14 | SHRES (BPLCON0 bit 6 without HIRES, ECS and AGA): the canvas is 1440 wide; a plane word lasts 16 super-hires pixels, two planes at the 16-bit fetch (a fetch group of two colour clocks, plane 2 then plane 1). BPLCON1 counts its low two bits only, a lores pixel a step (the ECS; for the AGA see fact A13). The AGA looks each pixel up; the ECS takes pixels in pairs: index = first pixel's planes + 4 x the second's, and that colour register's high two bits of each gun colour the first pixel, the low two the second. Sprites in super-hires on the ECS are not measured (drawn as usual); on the AGA fact A15 | [O] p81, p82, p83 |
| V20 | BEAMCON0 bit 5 (PAL) chooses the frame: clear on a PAL A500 Plus gives NTSC's 263 lines, set gives 313 | [O] p80 |
| V25 | BEAMCON0 bit 7 (VARBEAMEN) makes HTOTAL ($1C0, 8 bits) the last colour clock of a line and VTOTAL ($1C8, 11 bits) the last line of a frame: HTOTAL + 1 clocks, VTOTAL + 1 lines and one more while LOF is set. HTOTAL $71 and VTOTAL 524: 114 clocks, 526 lines; $79/624, $99/342 and $E2/312 likewise | [O] PUAE's A1200, frame time in CIA counts and highest positions read from VPOSR/VHPOSR (`gen_beamcon_probe.py`'s method with the sync and blanking registers set; with those left 0 an A500 Plus in PUAE hangs on some values) |
| V26 | Without LOLDIS (bit 11) and PAL (bit 5) every second line is a clock longer, and VPOSR bit 7 says so; VPOSR bits 2-0 are V10-V8 on the ECS and AGA chips | [H] HRM appendix C (ECS); [O] HTOTAL $E2, BEAMCON0 $0080: highest position $E3 |
| V27 | The picture shown is the raster from HBSTOP to HBSTRT and from VBSTOP to VBSTRT (with VARVBEN), our choice of frame; the pixels in it equal the reference's (its own window onto such a mode is fixed): Productivity (hires, super-hires, interlaced), DblPAL and Super72, no pixel different but at the edge of the reference's window | [O] p90-p94, `picture_vs_puae.rs` |
| V28 | Without EXTBLKEN (BPLCON3 bit 0, with ECSENA in BPLCON0) the reference blanks the columns outside a fixed span whatever the programmed blanking (in p90 colour clocks 46 to 107). Not modelled: the border shows there | [O] p90 without the BPLCON3 write |
| V15 | The other ECS registers ($1C0-$1E2, $1E6-$1EE, $1FC) still stop the machine, on both models | [H?] |
| V17 | CLOSED (see V18): a hires screen with DDFSTRT $38 showed other data than the reference's because the last fetch block was one short when the span DDFSTOP - DDFSTRT is not a multiple of eight | [O] | p40_h38, p40_h38s, p40_hires_scroll2 |
| V18 | A write to BPLCON3 ($106) on the OCS and ECS chips does nothing a program can see; 24 of the 341 RomM disks write it (copper lists and start-up code probing for newer chips) and run on in the reference | [O] sweep, e.g. RomM 9037 Alien 3 |
| V19 | A write to a read-only register (the registers $002-$01E: DMACONR, VPOSR, VHPOSR, JOY0DAT, ..., POTGOR, INTREQR; and DENISEID $07C) does nothing; 13 disks write INTREQR, POTGOR or DMACONR by mistake or by a blind block store | [O] sweep, e.g. RomM 9088 Commando |
| V20 | A write to $0BC, $0CC, $10C and $10E (BPLCON4 and CLXCON2 on AGA), $1E8, $1F2 or $1FC (nothing on the OCS chips; FMODE and others on AGA) does nothing and the program runs on | [O] sweep, e.g. RomM 9178 Jurassic Park |
| V21 | A write to $000 (BLTDDAT, "blitter destination early read (dummy address)" in the Hardware Reference Manual's register list, a register the CPU reads as $FFFF, fact R1) does nothing a program can see. State of the Art (Spaceballs) writes $17C0 there at its frame 4137 (a blind block store over the blitter registers) and runs on to its end in Amiberry 8.5.0 (Kickstart 1.3, A500, cycle exact); here it used to stop the machine with the picture black from then on | [H] HRM Appendix A; [O] Amiberry 8.5.0 run of the demo |
| V16 | Kickstart 2.04's screen after hires: see `sweep-a500.md` | [O] |

## Save states and fast mode (Z, Task 6; design choices, not hardware)

| # | Fact | Source |
|---|------|--------|
| Z1 | Fast mode (`execution_mode = fast`): a blit is busy for one colour clock (its data lands at the start as in accurate mode); a disk transfer completes at the first word that passes the head (a read with WORDSYNC looks for the sync word in the track from there and starts after it; a track without one carries on at the disk's rate; a write goes onto the track from the head's position); the picture, the audio, the processor and the Copper are unchanged. A program that times itself against the blitter or the disk rate may differ. Accurate is the default. Kickstart 1.3 reaches the same screen in both modes. | design, tests/fast_mode.rs |
| Z2 | A state is an `RCST` envelope (magic, schema 1, machine id `amiga`, CPU state version, model, region, mode, chip KiB, the Kickstart image's SHA-1, payload length, CRC-32) around a bincode payload (64 MiB cap). It is refused by name when the machine, schema, model, region, mode, chip size or Kickstart differs, when the CRC or length is wrong, or when the machine has stopped. Every vector length and drive index is checked before anything changes. | design, tests/state.rs |
| Z3 | The disks are in the payload (the whole image of an inserted disk, with the track buffer): a state taken in the middle of a disk transfer resumes it, and the disks of the machine that loads it are replaced by the state's | design |
| Z4 | The picture of the last frame (both fields) is in the payload, so the first picture after a load is the saved one | design |

Not observed: the 68040 MMU tables (PUAE's translation was not probed), the exact line F frame size, the 68008 (no reference core has one).

## AGA video (A, Task 7; A1200, PUAE, Kickstart 3.1 40.68)

| # | Fact | Source | Evidence |
|---|---|---|---|
| A1 | The AGA palette has 256 entries of 24 bits. BPLCON3 bits 15-13 pick the bank of 32 registers a write to COLOR00-COLOR31 names (entry = bank * 32 + n). With LOCT (BPLCON3 bit 9) clear a write sets the high nibble of each component and copies it into the low nibble (`$0F7` gives `$00FF77`); with LOCT set it sets only the low nibbles and leaves the high ones. A 12-bit machine's write is a LOCT-clear write to bank 0 | [O] | p50_aga_col (0 pixels differ) |
| A2 | BPLCON0 bit 4 (BPU3) with bits 14-12 clear selects eight bitplanes; BPL7PT/BPL8PT are `$0F8`-`$0FE`, BPL7DAT/BPL8DAT `$11C`/`$11E`; pointers are 21 bits wide in AGA (the high word registers keep bits 4-0) | [H] | HowToCode AGA page, amifb notes; Kickstart 3.1 draws its screen with them |
| A3 | Kickstart 3.1 leaves FMODE 0, BPLCON3 `$0C00` (border blank, bank 0, sprite resolution 140 ns), BPLCON4 `$0011` (sprite colour banks 16/16) | [O] | debug state at frame 700 |
| A4 | HAM8 (HAM with eight planes): the low two bits of the index are the command (00 load palette entry index >> 2, 01 modify blue, 10 modify red, 11 modify green), the top six bits replace the top six bits of the component; BPLAM (BPLCON4 bits 15-8) is XORed with the index. Dual playfield with eight planes: playfield 2 colours start at base 8 for the default PF2OF (table 0, 2, 4, 8, 16, 32, 64, 128) | [H?] | amifb notes; not yet compared in PUAE |
| A5 | ECS/AGA big blit: BLTSIZV (`$05C`, 15 bits, 0 means 32768) then BLTSIZH (`$05E`, 11 bits, 0 means 2048) starts the blit; the old BLTSIZE (`$058`) still works | [H] | HRM ECS notes; Kickstart 3.1 uses both |
| A6 | The 68EC020 address bus is 24 bits; 68020-only integer instructions (MULx.L with 64-bit result, DIVx.L with 64-bit dividend, the eight bit-field instructions in registers and memory, EXTB.L, scaled indexing) give PUAE's results on 600 random cases (`gen_cpu020_probe.py`, seeds 1-7) | [O] | p51_cpu020 |
| A7 | In the reference's A1200 (PUAE, Kickstart 3.1) a test program's bitplane pointers set by the CPU or the Copper keep running from frame to frame after the first displayed frame (8000 bytes a frame for 200 lines of 40 bytes); only the first frame shows the data at the pointer written. The Copper restarts its list every frame (colour at the top of the frame) | [O] | p53-p58, `docs/questions.md` "A1200 screen"; unexplained, ours reloads the pointers as the hardware does |
| A8 | The Kickstart 3.1 insert-disk screen after 700 frames is not equal to the reference's here (S1 of `amiga-1200.manifest.toml`, known gap) | [O] | `docs/questions.md` |
| D4 | On the A1200 the canvas columns past the end of a raster line (x + 218 >= 908) show the first colour clocks of the next raster line; on the OCS/ECS machines they wrap on the same line (D1) | [O] | KS 3.1 screen comparison, `machine.rs` `frame()` |
| V18 | A line fetches blocks of eight colour clocks from DDFSTRT up to and including the first block that starts at or after DDFSTOP, in lores and hires: words a plane = 2 (lores 1) x (ceil((DDFSTOP - DDFSTRT) / 8) + 1), so it depends only on the span. Measured as bytes a row of a four-plane screen in PUAE (KS 1.3): hires 38-D0 80, 38-D4 84, 3C-D0 80, 3C-D4 80, 40-D0 76, 40-D4 80, 40-D8 80, 44-D0 76, 48-D0 72, 48-D4 76; lores 38-D0 40, 38-D4 42, 3C-D0 40, 3C-D4 40, 40-D0 38 | [O] | p40_h38, p61_h40, p7_*/p8_* sweeps |
| V19 | DIWHIGH ($1E4, ECS and AGA): once written it gives V10-V8 of the window's start (bits 2-0) and stop (bits 10-8) and H8 of the start (bit 5) and stop (bit 13); a write of DIWSTRT or DIWSTOP drops it and the OCS rules apply again (V8 of the start 0, of the stop the inverse of V7). Kickstart 3.1 blanks the window with DIWSTRT $0181, DIWSTOP $0281, DIWHIGH $2000 (lines 1-2) and sets the real window at line 97, so with the OCS rule (stop line 258) bitplane DMA ran on lines 97 and 98 with stale pointers and the picture was displaced | [O] (A1200 KS 3.1 screen, 15719 -> 4338 pixels differ) | `docs/questions.md` |
| B3 | BLTCON0L ($05A, ECS and AGA): a write sets bits 7-0 of BLTCON0 (the minterm) and leaves the channel enables and the shift. Kickstart 3.1's text routine writes each plane's minterm this way (byte write to $DFF05B) before every BLTSIZH; without it all planes got the first plane's minterm (pen 0) and the version text was invisible | [H] (ECS register list), [O] (A1200 screen: text appears) | `docs/questions.md` |
| A9 | AGA FMODE ($1FC) bits 1-0: each plane fetches 1, 2 or 4 words at once (0 = 16 bits, 1 and 2 = 32, 3 = 64). A fetch group lasts as long as its pixels (lores 8 colour clocks a word, hires 4); a block is a group, or two groups in hires at 16 bits, at least 8 colour clocks; blocks run from DDFSTRT through the first block that starts at or after DDFSTOP (V18). The planes' slots are in the first 8 (lores) or 4 (hires) colour clocks of the group, and the words are consecutive in memory. Where the picture starts: fact A13. Not modelled: pointer alignment | [O] Workbench 3.0 on the A1200: hires, FMODE 3, DDF $38-$D8, BPL1MOD 72 over 160-byte rows = 88 bytes fetched; 0 of 206640 pixels differ from the reference | `agnus/tests/fmode.rs`, `denise/tests/modes.rs` |
| A10 | AGA FMODE bits 3-2 (SPAGEM, SPR32): sprites are 16 pixels wide (00), 32 (01, 10) or 64 (11). The data of a line is the A words (SPRxDATA, 1, 2 or 4 words, leftmost 16 pixels first) then the B words; the control block (SPRxPOS, SPRxCTL, zero padding) is as long as a line, 2, 4 or 8 words. A wide sprite shows its words left to right from HSTART, like a 16-bit one. [O] against PUAE, probes `p70_wide1/2/4` (`gen_sprite_probe.py --wide N`): rows from the start to the end of the sprite, 0 pixels differ. The reference never fetches the next control block of a 32 or 64-bit sprite: it keeps reading data lines past VSTOP (a chained sprite shows at once, VSTART ignored; the next sprites' lists are drawn as data 64 or 32 lines later). The hardware does not do that, so this machine reads the control block at VSTOP as for 16-bit sprites; the rows past VSTOP are not compared. Scan doubling (FMODE bits 15-14) and the sprite pointer alignment are not modelled. |
| A11 | FMODE bits 15-14 (BSCAN2, SSCAN2) are not modelled. On a 15 kHz screen the bitplane picture is identical with either or both set, with and without a modulo (`p80_scan_*`, `p80_scanmod_*`: 0 pixels differ); SSCAN2 (bit 14) changes nothing in a sprite probe either; BSCAN2 (bit 15) adds a pair of lit columns near x 584 and 616 to a sprite probe that is not explained | [O] |
| A13 | AGA BPLCON1: bits 3-0 (odd planes) and 7-4 (even) are the low scroll in lores pixels, bits 9-8 and 13-12 half and quarter lores pixels, bits 11-10 and 15-14 steps of 16 and 32 lores pixels. With a wide fetch the picture starts at the scroll value modulo the fetch width, whatever DDFSTRT is | [O] `cd32_scroll_check.py`: 22 screens (FMODE 0, 1, 3; lores, hires, super-hires; 1 to 8 planes) x 12 scroll values, 0 of 276 starts differ | `denise/tests/aga.rs` |
| A14 | The planes that can be fetched are the slots of a fetch group: lores 8, hires 4 x the width in words, super-hires 2 x the width, never more than 8 | [O] the same check | `agnus/src/bitplane.rs` |
| A15 | AGA sprites. Colours: BPLCON4 bits 7-4 (ESPRM) are the high four bits of the palette entry of the even sprites, bits 3-0 (OSPRM) of the odd ones and of attached pairs. Pixel size: BPLCON3 bits 7-6: 00 a lores pixel (half of one on a super-hires screen), 01 a lores pixel, 10 half, 11 a quarter. SPRxCTL bits 4 and 3 move the sprite by a half and a quarter lores pixel | [O] `cd32_sprite_check.py`: 27 settings on lores, hires and super-hires screens, 0 of 81 lines differ. Without it Dangerous Streets' title line was red, not yellow | `denise/tests/aga.rs` |

## 68EC020 timing (CT; A1200, PUAE `puae_cpu_compatibility=exact`, Kickstart 3.1 40.68)

`scenarios/gen_speed_probe.py` / `speed_check.py`: 14 MHz clocks per `body; dbf` iteration, each case started at raster line $40. Places are code/data memory and the instruction cache; "fast" is Zorro fast RAM at $200000. A second run gave the same numbers within 1 %.

**CT1** [O] DMA off

| body | chip/chip off | chip/chip on | fast/chip off | fast/fast off | fast/fast on | fast/rom on |
|---|---|---|---|---|---|---|
| empty | 28.4 | 4.1 | 14.1 | 14.1 | 4.1 | 4.1 |
| add.l x8 | 84.7 | 21.1 | 31.1 | 31.1 | 21.1 | 21.1 |
| move.w read | 40.4 | 8.5 | 24.5 | 19.2 | 6.2 | 6.2 |
| move.l read | 40.7 | 8.5 | 24.5 | 19.2 | 6.2 | 6.2 |
| move.l write | 40.7 | 8.5 | 28.1 | 20.2 | 6.2 | 6.2 |
| move.l read x4 | 77.5 | 33.4 | 56.8 | 32.6 | 15.6 | 15.6 |
| mulu.w | 60.5 | 26.3 | 37.2 | 37.2 | 26.2 | 26.2 |
| divu.w | 76.2 | 40.3 | 51.2 | 51.2 | 40.2 | 40.2 |
| lsl.l #8 | 40.7 | 6.3 | 17.2 | 17.2 | 6.2 | 6.2 |
| bra.s | 72.6 | 6.3 | 29.0 | 29.0 | 6.2 | 6.2 |
| tst + bne not taken | 40.7 | 8.4 | 18.4 | 18.4 | 8.4 | 8.4 |
| movem.l 6 regs | 92.9 | 48.7 | 68.1 | 36.2 | 23.2 | 23.2 |
| bfextu | 44.7 | 8.5 | 28.1 | 21.2 | 8.2 | 8.2 |
| read + add.l | 52.7 | 8.8 | 28.1 | 20.4 | 8.4 | 8.4 |
| muls.l | 36.6 | 8.3 | 18.2 | 18.2 | 8.2 | 8.2 |
| divs.l | 48.4 | 8.3 | 18.2 | 18.2 | 8.2 | 8.2 |
| lsl.l d1 | 36.3 | 6.2 | 17.2 | 17.2 | 6.2 | 6.2 |
| cia read | 80.0 | 40.0 | 60.0 | 60.0 | 40.0 | 40.0 |
| cia read x2 | 105.4 | 80.0 | 100.0 | 100.0 | 80.0 | 80.0 |

**CT2** [O] bitplane DMA, lores 8 planes (BPLCON0 $0210, DDF $38-$D0)

| body | chip/chip off | chip/chip on | fast/chip off | fast/fast off | fast/fast on | fast/rom on |
|---|---|---|---|---|---|---|
| empty | 96.6 | 4.1 | 14.1 | 14.1 | 4.1 | 4.1 |
| add.l x8 | 226.5 | 21.3 | 31.1 | 31.1 | 21.1 | 21.1 |
| move.w read | 116.6 | 28.6 | 82.6 | 19.2 | 6.2 | 6.2 |
| move.l read | 116.5 | 28.5 | 82.6 | 19.2 | 6.2 | 6.2 |
| move.l write | 116.5 | 28.5 | 90.8 | 20.2 | 6.2 | 6.2 |
| move.l read x4 | 199.8 | 109.0 | 130.4 | 32.6 | 15.6 | 15.6 |
| mulu.w | 141.6 | 26.3 | 37.2 | 37.2 | 26.2 | 26.2 |
| divu.w | 175.8 | 40.4 | 51.2 | 51.2 | 40.2 | 40.2 |
| lsl.l #8 | 116.6 | 6.3 | 17.2 | 17.2 | 6.2 | 6.2 |
| bra.s | 185.2 | 6.3 | 29.2 | 29.2 | 6.2 | 6.2 |
| tst + bne not taken | 116.6 | 8.6 | 18.4 | 18.4 | 8.4 | 8.4 |
| movem.l 6 regs | 244.2 | 124.2 | 166.6 | 36.2 | 23.2 | 23.2 |
| bfextu | 120.2 | 28.6 | 90.8 | 21.2 | 8.2 | 8.2 |
| read + add.l | 128.8 | 29.5 | 90.8 | 20.4 | 8.4 | 8.4 |
| muls.l | 112.1 | 8.6 | 18.2 | 18.2 | 8.2 | 8.2 |
| divs.l | 124.1 | 8.6 | 18.2 | 18.2 | 8.2 | 8.2 |
| lsl.l d1 | 112.0 | 6.3 | 17.2 | 17.2 | 6.2 | 6.2 |
| cia read | 196.6 | 40.0 | 60.0 | 60.0 | 40.0 | 40.0 |
| cia read x2 | 262.6 | 80.3 | 100.0 | 100.0 | 80.0 | 80.0 |

**CT3** [O] bitplane DMA, hires 4 planes (BPLCON0 $C200, DDF $3C-$D4)

| body | chip/chip off | chip/chip on | fast/chip off | fast/fast off | fast/fast on | fast/rom on |
|---|---|---|---|---|---|---|
| empty | 96.2 | 4.1 | 14.1 | 14.1 | 4.1 | 4.1 |
| add.l x8 | 226.5 | 21.3 | 31.1 | 31.1 | 21.1 | 21.1 |
| move.w read | 116.2 | 28.2 | 82.6 | 19.2 | 6.2 | 6.2 |
| move.l read | 115.8 | 28.2 | 82.6 | 19.2 | 6.2 | 6.2 |
| move.l write | 115.8 | 28.2 | 90.8 | 20.2 | 6.2 | 6.2 |
| move.l read x4 | 201.5 | 109.0 | 130.4 | 32.6 | 15.6 | 15.6 |
| mulu.w | 141.2 | 26.3 | 37.2 | 37.2 | 26.2 | 26.2 |
| divu.w | 176.1 | 40.4 | 51.2 | 51.2 | 40.2 | 40.2 |
| lsl.l #8 | 116.2 | 6.3 | 17.2 | 17.2 | 6.2 | 6.2 |
| bra.s | 185.2 | 6.3 | 29.2 | 29.2 | 6.2 | 6.2 |
| tst + bne not taken | 116.2 | 8.6 | 18.4 | 18.4 | 8.4 | 8.4 |
| movem.l 6 regs | 244.2 | 124.2 | 166.6 | 36.2 | 23.2 | 23.2 |
| bfextu | 120.2 | 28.6 | 90.8 | 21.2 | 8.2 | 8.2 |
| read + add.l | 128.8 | 29.5 | 90.8 | 20.4 | 8.4 | 8.4 |
| muls.l | 112.1 | 8.3 | 18.2 | 18.2 | 8.2 | 8.2 |
| divs.l | 124.1 | 8.3 | 18.2 | 18.2 | 8.2 | 8.2 |
| lsl.l d1 | 112.0 | 6.3 | 17.2 | 17.2 | 6.2 | 6.2 |
| cia read | 196.6 | 40.0 | 60.0 | 60.0 | 40.0 | 40.0 |
| cia read x2 | 261.3 | 80.3 | 100.0 | 100.0 | 80.0 | 80.0 |

**CT4, the costs used** (`[O]`: fitted to CT1-CT3 with `speed_check.py --dma all`, all 342 cases within 20 %; the `fast/rom on` place reads its data from the
ROM and the reference's numbers there equal fast RAM's): a longword access takes 3 clocks in fast RAM, 4 in ROM, 8 in chip or slow RAM, twice that when it
straddles a longword; custom registers 8 for a byte or word, 16 for a longword (CIAs: CT6). In `rc-m68k` (`timing.rs`): a taken branch with the cache off
fetches 3 more longwords; half the length of a data access, at most 4 clocks, of the following instructions' work runs under it; DBcc taken 4 (expired 6), MULU/MULS.W 22,
DIVU/DIVS.W 36, MULx.L and DIVx.L 4 (as the reference has them; the real chip takes far longer), bit fields 6 (alongside their own read), MOVE and MOVEM with a memory operand nothing beyond their accesses, and (rc-m68k 0.4.3, 2026-12-22) so do arithmetic, logic, TST, CLR,
NEG, NOT, ADDQ and SUBQ with an (An), (An)+ or -(An) operand (timed loops against PUAE; NOT.W (An) is still 24 % slow); everything else 2.
These are a fit to some twenty loops, not the manual's tables: an instruction no probe ran costs 2.

**CT5, chip bus waits** (`[O]`, CT2 and CT3): a chip RAM, slow RAM or custom register access first waits for a colour clock DMA leaves free, never more
than a line. The model marks each colour clock the bitplanes, sprites, disk, audio or Copper fetched in, and every one while a blit with BLTPRI runs; the
CPU looks at the line before the one being run (the machine advances the chip set after each instruction, so the current line is not known). A blit without
BLTPRI makes the CPU wait only when it uses every cycle (fact T12).

**CT6, CIA accesses** (`[O]`, the `cia read` rows): a CIA byte or word access ends on an E clock edge (every 20 68EC020 clocks) at least 30 clocks after
it starts; a longword takes 40 more. The 30 is a fit: any value from 29 to 38 meets the cached loops.

**CT8, the moment of a register read** (`[O]`): the 68EC020 reads a custom register at the end of its read cycle, so a request raised earlier in the same
instruction shows in INTREQR. Alien Breed 3D (CD32) polls INTREQR and hangs without it (`amiga/tests/cd32.rs`).

## A500 chip bus contention (2026-12-23, #126)

`scenarios/slot_check.py` (Kickstart 1.3, PUAE `A500`): `body; dbf` loops timed with CIA-A timer A, in 68000 clocks an iteration. The model
here has no wait states on the A500; 88 of 169 cases are within 5 % of the reference. All numbers are the reference's `[O]`.

| # | Observation |
|---|---|
| CW1 | With DMA off, chip, slow and fast RAM and custom registers cost what the 68000 takes without waits (the model agrees) |
| CW2 | Fast RAM is never slowed, by bitplanes or by a blit. Custom registers are slowed like chip RAM, also when the code runs in fast RAM (`move.w $dff002`: 26 off, 27-30 under lores 4-6 planes, 73 under hires 4) |
| CW3 | Slow RAM (`$C00000`) behaves exactly as chip RAM in every case measured |
| CW4 | Bitplane DMA, code and data in chip RAM, against DMA off: lores 4 planes +4 %, 5 planes +23 %, 6 planes +52 %, hires 4 planes 2.4 times (`nop x8` 42.1, 43.7, 51.6, 63.8, 102.0). Loops that spend their time in internal cycles lose less (`mulu.w` +15 % at 6 planes). The loops start at line $40 and run inside the display window |
| CW5 | A blit using only D, without BLTPRI, costs the processor 6 %; A to D and ABCD 2.4 times (`nop x8` 42.1 to 102.5), `mulu.w` 35 % |
| CW6 | With BLTPRI and a blit that uses every cycle (A to D), the instruction after the write to BLTSIZE is not reached before the blit ends; a D-only blit with BLTPRI costs the same as without |
| CW7 | A line blit of 16, 64, 256 and 1000 pixels is busy for about 180, 570, 2140 and 8210 clocks, the start and the `btst` poll loop from fast RAM included; the model is within 6 % (190, 580, 2110, 8050) |

Since 2026-12-23 the model follows CW1-CW6 (A500 and A500 Plus, `accurate` mode): an access to chip RAM, slow RAM or a custom register waits for
a colour clock DMA leaves free, and the blitter takes one cycle for each enabled channel out of the per-word count of T3 (a line pixel: two of four).
A cycle it cannot take (display DMA has it, or the processor has waited three colour clocks and BLTPRI is clear) makes the blit end one later.
168 of the 169 cases of `slot_check.py` are within 5 % (`line 16 pixels` is one timer step off). With the processor's poll of DMACONR now waiting
for its slot, p66 needs 8 clocks, not 4, on top of T3 for a blit with no free cycle (A with C or D); 42 of its 48 edges equal the reference's and 6
are one 4-clock step early.

## CD32 (AK Akiko and the drive, CP the pads; 2026-12-24, #131)

[O] here is what the reference core or the console's own ROM driver (40.60) shows; the packet logs are `scenarios/cd32_trace.py` and the `cd32-probe` example.

| Id | Fact | Label and source |
|---|---|---|
| AK1 | Akiko answers at `$B80000-$B87FFF`, repeating every 64 bytes; register `$00` reads `$C0CACAFE` | [O] |
| AK2 | `$04` is the interrupt request register (read only), `$08` the enable (mirror at `$0C`). Bits: 31 subcode, 30 always set, 29 answer bytes waiting, 28 the receive index equals its compare value, 27 the transmit index equals its end (both levels), 26 a sector arrived (acknowledged by any write to `$20`), 25 overflow (never seen) | [O] |
| AK3 | `$24` control: bit 31 subcode, 26 sector DMA, 23 the chunky-to-planar flag; the ROM driver writes `$79000000` | [O] |
| AK4 | `$10` the sector slots' base (64 KiB aligned, 16 slots of 4096 bytes); `$14` the ring page (1024 aligned: +0 receive, +$100 subcode, +$200 transmit); `$18` subcode offset, `$19` transmit index, `$1A` receive index, `$1D` transmit end, `$1F` receive compare; `$20` (word) the free slots, a write ORs in; `$28` the last byte. Commands 0-10 are 1, 2, 1, 1, 12, 2, 1, 1, 4, 1, 4 bytes long without the checksum; all bytes add up to `$FF` | [O] |
| AK5 | An answer comes 2-3 scan lines after its command, and a waiting answer blocks the next command. 2 pause `x2 01`; 3 go on `x3 01`; 4 play or read `00`, `02`, `42` (no disc `01`); 5 the light, no answer; 6 the Q subcode (16 bytes); 7 `01 "CHINON  O-658-2 24"`. The door reports `0a 01` or `0a 00` at power-on, again after the first command 7, and when the disc changes. The reference's link stands still while `$24` bit 26 is set, ours does not. The answers `x5 89`, `05 89`, `x5 81`, `10 ef` were seen and are not modelled | [O] |
| AK6 | The contents list comes as packets `06 0a 00 ctl 00 point 99 24 FF 00 PM PS PF 00 00 ck`, each three times: A0, the tracks, A1, A2; ctl 41 is data, 01 audio | [O] |
| AK7 | A sector goes to the highest free slot: 2352 bytes whose first long is a running number (5 bits); it waits for a free slot and for control bit 26. Command 4 byte 7: `$80` data, `$03` lead-in, `$04`/`$08` scan (4 sectors a sector here, [H?]); byte 8 bit 6 asks for double speed | [O] |
| AK8 | Chunky to planar at `$38`: 8 long writes, then 8 long reads, which repeat | [O] |
| AK9 | The save memory port `$30`: bit 31 clock, 30 data, 15 and 14 their directions; the chip answers as a 24C08 (1 KiB, 16-byte pages) | [O] |
| AK10 | A subcode block is 96 bytes with Q in bit 6, then `FF FF 00 00`; blocks go to the two halves (+0, +128) in turn | [O] |
| AK11 | CIA-A port A bit 0 low mutes the CD's sound; the ROM overlay goes away for good at its first low level | [O]; the overlay [H?] |
| AK12 | The extended ROM is at `$E00000`, repeated at `$A80000` and `$B00000-$B7FFFF` | [O] |
| AK13 | A long read from ROM costs 6 clocks (4 on the A1200) | [O] |
| AK14 | The time the drive takes to find a sector: not modelled. In the reference a read's first sector comes 2 to 34 frames after the command with no rule found (4 frames for a jump of 102 613 sectors, 6 for one of 291), so games that make many short reads are ahead here (Simon the Sorcerer by 260 frames at its title). The real drive's times: SKIPPED (hardware-only) | [H?] |
| CP1 | A pad sends its buttons when pin 5 is low; with pin 5 high it is a two-button joystick (red pin 6, blue pin 9) | [O], [H] the gamepad page in `sources.md` |
| CP2 | A rising edge on pin 6 moves to the next button; pin 9 low means pressed | [O], [H] |
| CP3 | The order is blue, red, yellow, green, forward, reverse, play, then one 1 and zeros | [O], [H] |
| CP4 | The ROM drives pin 9 high through POTGO while it reads, and a pressed button still pulls it low (fact I11) | [O] |
