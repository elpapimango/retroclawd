#!/usr/bin/env python3
"""Compares the A1200's speed with the reference's, case by case (`gen_speed_probe.py`).

    speed_check.py [--dma off|lores8|hires4|all] [--only SUBSTRING]

Prints `place | body | reference | ours | ratio` in 68EC020 clocks per loop iteration and exits 1 if any ratio is outside 0.8-1.2. KS1200 (or RC_KICKSTART)
names the Kickstart 3.1 image."""
import argparse
import json
import os
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent.parent.parent / "target" / "amiga"


def measure(dma, env):
    name = f"speed_{dma}"
    asm, meta = OUT / f"{name}.s", OUT / f"{name}.json"
    subprocess.run([sys.executable, HERE / "gen_speed_probe.py", asm, meta, "--dma", dma], check=True)
    # results of an earlier run must not stand in for a run that failed
    for who in ("puae", "ours"):
        (OUT / f"{name}.{who}.ram").unlink(missing_ok=True)
    r = subprocess.run([sys.executable, HERE / "run_probe.py", asm, "--frames", "1200", "--ours", "--model", "A1200", "--ks", "kick40068.A1200", "--chip", "4",
                        "--slow", "0", "--fast", "2", "--len", "4"], env=env, capture_output=True, text=True)
    info = json.loads(meta.read_text())
    values = []
    for who in ("puae", "ours"):
        ram = OUT / f"{name}.{who}.ram"
        data = ram.read_bytes() if ram.exists() else b""
        if data[0x40000:0x40004] != bytes.fromhex("600df00d"):
            raise SystemExit(f"{dma}: the probe did not finish ({who})\n{r.stdout[-400:]}{r.stderr[-400:]}")
        words = struct.unpack_from(f">{len(info['cases'])}H", data, 0x40004)
        values.append([w * 20 / info["n"] for w in words])
    return info["cases"], values[0], values[1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dma", choices=["off", "lores8", "hires4", "all"], default="off")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    kickstart = os.environ.get("KS1200") or os.environ.get("RC_KICKSTART")
    if not kickstart:
        raise SystemExit("set KS1200 to the Kickstart 3.1 image")
    env = dict(os.environ, RC_KICKSTART=kickstart)
    OUT.mkdir(parents=True, exist_ok=True)
    bad = total = 0
    for dma in ["off", "lores8", "hires4"] if a.dma == "all" else [a.dma]:
        cases, ref, ours = measure(dma, env)
        print(f"--- DMA {dma}")
        for (place, body), r, o in zip(cases, ref, ours):
            if a.only not in f"{place} {body}":
                continue
            ratio = o / r if r else 0.0
            ok = 0.8 <= ratio <= 1.2
            total += 1
            bad += not ok
            print(f"{place:14} | {body:20} | {r:7.1f} | {o:7.1f} | {ratio:4.2f}{'' if ok else '  FAIL'}")
    print(f"{total - bad} of {total} within 20 %")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
