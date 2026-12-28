# RZX replay (issue 103)

Load a `.rzx` like a snapshot (`--snapshot game.rzx`, or the snapshot dialog). The recording's first snapshot loads, then the
machine runs the recorded session. Source: the RZX format specification v0.13 (World of Spectrum, read from
https://ftpmirror.infania.net/sites/www.worldofspectrum.org/RZXformat.html). Checked by unit tests on files built in the
tests; **no real `.rzx` file was run**.

- **Z1 [H]** Header: `RZX!`, major 0, minor 13, flags (4 bytes, little-endian). Blocks: id byte, 4-byte length of the whole block,
  payload. Known ids: `0x10` creator, `0x20`/`0x21` security (all skipped), `0x30` snapshot, `0x80` input recording.
- **Z2 [H]** Snapshot block: flags (bit 0 external, bit 1 zlib), 4-byte extension, uncompressed length, data. Extensions
  `Z80`, `SNA`, `SZX` are loaded; an external snapshot (bit 0) is refused with a message.
- **Z3 [H]** Input block: frame count, one reserved byte, initial T-states (not used: the spec says timing is not important),
  flags (bit 0 protected, bit 1 zlib), frames. A frame is the fetch counter, the number of `IN` bytes and those bytes; a
  count of `0xFFFF` repeats the bytes of the frame before. Protected (encrypted) recordings are refused.
- **Z4 [H]** The fetch counter steps like R: one per opcode byte fetched, the interrupt acknowledge not counted. After that
  many fetches the frame ends and the next frame's interrupt is raised (also with interrupts disabled: it is simply not taken).
  Every `IN` returns the next recorded byte, in order.
- **Z5 [?]** Decision: the fetch count is the change of the seven low bits of the core's R across each step, minus one for
  a step that took an interrupt. `LD R,A` inside a recording would therefore be counted wrongly (not handled).
- **Z6 [?]** Decision: a `0xFFFF` marker carries no bytes (the spec lists the same layout without saying so).
- **Z7 [?]** Decision: more `IN`s than recorded stops the replay with `rzx_error` ("fewer port reads than this machine
  made"); fewer is allowed and the rest is dropped at the frame end. When the last frame ends the machine runs on normally.
- **Z8** While replaying the host's frame interrupt is ignored (the recording owns it) and the fast tape load is off. The real
  device read still happens (so devices see it); only its value is replaced.
- **Z9** A saved state does not carry the replay: loading one ends it, and so does the rewind hotkey during a replay.

## Recording (2026-12-19)

`--rzx-record` (adapter option `rzx_record`) starts a recording at the machine's first instruction, so media and snapshots
loaded at start-up are in it; a snapshot save to a `.rzx` file (`save_snapshot=FILE.rzx` in a script, or the host's snapshot
save) ends it and writes the file. The library calls are `ZxSpectrum::start_rzx_recording` (now),
`arm_rzx_recording` (at the first instruction), `rzx_recording`, `rzx_record_error` and `finish_rzx_recording`. Checked by
recording on one machine and replaying on a fresh one to identical registers and memory (`rzx_recording_tests`).

- **Z10** The file is: header (`RZX!`, 0, 13, flags 0), a creator block (`RetroClawd`, version 0.1), then per segment one
  snapshot block (`SZX`, zlib) and one input block (zlib). The input block's T-state counter is 0 (Z3: not used).
- **Z11** Per frame the recorder keeps the fetch count (Z5's method, shared with the replay) and the byte every `IN` returned,
  read where the replay overrides it (after the real device read). A frame ends at each host frame interrupt, taken or not.
  A frame whose bytes equal the previous frame's is written as the `0xFFFF` repeat marker; one with no `IN`s is written
  with a count of 0 (`0xFFFF` is only for a non-empty repeat).
- **Z12 [?]** Decision: loading a snapshot or a saved state, or resetting, while recording closes the segment and starts
  a new snapshot and input block from the new state (the format allows several). Stopping mid-frame keeps the part
  frame as the last frame.
- **Z13 [?]** Decision: the Z80 core keeps the "interrupt requested, not yet accepted" latch private and a `.szx` snapshot
  cannot hold it, so the machine tracks it itself; a segment that starts with it set begins with a frame of no
  instructions and no `IN`s, which the replay turns into the interrupt before the first instruction. A saved state
  loaded during a recording does not tell the machine whether it held the latch (it assumes not).
- **Z14** While recording, the fast tape load is off (it skips the port reads, so a replay would not match). Replay and
  recording exclude each other: each refuses to start while the other runs.
- **Z15** A frame of more than 65535 instructions or 65534 port reads, or a recording past 128 MiB, stops the recording
  growing (`rzx_record_error` says why); the file written so far is still valid.
- The replay runs one instruction past the last frame before it reports it is over, and delivers each frame's interrupt at the start of the
  next frame, so the last frame's own interrupt is never raised.

- The key `RzxRecord` (bind it in `[machines.<id>.keys]`; it has no default) starts a recording in the window. A snapshot save whose name
  ends in `.rzx` ends it.
- **Z16 [?]** Decision: the security blocks stay skipped. A signature only proves which emulator made a recording for a competition; it changes nothing
  in the replay. A recording that is encrypted is refused.

Tape saving through MIC is in `tape-save.md`, the snapshot formats in `snapshots.md`.
