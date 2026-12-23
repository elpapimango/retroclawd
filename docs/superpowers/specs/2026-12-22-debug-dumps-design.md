# The same dumps and write log on every machine (issue #183)

## Intent
Debugging differs from machine to machine. Chasing a C64 VIC-II glitch headless showed it: one memory range per run, no chip
registers, no way to see writes made in the middle of a frame. Every CPU and machine should offer the same options.

## Goals
- Dump memory (any number of ranges, any memory area), CPU and chip registers, at the end of a run or at a chosen frame.
- A log of chip register writes with frame, raster line and cycle.
- The same from the command line, the debug UI and the GDB stub.
- A listing of each machine's CPUs, memory areas and chips, held by a test.

## Non-goals
New ZRCP commands (it is to be removed). The wider debugging overhaul (breakpoints, #153). Logging reads.

## Constraints
The players (`rcd`, `rcda`, `rcdc`, `rcdh`) carry no debugging code and no logging: dumps and the write log are all behind the
`debug` feature, in `rcdd` (owner, 2026-12-22; this takes `--dump-memory` out of `rcd` too). Where `fast` mode cannot give a cycle, the log says so instead of inventing one.

## Approaches to the write log
- **A. A hook in each machine's write path (chosen).** Exact times, sees DMA and copper writes; every machine changes.
- B. Compare chip state after each instruction. No machine changes; slow, rough times, misses same-value writes.
- C. Reuse the watch points. Little work; only where they exist.

## Design
- Dumps use what adapters already answer (`GetRegisters`, `GetChipSnapshots`, `GetAddressSpaces`, `ReadMemory`, `OnCpu`).
- `--dump-memory [SPACE@]START:LEN` (repeatable, decimal, `0x` or `$` hex), `--dump-registers`, `--dump-list`,
  `--at FRAME:dump=SPACE@START:LEN` and `--at FRAME:dump=registers`.
- Debug UI `GET /api/dump?what=...`, GDB `monitor dump ...`; both take the same text as `--at ...:dump=`.
- `rcdd --log-writes CHIP[,CHIP] [--log-writes-file FILE]`: one line per write, `frame line cycle chip address value`.
- Chip state is added to every machine: what adapters answered until now was an overlay summary, not chip registers. Memory areas
  beyond the CPU view (video RAM, colour RAM, ROM, I/O) are added where an adapter has only the CPU view.
- `--dump-memory` keeps its old reading of bare numbers: the start is hex, the length decimal.

## Left to the builder
Field names inside each chip's dump; the log's size limit.
