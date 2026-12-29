# Credits

The hardware facts this board is written from (`machines/arcade/docs/hardware-facts.md`, I1-I49) were read in MAME 0.289
(tag `mame0289`), all BSD-3-Clause. The facts are restated; no code is copied.

- `src/mame/irem/m72.cpp`, `m72.h`, `m72_v.cpp`, `m72_a.cpp`, `m72_a.h` (copyright Nicola Salmoria; protection information
  by Nao)
- `src/mame/irem/iremipt.h` (copyright Bryan McPhail, Nicola Salmoria)
- `src/mame/irem/irem_cpu.cpp`, `irem_cpu.h` (copyright Bryan McPhail): the decoding table of the protected V35, which is
  the content of the chip and cannot be had otherwise
- `src/devices/cpu/nec/` (copyright Bryan McPhail; `v25*` also Alex W. Jackson; `necdasm.cpp` Aaron Giles)
- `src/devices/cpu/mcs51/` (copyright Steve Ellenoff, Manuel Abadia, Couriersud)
- `src/devices/machine/pic8259.cpp`, `pic8259.h` (copyright Wilbert Pol), `mb8421.cpp`, `mb8421.h` (copyright hap, AJR),
  `rstbuf.cpp` (copyright AJR), `gen_latch.cpp` (copyright Miodrag Milanovic)
- `src/devices/video/bufsprite.h`, `src/emu/schedule.cpp`, `src/emu/screen.cpp` (copyright Aaron Giles)

From FinalBurn Neo only `src/burn/drv/irem/d_m72.cpp` was opened (commit `a559778`), to see which switch it has for one game;
nothing is taken from it. Its output was compared.
