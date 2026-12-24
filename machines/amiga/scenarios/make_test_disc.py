#!/usr/bin/env python3
"""A CD with three audio tracks of one tone each for the CD32's scenarios: 440, 1000 and 600 Hz (left and right alike, amplitude 12000) for
10, 5 and 5 seconds.

    make_test_disc.py OUT.cue      (writes OUT.bin beside it)"""
import array
import math
import sys
from pathlib import Path

RATE = 44100


def main():
    cue = Path(sys.argv[1])
    sound, sheet, at = array.array("h"), [f'FILE "{cue.with_suffix(".bin").name}" BINARY'], 0
    for n, (hz, seconds) in enumerate([(440, 10), (1000, 5), (600, 5)], 1):
        sheet += [f"  TRACK {n:02} AUDIO", f"    INDEX 01 {at // 60:02}:{at % 60:02}:00"]
        for i in range(seconds * RATE):
            v = round(12000 * math.sin(2 * math.pi * hz * i / RATE))
            sound.extend((v, v))
        at += seconds
    if sys.byteorder == "big":
        sound.byteswap()
    cue.with_suffix(".bin").write_bytes(sound.tobytes())
    cue.write_text("\n".join(sheet) + "\n", newline="\n")


if __name__ == "__main__":
    main()
