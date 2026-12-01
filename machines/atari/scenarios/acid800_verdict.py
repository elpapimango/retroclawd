#!/usr/bin/env python3
"""Writes the S7 verdict goldens of the Atari 8-bit manifests: the last two lines Acid800 prints when it is done, as the screen
memory holds them (ANTIC internal codes, 40 bytes a line), for a machine on which every applicable test passes.

    acid800_verdict.py GOLDENS_DIR

The S7 reference screen (Atari800 7.2.1) is not a conformance target: that emulator fails 31 of Acid800's hardware tests itself.
Acid800 judges the machine on its own, so the accurate S7 rows compare its verdict instead:

* XL/XE (800XL, 65XE, 130XE): `Passed: 57  Failed: 0  Skipped: 1`.
* 800: `Passed: 56  Failed: 1  Skipped: 1`. The one failure is `MMU: XL banking`, a test of the XL's PORTB banking that a 400/800
  does not have; the reference's 800 fails it as well.

The skipped test is skipped on the reference too. The verdict sits on screen rows 22 and 23 (address 40000 + 21 * 40) once the run
has printed every test, which the scenario's 5000 frames allow. Standard library only."""
import hashlib
import sys
from pathlib import Path

VERDICTS = {
    "atari-800": "Passed: 56  Failed: 1  Skipped: 1",
    "atari-800xl": "Passed: 57  Failed: 0  Skipped: 1",
    "atari-65xe": "Passed: 57  Failed: 0  Skipped: 1",
    "atari-130xe": "Passed: 57  Failed: 0  Skipped: 1",
}


def line(text):
    """One 40-byte screen line: two spaces of margin, the text, spaces; ATASCII to ANTIC internal codes."""
    text = ("  " + text).ljust(40)
    out = bytearray()
    for ch in text:
        c = ord(ch)
        if 32 <= c < 96:
            out.append(c - 32)
        elif 96 <= c < 128:
            out.append(c)
        else:
            raise ValueError(ch)
    return bytes(out)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    for machine, verdict in VERDICTS.items():
        out = Path(sys.argv[1]) / machine / "S7-verdict.bin"
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(line("All tests complete.") + line(verdict))
        print(out, hashlib.sha256(out.read_bytes()).hexdigest())
