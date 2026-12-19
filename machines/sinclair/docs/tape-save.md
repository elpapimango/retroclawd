# ZX Spectrum tape saving through MIC (issue 103, 2026-12-19)

`SAVE` writes the cassette output line: bit 3 (MIC) of every write to a port with A0 low (port `0xFE`). The machine records
its edges as timed pulses and writes them as a `.tzx` (Pulse Sequence and Pause blocks, `zx_tape::write_tzx`) or `.voc`
(`write_voc`, 44.1 kHz). A literal pulse capture: it replays with any loader, not only the ROM's.

- **M1 [H]** MIC is bit 3 of a write to a port with A0 low; EAR/speaker is bit 4 (World of Spectrum, "Port 0xFE"). Only
  bit 3's edges are recorded; border and speaker writes that leave it alone record nothing.
- **M2** The time base is the machine's own count of executed T-states, read at the start of the instruction that wrote
  (`ZxSpectrum::total_tstates`, set into the bus before each step). Every edge of one kind lands at the same point of its
  instruction, so widths are the loop times the loader's code has. The bus's `advance_tstates` is not used: it leaves out an
  instruction's internal cycles (a `DJNZ` loop came out at 0.55 of its real width). Widths are converted to `zx_tape`'s
  3.5469 MHz clock with the remainder carried, so a long recording does not drift.
- **M3 [?]** Decision: there is no motor relay a program can see, so the recording starts at the first edge (the idle stretch
  before it is not tape), and a level held longer than about one second (3.5 million T-states) is cut to that length: the
  program has finished saving and the line sits there.
- **M4 [?]** Decision: recording stops growing at 4 million pulses (a 48K `SAVE` is about a million).
- **M5** A reset forgets the recording. A saved state does not carry it (same as the CPC and the ZX81).

Use: `--tape-save x.tzx` (writes at exit), the `save_tape` hotkey (proposes `.tzx`), or `save_tape=FILE.tzx` in a script. The
host takes `.tzx` and `.voc` here; `.cdt` is a CPC name for the same TZX data.

Checked by unit tests (`tape_recorder.rs`, `tape_save_tests`) and on the real 128K ROM: a BASIC program `SAVE`d, the TZX
loaded back with the ROM's `LOAD ""` ("Program: hi", 0 OK). The first build used the bus's own T-state count, which leaves out an instruction's internal cycles and gave pulses at 0.55 of their real width; the machine's instruction clock is the time base now (M2).
