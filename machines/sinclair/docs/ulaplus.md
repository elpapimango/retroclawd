# ULAplus (issue 104)

Option `ulaplus` (all Spectrum models, off by default). Source of every rule: the ULAplus specification version 1.1 by
Andrew Owen, as copied on the Sinclair Wiki (https://sinclair.wiki.zxnet.co.uk/wiki/ULAplus, revision of 10 May 2020).
Checked by unit tests only: no ULAplus program was run, and no reference emulator was driven.

- **U1 [H]** Ports: `0xBF3B` register select (write only), `0xFF3B` data (read and write). The page names only these two
  full addresses, so the whole 16-bit address is compared.
- **U2 [H]** Register byte: bits 7-6 group, bits 5-0 index. Group 0: palette entry 0-63. Group 1: mode register.
- **U3 [H]** Palette byte `GGGRRRBB`. Red and green widen from three bits by repeating the pattern (111 gives 255,
  100 gives 146, 011 gives 109). Blue has two bits; its missing low bit is the OR of the two, then it widens the same way.
- **U4 [H]** Mode register bit 0 switches the palette on, bit 1 the grayscale: a palette entry is then an intensity from 0 to 255. With the
  palette off, the specification only says the picture looks like a television with its colour turned off: the standard colours become
  their BT.601 luminance `[?]`. The register's sub-group (bits 0-5) sets the Timex mode when `timex_video` is on.
- **U5 [H]** Attribute decode: ink entry `(FLASH*2 + BRIGHT)*16 + INK`, paper entry `(FLASH*2 + BRIGHT)*16 + PAPER + 8`.
- **U6 [H]** Border colour `n` is the paper entry of the first table: entry `8 + n`.
- **U7 [?]** Decision: a read of `0xFF3B` returns what was written to the selected register (the page leaves it to the
  implementation); groups 2 and 3 read `0xFF` and ignore writes.
- **U8 [?]** Decision: with the palette on, FLASH only selects a table and does not swap ink and paper (the page does
  not say).
- **U9** A palette change in the middle of a frame shows from there on (`raster.md`).
- **U10** Save states carry the palette; a state saved before this change no longer loads (the field is at the end).
