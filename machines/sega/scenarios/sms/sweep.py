#!/usr/bin/env python3
"""Compares every Master System or Game Gear ROM of a folder with Genesis Plus GX at a few frames, many games at once.

    python sweep.py ROMDIR --core DLL --system DIR [--frames 120,400,900] [--only TEXT] [--out DIR] [--rcd EXE] [--harness EXE]

A picture that differs is also compared with the reference's four frames before and after: "shift +1" means that ours equals the
reference's next frame, so the two disagree about time and not about what is drawn. The totals come last. `--out` keeps the pictures
of the games that differ (`GAME-FRAME-ours.png`, `-ref.png`).
"""
import argparse, concurrent.futures, os, pathlib, re, subprocess, tempfile
from PIL import Image, ImageChops

ap = argparse.ArgumentParser()
ap.add_argument("roms", type=pathlib.Path)
ap.add_argument("--core", required=True)
ap.add_argument("--system", required=True)
ap.add_argument("--frames", default="120,400,900")
ap.add_argument("--only", default="")
ap.add_argument("--out", type=pathlib.Path)
ap.add_argument("--rcd", default="target/release/rcd.exe")
ap.add_argument("--harness", default="target/release/refharness.exe")
ap.add_argument("--ref-option", action="append", default=[], help="an option for the core, key=value")
ap.add_argument("--ours", action="append", default=[], help="an argument for our side, --ours=--console-region=japan")
ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 4) // 2))
a = ap.parse_args()
a.rcd, a.harness = os.path.abspath(a.rcd), os.path.abspath(a.harness)
FRAMES = [int(f) for f in a.frames.split(",")]
NEAR = 4
# the core hands over RGB565
LUT = [(v >> 3) << 3 | v >> 5 for v in range(256)] + [(v >> 2) << 2 | v >> 6 for v in range(256)] + [(v >> 3) << 3 | v >> 5 for v in range(256)]


def differing(p, q):
    if p.size != q.size:
        return p.size[0] * p.size[1]
    r, g, b = ImageChops.difference(p, q).split()
    m = ImageChops.lighter(ImageChops.lighter(r, g), b)
    return p.size[0] * p.size[1] - m.histogram()[0]


def one(rom):
    model = {".gg": "sega-game-gear", ".sg": "sega-sg-1000"}.get(rom.suffix.lower(), "sega-master-system")
    near = sorted({f + d for f in FRAMES for d in range(-NEAR, NEAR + 1)})
    last = max(near) + 1
    with tempfile.TemporaryDirectory() as t:
        ref = [a.harness, a.core, str(rom), "--frames", str(last), "--system-dir", a.system]
        ours = [a.rcd, model, "--headless", "--frames", str(max(FRAMES) + 1), "--rom", str(rom)]
        if model != "sega-sg-1000":
            ours += ["--sram", f"{t}/sram"]
        ours += a.ours
        for o in a.ref_option:
            ref += ["--option", o]
        for f in near:
            ref += ["--ppm-at", f"{f}:{t}/r{f}.ppm"]
        for f in FRAMES:
            ours += ["--at", f"{f}:screenshot={t}/o{f}.png"]
        for cmd in (ref, ours):
            p = subprocess.run(cmd, capture_output=True, text=True, errors="replace")
            if p.returncode:
                return rom.stem, None, (p.stderr.strip().splitlines() or ["failed"])[-1][:120]
        rows = []
        pictures = {f: Image.open(f"{t}/r{f}.ppm").convert("RGB") for f in near}
        for f in FRAMES:
            mine = Image.open(f"{t}/o{f}.png").convert("RGB").point(LUT)
            n = differing(mine, pictures[f])
            shift = 0
            if n:
                order = sorted(range(-NEAR, NEAR + 1), key=abs)
                best = min(order, key=lambda d: differing(mine, pictures[f + d]))
                shift = (best, differing(mine, pictures[f + best]))
                if a.out:
                    a.out.mkdir(parents=True, exist_ok=True)
                    name = re.sub(r"[^A-Za-z0-9]+", "_", rom.stem)[:40]
                    mine.save(a.out / f"{name}-{f}-ours.png")
                    pictures[f].save(a.out / f"{name}-{f}-ref.png")
            rows.append((f, n, shift))
        return rom.stem, rows, ""


roms = sorted(p for p in a.roms.iterdir() if p.suffix.lower() in (".sms", ".gg", ".sg") and a.only.lower() in p.name.lower())
same = timing = picture = failed = 0
with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
    for name, rows, error in pool.map(one, roms):
        if rows is None:
            failed += 1
            print(f"FAILED   {name[:50]:50} {error}")
        elif not any(n for _, n, _ in rows):
            same += 1
        else:
            late = all(not n or s[1] == 0 for _, n, s in rows)
            timing += late
            picture += not late
            text = "  ".join(f"{f}: {n}" + (f" (shift {s[0]:+} leaves {s[1]})" if n else "") for f, n, s in rows)
            print(f"{'time    ' if late else 'PICTURE '} {name[:50]:50} {text}")
print(f"{len(roms)} games: {same} identical, {timing} differ in time only, {picture} in the picture, {failed} could not be compared")
