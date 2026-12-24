#!/usr/bin/env python3
"""Where a line starts on the AGA chips for every BPLCON1 value and fetch width, in the PUAE reference (as a CD32) and here (facts A13, A9).

    cd32_scroll_check.py [--ours BIN] [--case FMODE,BPLCON0,DDFSTRT,DDFSTOP ...]

Each case is one program (run by `cd32_trace.py --probe` and by the `cd32-probe` example) whose screen has a band of lines for every BPLCON1
value; each line shows the same random row in one plane (`:PLANE` after a case, else the first), so its place is found by matching. The number printed is where the row's first pixel is on the
720-pixel canvas, reference then ours. Needs RC_CD32_ROMS, RC_RETROARCH, RCASM (rcasm) and a disc image in RC_CD32_DISC."""
import argparse
import os
import random
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCROLLS = [0x0000, 0x0011, 0x00FF, 0x1100, 0x2200, 0x3300, 0x4400, 0x8800, 0xCC00, 0xFFFF, 0x4488, 0x0077]
BAND = 16
FIRST = 0x34
CASES = ["0,1200,38,D0", "1,1200,38,D0", "3,1200,38,D8", "0,9200,3C,D4", "1,9200,38,D0", "3,9200,38,D8", "3,1200,18,D8", "3,1200,28,C8", "3,2200,38,D8:2",
         "0,7200,38,D0:7", "0,0210,38,D0:8", "3,7200,38,D8:7", "1,0210,38,D0:8", "1,D200,38,D0:5", "3,F200,38,D8:7", "1,8210,38,D0:8", "3,8210,38,D8:8",
         "0,1240,38,D0", "1,1240,38,D0", "3,1240,38,D8", "1,4240,38,D0:4", "3,7240,38,D8:7"]


def source(fmode, con0, strt, stop, plane):
    rnd = random.Random(7)
    row = [rnd.randrange(65536) for _ in range(64)]
    data = row
    if con0 & 0x8040 == 0x0040:
        # super-hires: every pixel twice, so that the row looks like a hires one
        data = [int("".join(c + c for c in f"{w:016b}"[k:k + 8]), 2) for w in row[:32] for k in (0, 8)]
    cop = [(0x1FC, fmode), (0x100, con0), (0x92, strt), (0x94, stop), (0x8E, 0x2C5D), (0x90, 0x2CD9), (0x108, 0), (0x10A, 0), (0x104, 0x0200),
           (0x10C, 0x0011), (0x106, 0x0C00), (0x180, 0)]
    # the plane's colour, in its bank of 32
    cop += [(0x106, 0x0C00 | (1 << plane >> 5) << 13), (0x180 + 2 * ((1 << plane) & 31), 0xFFF), (0x106, 0x0C00)]
    words = [w for m in cop for w in m]
    for band, s in enumerate(SCROLLS):
        for line in range(BAND):
            v = FIRST + band * BAND + line
            words += [(v << 8 | 0x07) & 0xFFFF, 0xFFFE, 0x102, s]
            # only two pointers fit before the fetch starts: the tested plane's and one of the blank ones in turn
            for p in (plane, line % 8):
                at = 0x1D8000 if p == plane else 0x1DA000
                words += [0xE0 + 4 * p, at >> 16, 0xE2 + 4 * p, at & 0xFFFF]
    words += [0xFFFF, 0xFFFE]
    dc = "\n".join("    dc.w " + ",".join(f"${w:04x}" for w in words[i:i + 16]) for i in range(0, len(words), 16))
    planes = "\n".join("    dc.w " + ",".join(f"${w:04x}" for w in data[i:i + 16]) for i in range(0, 64, 16))
    return row, f"""
    .org $1c0000
    move.w #$2700,sr
    lea $dff000,a6
    move.w #$7fff,$9a(a6)
    move.w #$7fff,$96(a6)
    lea $1d8000,a0
    lea $1da000,a1
    lea row(pc),a2
    moveq #63,d0
l1: move.w (a2)+,(a0)+
    dbf d0,l1
    move.w #$1fff,d0
l2: clr.w (a1)+
    dbf d0,l2
    move.l #cop,$80(a6)
    move.w d0,$88(a6)
    move.w #$8380,$96(a6)
    move.w #$0020,$1dc(a6)
end: bra.s end
row:
{planes}
cop:
{dc}
"""


def place(img, y, row, hires):
    """The x (hires pixels) at which the row starts, by the best match over 200 pixels."""
    line = img[y]
    px = 1 if hires else 2
    bits = [w >> (15 - i) & 1 for w in row for i in range(16)]
    best = max(range(-300, 300), key=lambda s: sum(1 for i in range(330, 530) if 0 <= (i - s) // px < len(bits) and line[i] == bits[(i - s) // px]))
    ok = sum(1 for i in range(330, 530) if 0 <= (i - best) // px < len(bits) and line[i] == bits[(i - best) // px])
    return best if ok > 190 else None


def picture(path):
    from PIL import Image

    im = Image.open(path).convert("L")
    if im.size[0] == 1440:
        # super-hires: the even pixels
        im = im.transform((720, im.size[1]), Image.AFFINE, (2, 0, -0.5, 0, 1, 0), Image.NEAREST)
    elif im.size[0] != 720:
        im = im.resize((720, im.size[1]), Image.NEAREST)
    return [[1 if v > 100 else 0 for v in im.crop((0, y, 720, y + 1)).tobytes()] for y in range(im.size[1])]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(HERE.parents[2] / "target/release/examples/cd32-probe.exe"))
    ap.add_argument("--case", action="append")
    ap.add_argument("--keep", help="copy the pictures and the program of the (last) case to this folder")
    a = ap.parse_args()
    roms = Path(os.environ["RC_CD32_ROMS"])
    disc = os.environ["RC_CD32_DISC"]
    bad = 0

    def run(case):
        spec, _, plane = case.partition(":")
        f, con0, s, e = (int(v, 16) for v in spec.split(","))
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            row, text = source(f, con0, s, e, int(plane or 1) - 1)
            (t / "p.s").write_text(text)
            subprocess.run([os.environ["RCASM"], "--cpu", "68000", "-f", "bin", str(t / "p.s"), "-o", str(t / "p.bin")], check=True, capture_output=True)
            subprocess.run([sys.executable, str(HERE / "cd32_trace.py"), disc, "215", "--quiet", "--probe", f"205:{t / 'p.bin'}", "--frame-at", "212", "--out-dir", str(t)],
                           check=True, capture_output=True)
            subprocess.run([a.ours, str(roms / "kick40060.CD32"), str(roms / "kick40060.CD32.ext"), disc, "215", "quiet=1", f"probe=205:{t / 'p.bin'}", "frame=212", f"out={t}"],
                           check=True, capture_output=True)
            if a.keep:
                for f in ("f212.png", "f212.ppm", "p.s"):
                    shutil.copy(t / f, a.keep)
            ref, ours = picture(t / "f212.png"), picture(t / "f212.ppm")
            hires = con0 & 0x8040 != 0
            return case, [(sc, place(ref, FIRST - 26 + b * BAND + 8, row, hires), place(ours, FIRST - 26 + b * BAND + 8, row, hires)) for b, sc in enumerate(SCROLLS)]

    with ThreadPoolExecutor(4) as pool:
        for case, got in pool.map(run, a.case or CASES):
            bad += sum(1 for _, r, o in got if r != o)
            print(f"{case:18}", " ".join(f"{sc:04X}:{r}/{o}" + ("" if r == o else "!") for sc, r, o in got))
    print(f"{bad} differ")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
