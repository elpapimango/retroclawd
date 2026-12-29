"""Compares two pictures of a raster probe cell by cell along one line: where each colour starts, in pixels from the
screen's left edge (negative = the left border).

compare_raster.py OURS.png REFERENCE.png [--row N]
"""
import argparse
from PIL import Image


def runs(path, row):
    im = Image.open(path).convert("RGB")
    w, h = im.size
    k = max(1, w // 320) if w >= 640 else 1  # doubled pictures
    left, top = (w // k - 256) // 2, (h // k - 192) // 2
    y = (top + row) * k
    out, last = [], None
    for x in range(w // k):
        c = tuple(v >> 6 for v in im.getpixel((x * k, y)))
        if c != last:
            out.append((x - left, "".join(map(str, c))))
            last = c
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ours")
    ap.add_argument("reference")
    ap.add_argument("--row", type=int, default=100)
    a = ap.parse_args()
    print("ours     ", runs(a.ours, a.row))
    print("reference", runs(a.reference, a.row))


main()
