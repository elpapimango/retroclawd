# Timing probes

68000 programs that measure the ST's timing from the inside; `../docs/timing-oracle.md` says how they are built, run in
Hatari and compared. `build.sh` builds `software/scenarios/timing/pNN.st` (not committed; `p22` also needs the blank disk
`blank-hd.img` it makes) with the tools of `rctools` (`rcasm`, `rcdisk`). The numbers follow the order the probes
were written in; the Phase 3 plan's table is indicative only (its P03, P05, P08 and P11 to P13 slots were folded into
others or renumbered, see the ledger in the plan's workspace and `docs/hardware-facts.md`, "Timing (Phase 3)").

| Probe | Measures | Result (bytes), VBLs | Test in `tests/timing_probes.rs` | Manifest |
|---|---|---|---|---|
| P01 `p01_smoke` | the harness: constant bytes in RAM | 16, 600 | `p01_*` | P01 |
| P02 `gen_p02.py` | instruction timing and interrupt placement: 48 loop variants, one per frame, the counts of a loop between HBLs | 4 + 48 x 128 | `p02_*` (the mean) | P02 (gap) |
| P04 `p04_video_counter` | the video address counter along a line | | `p04_*` | P04 (gap) |
| P06 `p06_mfp_timer` | MFP timer data register reads after a control write | | `p06_*` | P06 (gap) |
| P07 `p07_palette_strip` | a palette write at every clock of a line | | S12 (picture) | S12 |
| P09, P10, P11 `gen_p09.py` | left border (resolution), right border (sync), control: two writes swept along a line, the video counter after | 4 + 128 x 4 | `p09_and_p10_*` | P09, P10 (gaps) |
| P12, P13 `gen_p12.py` | top and bottom border: a 60 Hz line swept down the frame, and its control | 4 + 256 x 7 | `p12_*` | P12 (gap) |
| P14 `p14_mono_frame` | the mono frame: loops with the HBL masked, HBLs per frame | 66, 700 | `p14_*` | P14 (gap) |
| P15 `p15_mono_counter` | the video counter at every HBL of a mono frame | 4 + 501 x 3, 700 | `p15_*` | |
| P16 `p16_dma_stall` | a counted loop while nine sectors are read by DMA: the stall per burst | 4 + 30 x 8, 700 | `p16_*` | P16 (gap) |
| P17 `p17_floppy_rotation` | the index pulse and the header pitch | 196, 800 | `p17_*` | P17 |
| P18 `gen_p18.py` | what an access to each of 12 registers (and 4 ACIA alignments) costs | 196, 800 | `p18_*` | P18 (gap) |
| P19 `p19_floppy_step` | 20-track seeks at the four step rates | 24, 800 | `p19_*` | P19 |
| P46 `gen_p46.py` | 32 one-track seeks at 2 ms started at every phase of the disk | 68, 800 | — | P46 |
| P47 `gen_p47.py` | 48 keyboard interrogations at 36-clock steps of start phase | 100, 900 | — | evidence on P20 |
| P48 `gen_p48.py` | the index pulses from a motor start | 72, 1200 | — | P48 |
| P20 `p20_ikbd_latency` | the keyboard controller's answer latencies and byte spacing for 12 commands | 484, 3000 | `p20_*` | P20 |
| P21 `p21_mfp_serial_tx` | the MFP transmitter's byte time at 9600 and 1200 baud | 68, 1500 | `p21_*` | P21 (gap) |
| P22 `p22_acsi_timing` | ACSI commands: completion at once, the DMA address after (blank disk on target 0) | 36, 1500 | `p22_*` | P22 (gap) |
| P23 `p23_boot_time` | TOS's 200 Hz counter when the floppy boot reaches the body | 52, 600 | `p23_*` | |
| P24 `p24_floppy_turnaround` | eight single-sector reads in a row for twelve pauses | 52, 2500 | `p24_*` | |
| P25 `p25_floppy_ids` | the spacing of consecutive headers (Read Address) | 132, 1500 | `p25_report` | |
| P26 `p26_floppy_spinup` | the first command after idle times of 0.25 to 5 s | 44, 3000 | `p26_*` | |

`known-gap` rows say in the manifest what differs and where the evidence is: the probes' exact byte equality is the
manifest's comparison, the tests next to it check the property each probe is about.

## Phase 4 probes (STE and Mega ST; run with `--machine ste|megast`, goldens in `atari-ste/timing/`)

