#!/usr/bin/env python3
"""tune.py KNOB=v1,v2,... [KNOB=...] -- ROM:FRAME,FRAME ... : the sum of differing pixels against the reference for every combination of
the environment knobs (the cross product of the lists), each over the given ROMs and frames. Reference pictures are made once.
An experiment aid for finding event positions inside a line; the result belongs in constants with a fact row, not in this file."""
import itertools, os, subprocess, sys
from PIL import Image

sep = sys.argv.index("--")
knobs = {k: v.split(",") for k, v in (a.split("=") for a in sys.argv[1:sep])}
jobs = []
for a in sys.argv[sep + 1:]:
    rom, fr = a.rsplit(":", 1)
    jobs.append((rom, [int(x) for x in fr.split(",")]))
target = os.environ.get("CARGO_TARGET_DIR", "target")
rcd, rh = f"{target}/release/rcd.exe", f"{target}/release/refharness.exe"
core = os.environ["RC_LIBRETRO_CORES"] + "\\genesis_plus_gx_libretro.dll"; system = os.environ["RC_FIRMWARE_DIR"]
out = "software/out/sms/tune"; os.makedirs(out, exist_ok=True)
q5 = lambda v: (v >> 3) << 3 | v >> 5
q6 = lambda v: (v >> 2) << 2 | v >> 6

def ref(i, rom, frames):
    args = [rh, core, rom, "--frames", str(max(frames) + 1), "--system-dir", system]
    for f in frames:
        args += ["--ppm-at", f"{f}:{out}/r{i}_{f}.ppm"]
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)

def diff(i, rom, frames, env):
    args = [rcd, "sega-master-system", "--headless", "--frames", str(max(frames) + 1), "--rom", rom]
    for f in frames:
        args += ["--at", f"{f}:screenshot={out}/o{i}_{f}.png"]
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env={**os.environ, **env})
    total = []
    for f in frames:
        a = Image.open(f"{out}/r{i}_{f}.ppm").convert("RGB").load()
        im = Image.open(f"{out}/o{i}_{f}.png").convert("RGB"); b = im.load()
        n = 0
        for y in range(im.size[1]):
            for x in range(im.size[0]):
                p = b[x, y]
                if a[x, y] != (q5(p[0]), q6(p[1]), q5(p[2])):
                    n += 1
        total.append(n)
    return total

for i, (rom, frames) in enumerate(jobs):
    ref(i, rom, frames)
names = list(knobs)
for combo in itertools.product(*[knobs[n] for n in names]):
    env = dict(zip(names, combo))
    per = [diff(i, rom, frames, env) for i, (rom, frames) in enumerate(jobs)]
    print(" ".join(f"{k}={v}" for k, v in env.items()), "total", sum(map(sum, per)), per, flush=True)
