#!/usr/bin/env python3
"""Boots CPC Plus / GX4000 cartridges here and in RetroArch's Caprice32 core (a black box) and compares the pictures.

    compare_plus.py --rcd rcd --core cap32_libretro.dll --out DIR [--machine amstrad-gx4000] [--frames 400,1000,2000] [--jobs 8] GAME.cpr...

The two do not start their games in the same frame, so each of our pictures is compared with the reference's of the 40 frames on
either side and the closest counts. Shown per game and frame: the mean difference of a colour channel (0-255), the share of pixels
that differ by more than 40 in one, and how many frames apart the two are. DIR gets the pictures; the cartridges are the owner's
and never committed."""

import argparse
import concurrent.futures
import pathlib
import subprocess
import sys

from PIL import Image, ImageChops, ImageStat

RUNNER = pathlib.Path(__file__).resolve().parents[4] / "rctools/scripts/libretro_run.py"
OPTIONS = {
    "cap32_gfx_colors": "24bit",
    "cap32_model": "6128+ (experimental)",
    "cap32_ram": "128",
    "cap32_lang_layout": "english",
    "cap32_autorun": "disabled",
}
SPAN = 40
# Our picture has 288 lines, each twice; the core's 272 begin this many of ours down and this many pixels in.
DOWN, RIGHT = 3, 0


def load(path, ours):
    im = Image.open(path).convert("RGB")
    if ours:
        im = im.resize((768, 288), Image.NEAREST).crop((RIGHT, DOWN, 768 + RIGHT, DOWN + 272))
    return im.crop((40, 0, 728, 272))


def difference(a, b):
    d = ImageChops.difference(a, b)
    r, g, bl = d.split()
    worst = ImageChops.lighter(ImageChops.lighter(r, g), bl).histogram()
    return sum(ImageStat.Stat(d).mean) / 3, 100 * sum(worst[41:]) / sum(worst)


def compare(game, args):
    tag = game.stem
    out = args.out / tag
    out.mkdir(parents=True, exist_ok=True)
    for f in args.frames:
        run = subprocess.run([args.rcd, args.machine, "--rom", game, "--headless", "--frames", str(f), "--dump-screen",
                              out / f"ours{f}.png"], capture_output=True, text=True)
        if run.returncode:
            return [f"{tag}: fails here: {(run.stderr or run.stdout).strip().splitlines()[-1]}"]
    wanted = sorted({n for f in args.frames for n in range(f - SPAN, f + SPAN + 1, args.step)})
    cmd = [sys.executable, RUNNER, args.core, game, "--frames", str(wanted[-1])]
    for k, v in OPTIONS.items():
        cmd += ["--option", f"{k}={v}"]
    for n in wanted:
        cmd += ["--frame-at", f"{n}:{out / f'ref{n}.png'}"]
    subprocess.run(cmd, capture_output=True)
    lines = []
    for f in args.frames:
        ours = load(out / f"ours{f}.png", True)
        best = None
        for n in range(f - SPAN, f + SPAN + 1, args.step):
            path = out / f"ref{n}.png"
            if path.exists():
                score = (*difference(ours, load(path, False)), n)
                best = min(best or score, score)
        for n in range(f - SPAN, f + SPAN + 1, args.step):
            if best and n != best[2]:
                (out / f"ref{n}.png").unlink(missing_ok=True)
        flat = " (one colour)" if ours.getcolors(1) else ""
        lines.append(f"{tag} @{f}: " + (f"mean {best[0]:.2f}, {best[1]:.2f}% differ, reference {best[2] - f:+d}{flat}" if best else "no reference picture"))
    return lines


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rcd", default="rcd")
    ap.add_argument("--core", required=True)
    ap.add_argument("--machine", default="amstrad-gx4000", help="amstrad-cpc464plus and -cpc6128plus take a cartridge as well")
    ap.add_argument("--out", type=pathlib.Path, required=True)
    ap.add_argument("--frames", type=lambda s: [int(x) for x in s.split(",")], default=[400, 1000, 2000])
    ap.add_argument("--step", type=int, default=2, help="compare every Nth reference frame")
    ap.add_argument("--jobs", type=int, default=8)
    ap.add_argument("games", nargs="+", type=pathlib.Path)
    args = ap.parse_args()
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for lines in pool.map(lambda g: compare(g, args), args.games):
            print("\n".join(lines), flush=True)


if __name__ == "__main__":
    main()
