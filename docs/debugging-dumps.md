# Memory, register and register-write dumps (`rcdd`)

Every machine takes the same options. All of this is in `rcdd` only: the players (`rcd`, `rcda`, `rcdc`, `rcdh`) have none
of it. They run the same emulation code, so a problem seen in a player is looked into with `rcdd`.

Also `rcdd` only: the debugger commands (pause, stepping, breakpoints, disassembly, memory writes), the register printout
at the end of a headless run, `--capture-at`, the on-screen overlay and the emulation thread's diagnostic logs. In the code,
`MachineCommand::Debug` exists only when `adapter-api` is built with `debug`, so player code cannot call it; tests that
need it run with `cargo test --features debug`.

## The debug UI's commands beyond the dumps

Besides pause, stepping, breakpoints and watches, the debug UI takes (these came from the removed `debug-zrcp`):

| Request | Does |
|---|---|
| `POST /api/reset` | resets the machine |
| `POST /api/key` `{"key":"KeyA","pressed":true}` | presses or releases a key |
| `POST /api/set-pc` `{"addr":32768}` | sets the program counter |
| `POST /api/port/write` `{"port":254,"value":2}` | an `OUT` to a port |
| `GET /api/timing`, `POST /api/timing/reset` | cycles in all and since the reset, as `total partial` |
| `GET /api/overlay` | the machine's paging, disk and tape summary |

The debug UI listens on 127.0.0.1 only and answers `403` to a request whose `Host` is not this machine or whose `Origin`
is not its own page, so a web site open in the same browser cannot drive it. Scripts such as `curl` need nothing extra.

## The control pipe (`debug-pipe`)

Drive a running `rcdd` from a shell, one command at a time. With `--headless` the machine starts stopped and moves only
when told, so a session can be repeated exactly (no `--frames`, `--max-cycles` or `--at`: send `RUN` and `DO`).

```
rcdd zx-spectrum --firmware auto --headless --debugger debug-pipe
rcdd ctl RUN 300
rcdd ctl SCREENSHOT before.png
rcdd ctl BREAK 0x8000
rcdd ctl RUN 600
rcdd ctl REGS
rcdd ctl QUIT
```

`rcdd ctl HELP` lists the commands. `DO action` takes everything `--at` does (keys, mouse, disks, save states). The pipe
is `\\.\pipe\rcdd` (then `rcdd_1` ... `rcdd_9`; `rcdd ctl --pipe rcdd_1 ...`), elsewhere `rcdd.sock` in
`$XDG_RUNTIME_DIR` or `/tmp/rcdd-<uid>`; only your own user can use it. A request is one line of tab-separated fields;
the answer is `OK` or `ERROR<TAB>message`, data lines, and a line with a single `.`. One client is served at a time, and
`RUN` answers only when the machine has stopped.

## Dumps after a headless run

| Option | Prints |
|---|---|
| `--dump-list` | the CPUs, memory spaces and chips this machine has |
| `--dump-registers` | every CPU's registers and every chip's state |
| `--dump-memory [SPACE@]START:LEN` | a range of a memory space; repeatable. Start is hex, length decimal; `0x` or `$` mark hex |

`--at FRAME:dump=registers`, `--at FRAME:dump=list` and `--at FRAME:dump=[SPACE@]START:LEN` print the same text during the run.

From a running machine: the debug UI answers `GET /api/dump?what=registers` (or `list`, or `vram@0:64`), the GDB stub
takes `monitor dump registers` and the pipe `DUMP registers` (likewise).

Every machine must have all its memories, chips and register writes here; the skills for adding a machine or an arcade
board (`.claude/skills/`) ask for it.

## Layers of the picture

`rcdd` can leave tile planes, bitplanes and sprites out of the picture while a program runs, to see how an effect was made.
Only the drawing changes: collisions, sprite limits, timing and save states are those of an untouched run.

- Window: the hotkey `layers` (Ctrl+Scroll Lock) shows each layer alone in turn, then all of them.
- Pipe: `rcdd ctl LAYERS` lists them; `LAYERS next`, `LAYERS all`, `LAYERS only:sprites`, `LAYERS sprites` (hides or shows one).
- Debug UI: `GET /api/layers`, `POST /api/layers?change=next` (the same changes).
- Batch run: `--at 600:layers=only:sprites`.

Most machines draw as the beam passes, so while paused a change shows after the next frame.

