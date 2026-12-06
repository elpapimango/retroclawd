#!/usr/bin/env python3
"""Compares the raw track captures (p32 test 1: 8192 words from $60000) of two chip RAM dumps sector by sector, bit for bit.

    compare_track.py A.ram B.ram

The two disks rotate at arbitrary phases and the reference's bit alignment drifts at the index, so the sectors are found by their sync pair and compared by
sector number: each is the 8704 bits from two words before the pair."""
import re
import sys

BASE = int(sys.argv[3], 0) if len(sys.argv) > 3 else 0x60000
PAIR = "01000100100010010100010010001001"


def sectors(path):
    r = open(path, "rb").read()[BASE:BASE + 0x4000]
    bits = "".join(f"{x:08b}" for x in r)
    out = {}
    for m in re.finditer("(?=" + PAIR + ")", bits):
        i = m.start()
        s = bits[i - 32:i - 32 + 8704]
        if i < 32 or len(s) < 8704:
            continue
        # info long: the odd bits of the second word after the pair are the data bits of the first half
        info = bits[i + 32:i + 96]
        odd = info[1:32:2]
        even = info[33:64:2]
        v = int("".join(o + e for o, e in zip(odd, even)), 2)
        out.setdefault(v >> 8 & 0xFF, (s, v))
    return out


a, b = sectors(sys.argv[1]), sectors(sys.argv[2])
common = sorted(set(a) & set(b))
print("sectors found:", sorted(a), sorted(b))
bad = [n for n in common if a[n][0] != b[n][0]]
for n in bad:
    x, y = a[n][0], b[n][0]
    d = [i for i in range(len(x)) if x[i] != y[i]]
    print(f"sector {n}: {len(d)} bits differ, first at {d[0]} (word {d[0] // 16}) of {len(x)}")
print("compared", len(common), "sectors;", "all equal" if not bad else f"{len(bad)} differ")
sys.exit(1 if bad or not common else 0)
