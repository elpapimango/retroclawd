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

## Not done in issue 103

- Recording an RZX; the security blocks; creator and comment blocks beyond skipping them.
- Tape saving through MIC, and the extra snapshot and tape formats (`.spc`, `.sta`, `.ltp`, `.zxs`, `.sp`, `.snp`, `.S`, +D):
  the backlog says to do them only with sample files and verified machine semantics, and there are none here.

Rewind is host-wide, not part of this document: `--rewind SECONDS` and the `rewind` hotkey (see the README).
