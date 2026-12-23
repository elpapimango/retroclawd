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

From a running machine: the debug UI answers `GET /api/dump?what=registers` (or `list`, or `vram@0:64`), and the GDB
stub takes `monitor dump registers` (likewise).

A chip missing from `--dump-list` has no dump yet.

## Register write log

```
rcdd MACHINE --headless --frames 200 --log-writes all --log-writes-file writes.log
rcdd MACHINE --headless --frames 200 --log-writes vdp,psg
```

One line per write: `frame line cycle chip address value`. Address and value are hex. The frame counts from the start of the
run and is exact only with `--frames` or in the window. An unknown chip name is refused with the list of names.

`line` and `cycle` are in the machine's own units; `-` means the machine cannot say. Unless noted, the position is the one
when the writing instruction began, so writes of one instruction share it.

| Machine | Chips | line | cycle |
|---|---|---|---|
| ZX Spectrum | `ula` `ay` `paging` `ulaplus` | from the frame's start | T-state in the line |
| ZX81 | `ula` | `-` | `-` |
| CPC, CPC+, GX4000 | `crtc` `gate-array` `ppi` `psg` `paging` `fdc` `asic` | CRTC line of the frame | CRTC character |
| C64, C128 | `vic` `sid` `cia1` `cia2` `color` (C128: `vdc` `mmu`) | VIC-II raster | cycle in the line |
| VIC-20 | `vic-i` `via1` `via2` `color` | VIC raster | cycle in the line |
| Atari 8-bit | `gtia` `pokey` `pia` `antic` `cartridge` | ANTIC line | machine cycle |
| Atari ST/STE | `mmu` `shifter` `dma` `psg` `dma-sound` `blitter` `mfp` `acia` `other` | line of the frame | CPU clock since the line began |
| Amiga | `custom` `cia-a` `cia-b` | beam | colour clock |
| Master System, Game Gear, SG-1000 | `vdp` `psg` `mapper` | line of the frame | T-state in the line |
| Mega Drive | `vdp` `ym2612` `psg` | line of the frame | master clock in the line |
| NES | `ppu` `apu` `mapper` | PPU scanline | dot |
| SNES | `ppu` `apu` `cpu` | line | master clock in the line |
| PC Engine | `vdc` `vce` `psg` `timer` | line | master clock in the line |
| Neo Geo | `lspc` `ym2610` | raster line | master clock in the line |

A write made by a DMA channel is logged where it goes through the same path as the processor's (SNES, Amiga Copper); a
Mega Drive or Atari ST DMA transfer is logged only as the register writes that started it.

In `fast` execution modes a machine advances its video circuit once per instruction or per line, so positions are coarser
than in `accurate`.

## Not covered

Chips of add-ons are not dumped or logged: Mega-CD, C64 cartridges and RAM expansions, the Spectrum's disk and IDE
interfaces, disk drive processors.
