#!/usr/bin/env python3
"""Reads the chip RAM dumps of probe p66 (target/amiga/p66_blitbusy.{puae,ours}.ram) and prints, per case, the window (in 68000 clocks after
the BLTSIZE write instruction) in which BBUSY dropped: a read i (0-based) after `pad` nops happens at 4 * pad + 16 * i, so the first read that sees the
flag clear bounds the edge from above and the last that sees it set from below. Usage: blitbusy_edges.py [JSON]"""
import json
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parents[3] / "target" / "amiga"


def windows(ram, cases, pads, reads):
    res = []
    for ci in range(len(cases)):
        lo, hi = -999, 999
        for p in range(pads):
            v = ci * pads + p
            ws = [int.from_bytes(ram[0x70100 + 2 * reads * v + 2 * i:0x70102 + 2 * reads * v + 2 * i], "big") & 0x4000 != 0 for i in range(reads)]
            for i, busy in enumerate(ws):
                t = 4 * p + 16 * i
                if busy:
                    lo = max(lo, t)
                else:
                    hi = min(hi, t)
        res.append((lo, hi))
    return res


def main():
    meta = json.load(open(sys.argv[1] if len(sys.argv) > 1 else OUT / "p66.json"))
    a = windows((OUT / "p66_blitbusy.puae.ram").read_bytes(), meta["cases"], meta["pads"], meta.get("reads", 7))
    b = windows((OUT / "p66_blitbusy.ours.ram").read_bytes(), meta["cases"], meta["pads"], meta.get("reads", 7))
    for name, x, y in zip(meta["cases"], a, b):
        print(f"{name:12} PUAE ({x[0]:5}, {x[1]:5}]  ours ({y[0]:5}, {y[1]:5}]  diff {x[1] - y[1]:+}")


if __name__ == "__main__":
    main()
