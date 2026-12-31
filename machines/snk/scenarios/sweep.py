#!/usr/bin/env python3
"""Runs Neo Geo sets here and in FinalBurn Neo and compares their pictures, many games at once.

    python sweep.py SET.zip... [--frames 600,1200,2400,3600] [--out DIR] [--rcd EXE] [--bios neogeo.zip]

The two differ in time (their frames, their start-up), so each of our pictures is compared with the reference's every 5 frames for a
second before and after, and the closest counts. A game is `same` where that mean difference per channel is under 2 levels, `near`
under 10; the others need eyes: `--out` keeps `GAME-FRAME.png`, ours on the left and the closest of the reference's on the right.
Paths: RC_ORACLE_CORES and RC_ORACLE_SYSTEM as in capture_neogeo_goldens.py.
"""
import argparse, concurrent.futures, os, pathlib, subprocess, tempfile
from PIL import Image, ImageChops, ImageStat

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
CORES = os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores")
SYSTEM = os.environ.get("RC_ORACLE_SYSTEM", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\system")

ap = argparse.ArgumentParser()
ap.add_argument("sets", nargs="+", type=pathlib.Path)
ap.add_argument("--frames", default="600,1200,2400,3600")
ap.add_argument("--out", type=pathlib.Path)
ap.add_argument("--rcd", default=str(REPO / "target/release/rcd.exe"))
ap.add_argument("--harness", default=str(REPO / "target/release/refharness.exe"))
ap.add_argument("--bios", default=str(HERE.parent / "roms/neogeo.zip"))
ap.add_argument("--machine", default="snk-neo-geo-mvs")
ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 4) // 2))
a = ap.parse_args()
FRAMES = [int(f) for f in a.frames.split(",")]
NEAR = range(-60, 61, 5)


def middle(im):
    """The 304 columns both show: the reference cuts 8 at each side for some games."""
    im = im.convert("RGB")
    return im.crop((8, 0, 312, 224)) if im.width == 320 else im


def one(path):
    game = path.stem
    with tempfile.TemporaryDirectory() as t:
        ref = [os.path.abspath(a.harness), str(pathlib.Path(CORES) / "fbneo_libretro.dll"), str(path), "--frames", str(max(FRAMES) + 61), "--system-dir", SYSTEM]
        for f in FRAMES:
            for d in NEAR:
                ref += ["--ppm-at", f"{f + d}:{t}/r{f + d}.ppm"]
        ours = [os.path.abspath(a.rcd), a.machine, "--headless", "--frames", str(max(FRAMES) + 1), "--rom", str(path),
                "--rom-bios", f"{a.bios}#*", "--backup-ram", "none"]
        for f in FRAMES:
            ours += ["--at", f"{f}:screenshot={t}/o{f}.png"]
        runs = [subprocess.Popen(c, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace") for c in (ours, ref)]
        texts = [p.communicate()[0].strip().splitlines() for p in runs]
        note = next((l for l in texts[0] if "stop:" in l or "error" in l.lower()), "")
        out = []
        for f in FRAMES:
            try:
                mine = middle(Image.open(f"{t}/o{f}.png"))
            except OSError:
                out.append(None)
                note = note or (texts[0] or ["no picture"])[-1]
                continue
            best = None
            for d in NEAR:
                try:
                    theirs = middle(Image.open(f"{t}/r{f + d}.ppm"))
                except OSError:
                    continue
                if theirs.size != mine.size:
                    continue
                mad = sum(ImageStat.Stat(ImageChops.difference(mine, theirs)).mean) / 3
                if best is None or mad < best[0]:
                    best = (mad, d, theirs)
            if best is None:
                out.append(None)
                note = note or "reference: " + (texts[1] or ["no picture"])[-1]
                continue
            out.append(best[:2])
            if a.out:
                both = Image.new("RGB", (612, 224))
                both.paste(mine, (0, 0))
                both.paste(best[2], (308, 0))
                both.save(a.out / f"{game}-{f}.png")
        return game, out, note[:150]


if a.out:
    a.out.mkdir(parents=True, exist_ok=True)
counts = {"same": 0, "near": 0, "other": 0, "none": 0}
with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
    for game, out, note in ex.map(one, a.sets):
        cells = []
        for r in out:
            kind = "none" if r is None else "same" if r[0] < 2 else "near" if r[0] < 10 else "other"
            counts[kind] += 1
            cells.append("     -     " if r is None else f"{r[0]:5.1f} ({r[1]:+d})")
        print(f"{game:10}", "  ".join(f"{c:>12}" for c in cells), note, flush=True)
print("pictures:", counts)