| Machine | Layers |
|---|---|
| Mega Drive, Mega-CD, 32X | `plane-a` `window` `plane-b` `sprites`, on the 32X also `32x` |
| Master System, Game Gear, SG-1000, NES | `background` `sprites` |
| SNES | `bg1` to `bg4` `sprites` |
| PC Engine | `background` `sprites`, on the SuperGrafx also `background2` `sprites2` |
| Neo Geo | `sprites` `fix` |
| C64, C128 (VIC-II) | `graphics` `sprites` `border` (the last with the accurate engine) |
| Amiga | `plane1` to `plane8` `sprites` |
| Atari 8-bit, 5200 | `playfield` `players` `missiles` |
| Atari 2600 | `playfield` `ball` `player0` `player1` `missile0` `missile1` |
| X68000 | `text` `graphics` `sprites` `bg0` `bg1` |
| CPC Plus, GX4000 | `screen` `sprites` |
| Arcade | 1942 `background` `sprites` `text`; CPS1 and CPS2 `sprites` `scroll1` to `scroll3`, CPS1 also `stars`; M72 `sprites` `front` `back`; DoDonPachi's boards `sprites` `layer0` to `layer2` |

The other machines draw one picture and have none (Atari ST, 7800, Lynx, VIC-20, Spectrum, ZX81, the other CPCs).

## Watching memory

`rcdd ctl WATCH ADDR [LEN] [r|w|rw]` stops the machine after the instruction of the primary CPU that reads (`r`) or changes
(`w`, the default) one of the bytes, `UNWATCH` with the same words ends it; GDB has the same as `rwatch`, `watch`, `awatch`.

- At most 256 bytes at a time, at addresses as the program uses them.
- A change is found by comparing: writing the value that is already there does not stop.
- Reads are the CPU's own, a read-modify-write's and the hardware's dummy reads included; DMA and a second CPU are not seen,
  nor is an instruction reading its own bytes.

## Register write log

```
rcdd MACHINE --headless --frames 200 --log-writes all --log-writes-file writes.log
rcdd MACHINE --headless --frames 200 --log-writes vdp,psg
```

On a running machine: `rcdd ctl LOG_WRITES vdp,psg FILE` and `LOG_WRITES OFF`, or in GDB `monitor log-writes vdp,psg FILE`
and `monitor log-writes off`. GDB's port takes no password, so there `FILE` is a new file in the folder `rcdd` runs in.

One line per write: `frame line cycle chip address value`. Address and value are hex. The frame counts from the start of the
run and is exact only with `--frames` or in the window. An unknown chip name is refused with the list of names.

`line` and `cycle` are in the machine's own units; `-` means the machine cannot say. Unless noted, the position is the one
when the writing instruction began, so writes of one instruction share it.

| Machine | Chips | line | cycle |
|---|---|---|---|
| ZX Spectrum | `ula` `ay` `paging` `ulaplus` `fdc` and, as fitted, `disk-fdc` `disk-control` `disk-pia` `interface1` `div` `ide` `sd-card` `multiface` `zx-printer` `uspeech` `dac` | from the frame's start | T-state in the line |
| ZX81 | `ula` | `-` | `-` |
| CPC, CPC+, GX4000 | `crtc` `gate-array` `ppi` `psg` `paging` `fdc` `asic` | CRTC line of the frame | CRTC character |
| C64, C128 | `vic` `sid` `cia1` `cia2` `color` (C64: `cartridge` `reu` `georam` `acia` `rrnet`; C128: `vdc` `mmu`; with a true drive: `drive-via1` `drive-via2` `drive-cia` `drive-fdc`) | VIC-II raster | cycle in the line |
| VIC-20 | `vic-i` `via1` `via2` `color`; with a true drive: `drive-via1` `drive-via2` | VIC raster | cycle in the line |
| Atari 8-bit | `gtia` `pokey` `pia` `antic` `cartridge` | ANTIC line | machine cycle |
| Atari 2600 | `tia` `riot` | line of the frame | TIA colour clock |
| Atari 7800 | `maria` `tia` `riot` `pokey` | line of the frame | MARIA cycle |
| Atari Lynx | `suzy` `mikey` | lines since timer 2 restarted; the picture begins at 3 | count of timer 0 |
| Atari ST/STE | `mmu` `shifter` `dma` `psg` `dma-sound` `blitter` `mfp` `acia` `other` | line of the frame | CPU clock since the line began |
| Amiga | `custom` `cia-a` `cia-b`, on the CD32 `akiko` | beam | colour clock |
| Master System, Game Gear, SG-1000 | `vdp` `psg` `mapper` | line of the frame | T-state in the line |
| Mega Drive | `vdp` `ym2612` `psg` | line of the frame | master clock in the line |
| Mega-CD | the Mega Drive's and `gate-array` `cdc` `cdd` `pcm` `graphics` | line of the frame | master clock in the line |
| 32X | the Mega Drive's and `32x` `32x-vdp` `pwm` | line of the frame | master clock in the line |
| ColecoVision | `vdp` `psg` | line of the frame | CPU clock in the line |
| MSX | `vdp` `psg` `ppi` `mapper` | line of the frame | CPU clock in the line |
| PET, CBM 8032 | `pia1` `pia2` `via` `crtc` | line of the frame | CPU clock in the line |
| Game Boy, Game Boy Color | `ppu` `apu` `mapper` | LY | `-` |
| NES | `ppu` `apu` `mapper` | PPU scanline | dot |
| SNES | `ppu` `apu` `cpu` | line | master clock in the line |
| PC Engine | `vdc` `vce` `psg` `timer` | line | master clock in the line |
| Neo Geo | `lspc` `ym2610` | raster line | master clock in the line |
| X68000, X68030 | `crtc` `video` `palette` `dmac` `mfp` `opm` `adpcm` `fdc` `scc` `ppi` `sprites` `system` | line of the frame | clock in the line |
| Arcade, 1942 | `video` `latch` `ay1` `ay2` | line of the frame | main CPU clock in the line |
| Arcade, CPS1 | `cps-a` `cps-b` `io` `eeprom` `sound-io`, `ym2151` `okim6295` or `qsound` | line of the frame | 68000 clock in the line |
| Arcade, CPS2 | `cps-a` `cps-b` `io` `eeprom` `objects` `sound-io` `qsound` | line of the frame | master clock in the line |
| Arcade, DoDonPachi's boards | `sprites` `layer0` `layer1` `layer2` `eeprom`, `ymz280b` or `sound-io` `ym2203`/`ym2151` `okim6295` (`okim6295-2`) | line of the frame | 68000 clock in the line |
| Arcade, M72 | `video` `pic` `io` `sound-io` `ym2151` | line of the frame | main CPU clock in the line |

