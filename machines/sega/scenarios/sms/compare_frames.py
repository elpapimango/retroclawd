#!/usr/bin/env python3
"""compare_frames.py ROM FRAME [FRAME ...] [--model sega-game-gear] [--bios FILE] [--core NAME] [--keep DIR]

Runs the reference core (Genesis Plus GX through tests/refharness, a black box) and our rcd on the same ROM and compares the
pictures at the given frames (0-based). Prints, per frame, the number of differing pixels and the largest channel difference,
and the first differing pixel. Environment: RC_LIBRETRO_CORES, RC_FIRMWARE_DIR (as software/env.sh), RCD and REFHARNESS
(paths of the two executables; default the release builds in $CARGO_TARGET_DIR)."""
import os, subprocess, sys, tempfile
from PIL import Image

args = sys.argv[1:]
opts = {"--model": "sega-master-system", "--bios": None, "--core": "genesis_plus_gx", "--keep": "software/out/sms"}
frames, rom = [], None
i = 0
while i < len(args):
    if args[i] in opts:
        opts[args[i]] = args[i + 1]; i += 2
    elif rom is None:
        rom = args[i]; i += 1
    else:
        frames.append(int(args[i])); i += 1
target = os.environ.get("CARGO_TARGET_DIR", "target")
rcd = os.environ.get("RCD", f"{target}/release/rcd.exe")
rh = os.environ.get("REFHARNESS", f"{target}/release/refharness.exe")
cores = os.environ["RC_LIBRETRO_CORES"]; system = os.environ["RC_FIRMWARE_DIR"]
keep = opts["--keep"]; os.makedirs(keep, exist_ok=True)
last = max(frames) + 1

ref_args = [rh, f"{cores}\\{opts['--core']}_libretro.dll", rom, "--frames", str(last), "--system-dir", system]
for f in frames:
    ref_args += ["--ppm-at", f"{f}:{keep}/ref_{f}.ppm"]
subprocess.run(ref_args, check=True, stdout=subprocess.DEVNULL)

our = [rcd, opts["--model"], "--headless", "--frames", str(last), "--rom", rom]
if opts["--bios"]:
    our += ["--bios", "on", "--rom-bios", opts["--bios"]]
for f in frames:
    our += ["--at", f"{f}:screenshot={keep}/our_{f}.png"]
subprocess.run(our, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

worst = 0
for f in frames:
    a = Image.open(f"{keep}/ref_{f}.ppm").convert("RGB")
    b = Image.open(f"{keep}/our_{f}.png").convert("RGB")
    if a.size != b.size:
        print(f"frame {f}: size differs, reference {a.size}, ours {b.size}"); worst = 1; continue
    pa, pb = a.load(), b.load()
    # the reference core hands over RGB565: ours is brought to the same precision before comparing
    q5 = lambda v: (v >> 3) << 3 | v >> 5
    q6 = lambda v: (v >> 2) << 2 | v >> 6
    quant = lambda p: (q5(p[0]), q6(p[1]), q5(p[2]))
    n = m = 0; first = None
    for y in range(a.size[1]):
        for x in range(a.size[0]):
            d = max(abs(p - q) for p, q in zip(pa[x, y], quant(pb[x, y])))
            if d:
                n += 1; m = max(m, d)
                if first is None: first = (x, y, pa[x, y], quant(pb[x, y]))
    print(f"frame {f}: {n} of {a.size[0]*a.size[1]} pixels differ, max channel difference {m}" + (f", first at {first}" if first else ""))
    worst = max(worst, n)
sys.exit(1 if worst else 0)
