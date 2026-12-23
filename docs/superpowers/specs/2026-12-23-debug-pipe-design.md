# A control pipe for `rcdd` (#221)

## Why

So Claude can debug a game from a shell: stop it, look at it, press keys, step, and repeat the same run exactly. Today
the debuggers need a window (`--headless` ignores them), and nothing takes screenshots, changes disks or switches the
register write log while a debugger is attached. It is for every machine `rcdd` has, not one family.

## Goals

- Drive `rcdd` one command at a time over a named pipe (Windows) or a Unix socket, with or without a window.
- A headless session is deterministic: the machine moves only when told to.
- Each command is one shell line and answers when the work is done.

Not goals: compatibility with Amiberry's clients, access from another computer or user, new commands in the debug UI or
GDB stub. `rcd`, `rcda`, `rcdc` and `rcdh` contain none of this.

## Approaches

1. **A pipe on the debuggers' command queue, working headless too** (chosen). Most work (the headless side), and it fixes
   the real obstacle.
2. Extend the debug UI's HTTP and make it work headless. Less code, `curl` is enough, but no pipe.
3. A pipe only with the window open. Cheapest, but every session still opens a window.

## Use

```
rcdd zx-spectrum --headless --debugger debug-pipe
rcdd ctl RUN 300
rcdd ctl SCREENSHOT before.png
rcdd ctl BREAK 0x8000
rcdd ctl RUN 600
rcdd ctl REGS
rcdd ctl QUIT
```

- `--debugger debug-pipe[:name=NAME]`. The pipe is `\\.\pipe\rcdd`; if taken, `rcdd_1` to `rcdd_9`. Elsewhere
  `rcdd.sock` in `$XDG_RUNTIME_DIR`, else in `/tmp/rcdd-<uid>` (mode `0700`). With `name=`, that name or an error. The chosen path is printed.
- `rcdd ctl [--pipe NAME] COMMAND [ARG...]` connects, sends one command, prints the answer and exits 1 on `ERROR`.
- Headless without `--frames`: the machine starts paused before its first frame and the program ends at `QUIT`.
  `--debugger debug-pipe --headless` with `--frames` is refused. The other debuggers stay ignored headless.

## Protocol

A request is one line, fields separated by tabs. The answer is a line `OK` or `ERROR<TAB>message`, then any data lines,
then a line holding a single `.`. One connection is served at a time, any number of requests each.

| Group | Commands |
|---|---|
| Session | `PING`, `HELP`, `STATUS` (paused or running, frame, PC, last break), `QUIT` |
| Running | `PAUSE`, `RESUME`, `RUN frames`, `RUN_TO addr`, `STEP [n]`, `STEP_OVER`, `STEP_OUT`, `STEP_LINE`, `NEXT_LINE`, `BACKSTEP`, `REVERSE_CONTINUE`, `RESET` |
| Stops | `BREAK addr\|file:line [condition]`, `UNBREAK addr\|ALL`, `BREAKS`, `PORT_BREAK ...`, `PORT_UNBREAK` |
| Looking | `REGS`, `DISASM [addr] [n]`, `READ [space@]start len`, `DUMP what` (as `--dump-memory` and `--dump-list`), `SCREENSHOT [file]`, `HISTORY [n]` |
| Changing | `POKE addr value`, `SET_REG name value`, `SET_PC addr`, `OUT port value` |
| Everything `--at` does | `DO action`, e.g. `DO key_down=a`, `DO mouse_move=10,0`, `DO load_disk=x.adf`, `DO save_state=s.bin` |
| Write log | `LOG_WRITES chips\|all file`, `LOG_WRITES OFF` |

- A command that runs the machine answers when it has stopped, with the reason (done, breakpoint, port hit, halted) and
  the PC. A breakpoint ends `RUN` early.
- With a window, `RUN` runs that many frames and then pauses.
- File paths are relative to `rcdd`'s working directory. An existing file is overwritten, as `--at` does.
- `DO` takes the `--at` action grammar, so keys, mouse, media, screenshots and states need no code of their own.

## Who may connect

Only the user who started `rcdd`, on the same computer: the Windows pipe rejects remote clients and is restricted to
that user, the Unix socket has mode `0600`. The client sends nothing to a pipe another user created, and lets no server act
as it. There is no token. A web page cannot open either.

## Shape of the code

- `crates/host/src/debuggers/pipe.rs`: listener, parsing, answers; `debug-pipe` feature, part of `debug`. It speaks to
  the machine through the same `HostApi` requests as the debug UI and GDB stub.
- Headless: a loop that owns the machine and serves those requests with the window's `DebuggerLink` code, without the
  emulation thread's wall-clock pacing.
- New on the queue: run N frames, run a scripted action, start and stop the write log, read the history.

## Left to the builder

The pipe library (std has no named pipes), the exact text of data lines (reuse the dump and register formats), and how
`DebuggerLink` is shared between the emulation thread and the headless loop.

## Tests

Parsing and framing as unit tests; a test that drives a headless session over a real pipe with the test machine (run,
break, step, read, quit). Before the PR, a script
(`tools/pipe_check.sh`) drives a headless session on every machine `rcdd --list-machine` prints: run, registers, screenshot,
disassembly, memory, step, breakpoint, quit. A machine whose firmware is not on hand is reported as not run, never passed.