On the 32X the 68000's writes have their addresses at `A15100` and the SH-2s' at `4000`. Where a second processor runs
behind the first (Mega-CD, 32X, arcade sound), its last writes of a frame may come with the next frame's.

On the Mega-CD the main 68000's writes have their addresses at `A12000` and the sub-CPU's at `FF8000` (the PCM chip's at
`FF0001`; its wave RAM is not logged). A write to the CD controller's data port (`FF8006`) has the number of the controller's
register, 0 to F, as its address. A value below 100 at an even address can be a byte or a word. `--dump-memory` also takes `prg-ram`,
`word-ram` (in 1M mode one bank after the other), `backup-ram`, `cdc-ram` and `wave-ram`.

On the C64 only the expansion that is fitted is dumped, and its memory is there for `--dump-memory`: `reu`, `georam`, `cart-ram`, `roml` and
`romh` (the cartridge's ROM banks, one after the other) and `packet-page` (the RR-Net's chip). The log has the writes to registers: not those to
GeoRAM's window, a cartridge's RAM or its flash. The write to `FF00` that starts a waiting RAM expansion transfer is logged as `reu`. Cartridges that
switch banks on a read (Dinamic, System 3, Zaxxon) show it in the dump only. What a cartridge's fields mean depends on its type
(`CartState` in `machines/commodore/crates/machines/c64/src/cartridge.rs`). The C128 has no expansions in this emulator.

With `--true-drive` on a C64, C128 or VIC-20 the drive's own chips are there too: `drive-via1` and `drive-via2` (1541, 1570, 1571), `drive-cia` and
`drive-fdc` (the WD1770; 1570, 1571, 1581). The dump adds `drive-cpu` (the registers of the drive's 6502) and `drive-disk` (head, motor and what is
under the head), and the memory space `drive` is what the drive's processor sees: `--dump-memory drive@0:0x800` is a 1541's RAM. Addresses in the log
are the drive's; the line and cycle are the computer's, when the drive's instruction had run. The drive runs after each instruction of the
computer, so writes of the two within one instruction can be in either order. Without `--true-drive` there is no drive to show.

On the ZX Spectrum only the add-ons that are fitted are dumped. `disk-fdc` and `disk-control` are the controller and the control port of the
`--disk-interface` (on the Opus Discovery `disk-pia`, its 6821, is the control port and the registers are in memory, so the log has memory
addresses); `fdc` is the +3's own controller. The Beta 128's ports are logged while its ROM is paged in, when they exist. `ide` is the drive of the +3e interface or
the DivIDE, its registers in the order of the task file (the data register shows as 0), `sd-card` the card of the ZXMMC or the DivMMC, its registers the six bytes of its last
command. `--dump-memory` also takes `disk-ram`, `div-ram` (one bank after the other), `multiface-ram`, `ide-buffer` (the drive's sector) and `sd-buffer` (the
block being written to the card). Ports that several devices answer to are logged once for each.

A write made by a DMA channel is logged where it goes through the same path as the processor's (SNES, Amiga Copper); a
Mega Drive or Atari ST DMA transfer is logged only as the register writes that started it.

In `fast` execution modes a machine advances its video circuit once per instruction or per line, so positions are coarser
than in `accurate`.
