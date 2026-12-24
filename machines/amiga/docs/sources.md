# Sources

- **Amiga Hardware Reference Manual** (HRM), the HTML edition at http://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node0000.html: the primary source; cited by node number (hex), e.g. node 012E. Found 2026-12-03; the owner had no copy.
- https://amiga.resource.cx/ (owner's tip): an expansion-card and hardware database; it holds no chip register documentation (checked 2026-12-03), so it is a source for add-on hardware (the A590 and the like) only.
- PUAE libretro core (`RetroArch-Win64/cores/puae_libretro.dll`), a black box driven by `rctools/scripts/capture_amiga_puae.py`.
- CD32 (2026-12-24): the gamepad's shift register, http://mrdictionary.net/PSCD32 (the gamepad page and the diary of 2019-09); forum.amiga.org topic 51616 and eab.abime.net threads 81114 and 64225 (read as search summaries); https://github.com/vs-sr-dev/cd32-universe-doc. The CD32's own ROM 40.60 was disassembled for its CD, pad and save memory drivers. A search summary also showed a few lines derived from another emulator's comments; its source was not opened, and each such fact was established again from the ROM and probes.