| Probe | Measures | Result (bytes), VBLs | Test in `tests/timing_probes.rs` |
|---|---|---|---|
| P27 `gen_p27.py` | the STE Shifter registers: read-back, masks, palette, the video counter written | | `p27_*` |
| P28 `gen_p28.py` | line offset and pixel scroll in the fetch: the counter's stride per line | | `p28_*` |
| P29 `gen_p29.py` | the DMA sound: register read-back, the counter at each rate in stereo and mono, a frame end (play once, loop), timer A counting the frame ends, GPIP line 7 | 4 + 48 + 11 x 192 + 1, 1500 | `p29_*` (counter within 16 bytes) |
| P30 `gen_p30.py` | the Microwire data register's shifting | 340, 800 | `p30_*` (known gap: the shift per read) |
| P41 `gen_p41.py` | the DMA sound's byte rate over 6 million clocks at each rate | 4 + 5 x 4, 600 | `p41_*` |
| P35 `gen_p35.py` | the resolution register written once on a line at a clock that moves 4 clocks a line (medium at the start and low after, or low and medium after); the picture (S20) | screenshot, 700 | `p35_*` |
| P45 `gen_p35.py` | a medium segment whose start or end moves along the line; the picture (S21) | screenshot, 700 | `p45_*` |
| P31 `gen_p31.py` (`scan_p31.py` finds the answering addresses) | the enhanced ports at rest and after writes | 4 + 4 x 22, 600 | `p31_*` |
| P32 `gen_p32.py` (`scan_p32.py` scans the area; Mega ST, EmuTOS 192K, goldens in `atari-megast/timing/`) | the clock registers in both banks and the mode register | 4 + 2 x 48 + 16, 600 | `p32_*` (the registers Hatari does not take from the host) |
| P33 `gen_p33.py` | the Blitter for 174 settings: HOP x OP, end masks, skew with FXSR/NFSR, backwards, increments, halftone line, smudge, overlap; a checksum of the area and the registers after | 4 + 174 x 20, 1500 | `p33_*` |
| P34 `gen_p34.py` | a counted loop's iterations per frame and the Blitter's control byte and GPIP while six blits run (HOG set and clear) | 4 + 105 x 8, 700 | `p34_*` (loops within 0.2 %, busy frames, control byte) |
| P36 `gen_p36.py` | what an access to each STE register costs | 208, 1000 | `p36_*` |
| P37 `gen_p37.py` | the Blitter's skew with FXSR and NFSR, raw destination words | 4 + 64 x 80, 1500 | `p37_*` |
| P38 `gen_p38.py` | end masks together with the skew flags, raw | 4 + 27 x 80, 1500 | `p38_*` |
| P39 `gen_p39.py` | blits right to left (negative x increments), raw | 4 + 18 x 80, 1500 | `p39_*` |
| P40 `gen_p40.py` | a restart with the Y count at zero (EmuTOS's `TAS`), a written zero Y or X count | 4 + 5 x 10, 1500 | `p40_*` |
| P50 `gen_p50.py` | the STE DMA sound counter's low byte read 240 times (about 16 clocks apart) after a start, in the eight modes: when and by how much the counter steps | 1924, 600 | none (a study for P29/P41) | none |
| P51 `gen_p51.py` | Read Sector 1 then 2, counting to the first DMA burst and to INTRQ, then a Read Address: where a Read Sector ends against its data and the next header | 100, 600 | none (a study for P17: Hatari raises INTRQ 1024 clocks after the CRC; the command-to-burst count is still 8 loops of 32 above Hatari's 776-783) | none |
| P52 `gen_p52.py` | P34's shared blit four times with 0, 16, 64, 256 NOP/DBRA turns in the VBL handler | 556, 400 | none (a study for P34: Hatari identical over 10 runs; ours 0.7, 0.7, 1.8, 4.2 loops a frame low; without the Blitter the same as Hatari) | none |
| P53 `gen_p53.py` | the same with 128 copies of NOP, MULU, LSL.L #8 or MOVE.L (An) in the VBL handler | 684, 420 | none (a study for P34: beyond the plain handler ours is 0.85, 1.4, 0.5, 1.35 loops a frame low; Hatari counts bus accesses, not time, toward the CPU's turn, but the residue follows neither) | none |

`gen_p33.py` holds the shared program (`source(cases, raw, name)`); `gen_p37` to `gen_p39` change the case list and ask for a
raw dump of 40 destination words from a word offset.
