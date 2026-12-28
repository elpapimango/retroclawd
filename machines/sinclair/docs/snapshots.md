# Snapshot files beyond `.z80`, `.sna` and `.szx` (issue 103)

Code: `crates/machines/zx-spectrum/src/snapshot_files.rs`. Loading only. Tags: `[H]` a document, `[O]` a file ZEsarUX 13.0 wrote, `[?]` a decision.

- **S1 [H][O]** `.sp`: a 38-byte header (`SP`, length, start, BC DE HL AF IX IY BC' DE' HL' AF', R, I, SP, PC, 0, border, 0, status word) and then the memory.
  comp.sys.sinclair FAQ, https://oldwww.nvg.ntnu.no/sinclair/faq/fileform.html. The place of the memory and the total of 49190 bytes are ZEsarUX's.
- **S2 [H]** Status: bit 0 IFF1, bit 1 mode 2 (else 1), bit 2 IFF2, bit 3 mode 0 whatever bit 1 says. Bit 4, an interrupt waiting, is not used `[?]`.
  Memory below `0x4000` in a longer file is left out `[?]`: the machine keeps its own ROM.
- **S3 [H]** A +D or DISCiPLE disk (`.mgt`, sides alternating; `.img`, side 0 first): the directory is tracks 0-3 of side 0, 80 entries of 256 bytes.
  A file is a chain of sectors of 510 bytes plus the next track (bit 7 the side) and sector.
- **S4 [H]** Type 5 is a 48K snapshot, 49152 bytes from `0x4000`. Type 9 is a 128K one: the value of port `0x7FFD`, then banks 0 to 7.
- **S5 [H]** Entry bytes 220-241 hold IY IX DE' BC' HL' AF' DE BC HL I SP (I in the high byte). On the stack are R (high byte), AF and PC, so the real SP is 6 more.
  IFF2 is the P/V bit of the byte below R.
  I of `0x00` or `0x3F` means interrupt mode 1, any other mode 2.
- **S6 [?]** The border is not in the file: white. `--snapshot disk.mgt` loads the first snapshot, `--snapshot-file NAME` another.

Checked with a file ZEsarUX wrote (S1) and disks built in the tests from the document (S3-S5); no disk with a snapshot made by G+DOS was at hand.

## Not done

No byte-level document was found for `.snp`, `.zxs`, `.ltp`, `.sta`, `.spc` or `.S`, and no installed emulator writes one. The level data of an `.slt` file is not
read.
