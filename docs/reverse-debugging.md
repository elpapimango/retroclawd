# Reverse debugging (`rcdd`, issue 106)

`rcdd` can step backwards: one instruction at a time (`backstep`), or to the latest earlier point where a breakpoint would
have stopped the machine (`reverse-continue`). It works on every machine, also after the machine ran free to a breakpoint.

| Where | Backstep | Reverse-continue |
|---|---|---|
| debug-ui | `POST /api/backstep` | `POST /api/reverse-continue` |
| debug-zrcp | `backstep` (`step-back`, `cpu-step-back`) | `reverse-continue` (`continue-back`, `rc`) |

Both work only while the debugger is paused. `reverse-continue` needs at least one breakpoint (a conditional breakpoint
counts only where its condition is true) and does not stop at the instruction the machine is at now. When nothing earlier
matches, the machine stays where it is and the last event says why.

## How it works (`apps/retroclawd/src/debug_timeline.rs`)

Saving a state before every instruction would cost far too much memory, and free running saved nothing. Instead:

- The debugger counts every instruction it runs, free running or stepping.
- Every 50 000 instructions it keeps a **checkpoint**, a saved machine state. The checkpoints are limited to 256 MiB; the
  oldest go first, and the newest is always kept.
- It logs every **event** that reaches the machine between instructions, with the instruction count it came at: the frame
  interrupt each frame starts with, key events, pokes, `SetPc` and `SetRegister`.
- Stepping back by `n` restores the newest checkpoint at or before the target and runs the machine forward again to the
  target, applying the logged events at the same counts. The machines are deterministic, so they land in the same state.
- A long replay leaves one more checkpoint 1 000 instructions before its target, so a run of backsteps stays quick.

How far back it reaches depends on the machine: the byte limit divided by its state size, at 50 000 instructions per
checkpoint. A small 8-bit machine reaches back many seconds; an Amiga about a second or two.

## Limits

- **Anything not logged ends the history.** A mouse event, a hotkey command (reset, media change, state load) or a debugger
  command that writes memory by bank or port clears the timeline; the first step back after it says "no reverse history
  available". Key events, pokes and register writes do not end it.
- A step back does not undo what the machine did outside itself: sound already played, a tape or disk file already written.
- The instruction history list (`cpu-history`) holds only instructions stepped while paused, and is emptied by a resume or
  a reverse-continue.
- Replays do not take part in the run-ahead or rewind features of the player; those work on whole frames, in `rcd` and
  `rcdd` alike, and stay separate.
