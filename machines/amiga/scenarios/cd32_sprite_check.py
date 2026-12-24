#!/usr/bin/env python3
"""The AGA sprite registers in the PUAE reference (as a CD32) and here: the colour banks of BPLCON4, the pixel sizes of BPLCON3 bits 7-6 and
the fine positions of SPRxCTL bits 4-3 (fact A15).

    cd32_sprite_check.py [--ours BIN] [--keep DIR]

One program for each screen resolution, run by `cd32_trace.py --probe` and by the `cd32-probe` example. Its Copper list sets sprites 0-3 by
hand for every band of lines; the palette's 256 entries all differ, so a pixel's colour names its entry. A band that differs is printed with
the runs of entries (entry x length, in super-hires pixels) of both pictures. Needs RC_CD32_ROMS, RC_RETROARCH, RCASM and RC_CD32_DISC."""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import groupby
from pathlib import Path

HERE = Path(__file__).resolve().parent
BAND, FIRST = 6, 0x34
# one blank bitplane: the chip shows sprites only on lines with bitplane data
MODES = {"lores": 0x1200, "hires": 0x9200, "shres": 0x1240}
# (BPLCON3 bits 7-6, BPLCON4 bits 7-0, SPRxCTL bits 4-3 and 0, attached)
BANDS = [(res, 0x11, fine, False) for res in range(4) for fine in (0, 8, 0x10, 0x18)]
BANDS += [(1, bank, 0, False) for bank in (0x00, 0x23, 0x32, 0xF7, 0x08)] + [(1, bank, 0, True) for bank in (0x11, 0x23, 0xF0)]
BANDS += [(2, 0x45, 0x19, False), (2, 0x45, 0x01, True), (3, 0x9A, 0x01, True)]


def source(con0):
    cop = [0x1FC, 0, 0x100, con0, 0x8E, 0x2C5D, 0x90, 0x2CD9, 0x104, 0x0024, 0x92, 0x38, 0x94, 0xD0, 0x102, 0, 0x108, 0, 0x10A, 0,
           0xE0, 0x1D, 0xE2, 0]
    for band, (res, bank, fine, attached) in enumerate(BANDS):
        cop += [(FIRST + band * BAND) << 8 | 0x07, 0xFFFE, 0x106, 0x0C00 | res << 6, 0x10C, bank]
        for n in range(4):
            x = 0x80 + 0x20 * (n & 2 if attached else n)
            at = 0x140 + 8 * n
            cop += [at, x >> 1, at + 2, fine | (0x80 if attached and n & 1 else 0), at + 6, [0x0FF1, 0x3333][n & 1], at + 4, [0xB0F5, 0x5555][n & 1]]
    cop += [0xFFFF, 0xFFFE]
    dc = "\n".join("    dc.w " + ",".join(f"${w:04x}" for w in cop[i:i + 16]) for i in range(0, len(cop), 16))
    # entry n is red = its low digit, green = its high digit, blue = 15
    colours = [0] + [(n & 15) << 8 | (n >> 4) << 4 | 15 for n in range(1, 256)]
    pal = "\n".join("    dc.w " + ",".join(f"${w:04x}" for w in colours[i:i + 16]) for i in range(0, 256, 16))
    return f"""
    .org $1c0000
    move.w #$2700,sr
    lea $dff000,a6
    move.w #$7fff,$9a(a6)
    move.w #$7fff,$96(a6)
    lea $1d0000,a0
    move.w #$7fff,d1
clear:
    clr.w (a0)+
    dbf d1,clear
    lea pal(pc),a0
    move.w #$0c00,d0
bank:
    move.w d0,$106(a6)
    lea $180(a6),a1
    moveq #31,d1
entry:
    move.w (a0)+,(a1)+
    dbf d1,entry
    add.w #$2000,d0
    bcc.s bank
    move.l #cop,$80(a6)
    move.w d0,$88(a6)
    move.w #$8380,$96(a6)
    move.w #$0020,$1dc(a6)
end: bra.s end
pal:
{pal}
cop:
{dc}
"""


def rows(path):
    """The palette entries of each band's fourth line, 1440 to the line."""
    from PIL import Image

    im = Image.open(path).convert("RGB")
    step = 1440 // im.size[0]
    out = []
    for band in range(len(BANDS)):
        y = FIRST - 26 + band * BAND + 3
        line = im.crop((0, y, im.size[0], y + 1)).tobytes()
        out.append([(line[i] >> 4) | (line[i + 1] >> 4) << 4 for i in range(0, len(line), 3) for _ in range(step)])
    return out


def runs(line):
    at, out = 0, []
    for v, g in groupby(line):
        n = len(list(g))
        if v:
            out.append(f"{at}:{v}x{n}")
        at += n
    return " ".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(HERE.parents[2] / "target/release/examples/cd32-probe.exe"))
    ap.add_argument("--keep", help="copy the pictures to this folder")
    a = ap.parse_args()
    roms, disc, bad = Path(os.environ["RC_CD32_ROMS"]), os.environ["RC_CD32_DISC"], 0

    def run(mode):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "p.s").write_text(source(MODES[mode]))
            subprocess.run([os.environ["RCASM"], "--cpu", "68000", "-f", "bin", str(t / "p.s"), "-o", str(t / "p.bin")], check=True, capture_output=True)
            subprocess.run([sys.executable, str(HERE / "cd32_trace.py"), disc, "215", "--quiet", "--probe", f"205:{t / 'p.bin'}", "--frame-at", "212",
                            "--opt", "puae_video_resolution=superhires", "--out-dir", str(t)], check=True, capture_output=True)
            subprocess.run([a.ours, str(roms / "kick40060.CD32"), str(roms / "kick40060.CD32.ext"), disc, "215", "quiet=1", f"probe=205:{t / 'p.bin'}",
                            "frame=212", f"out={t}"], check=True, capture_output=True)
            if a.keep:
                shutil.copy(t / "f212.png", Path(a.keep) / f"{mode}.png")
                shutil.copy(t / "f212.ppm", Path(a.keep) / f"{mode}.ppm")
            return mode, rows(t / "f212.png"), rows(t / "f212.ppm")

    with ThreadPoolExecutor(3) as pool:
        for mode, ref, ours in pool.map(run, MODES):
            for band, r, o in zip(BANDS, ref, ours):
                if mode != "shres":
                    # our picture of such a screen has hires pixels: the first super-hires pixel of each pair
                    r = [v for v in r[::2] for _ in (0, 1)]
                if r != o:
                    bad += 1
                    print(f"{mode} size {band[0]} banks {band[1]:02x} ctl {band[2]:02x}{' attached' if band[3] else ''}\n  ref  {runs(r)}\n  ours {runs(o)}")
    print(f"{bad} of {len(MODES) * len(BANDS)} bands differ")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
