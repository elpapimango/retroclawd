#!/usr/bin/env python3
"""compare.py A.png B.png [A.png B.png ...]: size, share of differing pixels, largest and mean channel difference of each pair."""
import sys
from PIL import Image, ImageChops, ImageStat
for a, b in zip(sys.argv[1::2], sys.argv[2::2]):
    p, q = Image.open(a).convert("RGB"), Image.open(b).convert("RGB")
    if p.size != q.size:
        print(f"{a} {p.size} != {b} {q.size}")
        continue
    d = ImageChops.difference(p, q)
    off = sum(1 for v in d.convert("RGB").getdata() if v != (0, 0, 0))
    print(f"{a} {b} {p.size[0]}x{p.size[1]} differing {off} ({100 * off / (p.size[0] * p.size[1]):.3f} %) max {max(e[1] for e in d.getextrema())} mean {sum(ImageStat.Stat(d).mean) / 3:.4f} box {d.getbbox()}")
