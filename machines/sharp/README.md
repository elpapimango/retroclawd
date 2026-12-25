# Sharp X68000 and X68030

`rcd sharp-x68000 --firmware auto --disk game.dim` starts a floppy; `--disk-b` is the second drive. Ids: `sharp-x68000` (`x68000`, `x68k`) and
`sharp-x68030` (`x68030`).

| | X68000 | X68030 |
|---|---|---|
| Processor | 68000, 10 MHz (`--clock 16`: the XVI's 16.67 MHz) | 68EC030, 25 MHz |
| Memory | `--ram 1` to `12` MiB, 4 by default | the same |
| ROM | IPL 1.0 (1.1 with `--clock 16`; the Compact's 1.2 works too), character generator | IPL 1.3, the same character generator |
| Disks | `.xdf` `.hdm` `.2hd` `.dim` `.d88` | the same; Human68k 3 only |

The settings the machine keeps in its battery-backed memory are in `saves/<machine>.sram`; `--sram-file none` keeps nothing.

Mouse, two joysticks with two buttons, and the whole keyboard work; the keys a PC does not have are on Ctrl combinations (the end of
`retroclawd.example.toml` lists them). What is missing: `docs/x68000-gaps.md`.
