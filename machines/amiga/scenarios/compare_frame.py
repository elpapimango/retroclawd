#!/usr/bin/env python3
"""Compares a canvas written by the probe example (FRAMEOUT, a PPM) with a golden PNG from the reference core.

    compare_frame.py OURS.ppm GOLDEN.png [--tol 6]

The reference converts the 4-bit colours with its own curve (e.g. $77C is (115,117,206) there, (119,119,204) here), so channels are compared with a
tolerance. Exit 0 when every pixel is within it. Needs Pillow."""
import argparse
import sys

from PIL import Image


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ours")
    ap.add_argument("golden")
    ap.add_argument("--tol", type=int, default=6)
    a = ap.parse_args()
    o = Image.open(a.ours).convert("RGB")
    g = Image.open(a.golden).convert("RGB")
    if o.size != g.size:
        print(f"size differs: ours {o.size}, golden {g.size}")
        return 1
    op, gp = o.load(), g.load()
    bad = [(x, y) for y in range(g.size[1]) for x in range(g.size[0]) if max(abs(c - d) for c, d in zip(op[x, y], gp[x, y])) > a.tol]
    print(f"{len(bad)} of {g.size[0] * g.size[1]} pixels differ" + (f", first at {bad[0]}" if bad else ""))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
