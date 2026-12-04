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
