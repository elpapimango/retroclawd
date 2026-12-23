#!/usr/bin/env python3
"""Compares the A500's chip bus contention with the reference's, case by case (`gen_slot_probe.py`).

    slot_check.py [--part dma|blit|line|all] [--only SUBSTRING]

Prints `case | reference | ours | ratio` in 68000 clocks (per loop iteration; a line blit: in all) and exits 1 if any ratio is outside 0.95-1.05."""
import argparse
import json
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent.parent.parent / "target" / "amiga"


def measure(part):
    name = f"slot_{part}"
    asm, meta = OUT / f"{name}.s", OUT / f"{name}.json"
    subprocess.run([sys.executable, HERE / "gen_slot_probe.py", asm, meta, "--part", part], check=True)
    for who in ("puae", "ours"):
        (OUT / f"{name}.{who}.ram").unlink(missing_ok=True)
    r = subprocess.run([sys.executable, HERE / "run_probe.py", asm, "--frames", "900", "--ours", "--len", "4"], capture_output=True, text=True)
    info = json.loads(meta.read_text())
    values = []
    for who in ("puae", "ours"):
        ram = OUT / f"{name}.{who}.ram"
        data = ram.read_bytes() if ram.exists() else b""
        if data[0x40000:0x40004] != bytes.fromhex("600df00d"):
            raise SystemExit(f"{part}: the probe did not finish ({who})\n{r.stdout[-600:]}{r.stderr[-600:]}")
        words = struct.unpack_from(f">{len(info['cases'])}H", data, 0x40004)
        values.append([w * 10 / info["n"] for w in words])
    return info["cases"], values[0], values[1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--part", choices=["dma", "blit", "line", "all"], default="all")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    bad = total = 0
    for part in ["line", "dma", "blit"] if a.part == "all" else [a.part]:
        cases, ref, ours = measure(part)
        for case, r, o in zip(cases, ref, ours):
            if a.only not in case:
                continue
            ratio = o / r if r else 0.0
            ok = 0.95 <= ratio <= 1.05
            total += 1
            bad += not ok
            print(f"{case:45} | {r:8.1f} | {o:8.1f} | {ratio:4.2f}{'' if ok else '  FAIL'}")
    print(f"{total - bad} of {total} within 5 %")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
