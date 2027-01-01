# Credits

The hardware facts this board and its chips are written from (`machines/arcade/docs/hardware-facts.md`, V1-V58) were read in
MAME 0.289 (tag `mame0289`), all BSD-3-Clause. The facts are restated; no code is copied.

- `src/mame/atlus/cave.cpp`, `cave.h`, `cave_v.cpp`, `sprite013.cpp`, `sprite013.h` (copyright Luca Elia)
- `src/devices/video/tmap038.cpp`, `tmap038.h` (copyright Luca Elia, Paul Priest, David Haywood)
- `src/devices/sound/ymz280b.cpp`, `ymz280b.h` (copyright Aaron Giles)
- `src/devices/sound/ymopn.cpp`, `3rdparty/ymfm/src/ymfm_opn.cpp`, `ymfm_fm.ipp` (copyright Aaron Giles): the YM2203's
  clocks, timers and levels
- `src/devices/machine/eepromser.cpp`, `eepromser.h`, `gen_latch.cpp`, `watchdog.cpp`, `src/devices/cpu/m68000/m68000.cpp`,
  `src/emu/schedule.cpp`, `diexec.cpp`, `screen.cpp`, `sound.cpp`: when MAME does what, to
  explain differences of time

  Holders: Aaron Giles (`eepromser`, `watchdog`, `schedule`, `diexec`, `screen`, `sound`), Miodrag Milanovic (`gen_latch`),
  Olivier Galibert (`m68000`, `sound`).

Read in FinalBurn Neo (commit `a559778`, non-commercial licence, copyright Team FBNeo), to see where it differs; nothing is taken
from it: `src/burn/drv/cave/cave.cpp`, `cave.h`, `cave_tile.cpp`, `cave_sprite.cpp`, `d_dodonpachi.cpp`. Its output was compared.
