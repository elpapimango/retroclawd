#!/usr/bin/env python3
"""Builds the low and high goldens of `envelope` scenarios: Hatari 2.6.1 does not give the same dump twice for these probes
(the phase of its floppy index, interrupt and DMA timing changes from run to run), so one capture is one sample. This runs a
scenario's capture N times and writes, per number (laid out by the scenario's `header` and `record`), the least and the
greatest value over the runs and the pinned golden, next to the golden as NAME-low.bin and NAME-high.bin; it prints their pins.

    envelope_goldens.py MANIFEST ID... [--runs 30] [--goldens DIR] [--runs-dir DIR] [--hatari PATH] [--key-fields 0,1]

--key-fields names record fields (counted from 0 within the scenario's `record`) that must equal the golden's in every run
used: a run whose records are laid out differently (a probe that wrote one record fewer in its first, partial frame) is
left out instead of being compared number by number with the wrong records.

The runs are kept in --runs-dir (default: DIR/hatari-runs) as ID_k.bin and reused. Nothing here is committed but the script.
Paths: RC_GOLDENS, RC_HATARI; the firmware is EmuTOS from retroclawd's firmware cache (192K UK for the ST and Mega ST, 256K
UK for the STE), the same files the goldens were made with.
"""
import argparse
import hashlib
import os
import subprocess
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
CAPTURE = REPO / "rctools" / "scripts" / "capture_hatari_mem.py"
CACHE = Path(os.environ.get("LOCALAPPDATA", "")) / "retroclawd" / "cache" / "firmware"
ROMS = {"st": "904ea9dc09ff8286f6e0272c12255dfe85beb17a", "megast": "904ea9dc09ff8286f6e0272c12255dfe85beb17a",
        "ste": "b9dba5346cdd237fe4ba8d89d04bc4d82e4eec72"}


def layout(length, header, record, word_bytes):
    sizes = record or [word_bytes]
    out, at, i = [], header, 0
    while at < length:
        z = min(sizes[i % len(sizes)], length - at)
        out.append((at, z))
        at += z
        i += 1
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("manifest")
    ap.add_argument("ids", nargs="+")
    ap.add_argument("--runs", type=int, default=30)
    ap.add_argument("--goldens", default=os.environ.get("RC_GOLDENS") or str(REPO.parent / "goldens"))
    ap.add_argument("--runs-dir")
    ap.add_argument("--hatari", default=os.environ.get("RC_HATARI", "hatari"))
    ap.add_argument("--key-fields", default="")
    a = ap.parse_args()
    man = tomllib.load(open(a.manifest, "rb"))
    machine = {"atari-st": "st", "atari-ste": "ste", "atari-mega-st": "megast"}[man["machine"]]
    rom = CACHE / f"{ROMS[machine]}.bin"
    runs_dir = Path(a.runs_dir or Path(a.goldens) / "hatari-runs")
    runs_dir.mkdir(parents=True, exist_ok=True)
    for sid in a.ids:
        s = next(x for x in man["scenario"] if x["id"] == sid)
        c = s.get("compare", {})
        golden_path = Path(a.goldens) / s["golden"]
        golden = golden_path.read_bytes()
        disk = REPO / "machines" / s["files"]["disk"]
        dumps = [golden]
        rec = c.get("record", [])
        key = {int(k) for k in a.key_fields.split(",") if k}
        keys = [f for i, f in enumerate(layout(len(golden), c.get("header", 0), rec, c.get("word_bytes", 2)))
                if rec and i % len(rec) in key]
        # the scenario's monitor: a probe made for the mono monitor is captured on one
        args = s.get("args", [])
        monitor = args[args.index("--monitor") + 1] if "--monitor" in args else "rgb"
        for k in range(a.runs):
            out = runs_dir / f"{sid}_{k}.bin"
            if not out.exists():
                subprocess.run([sys.executable, "-I", str(CAPTURE), str(rom), str(disk), str(s["frames"]), hex(s["start"]),
                                str(s["len"]), str(out), "--hatari", a.hatari, "--machine", machine,
                                "--monitor", "mono" if monitor == "mono" else "rgb"], check=True,
                               capture_output=True, timeout=900)
            d = out.read_bytes()
            if len(d) == len(golden) and d[:c.get("header", 0)] == golden[:c.get("header", 0)] and all(
                    d[at:at + z] == golden[at:at + z] for at, z in keys):
                dumps.append(d)
        low, high = bytearray(golden), bytearray(golden)
        for at, z in layout(len(golden), c.get("header", 0), c.get("record", []), c.get("word_bytes", 2)):
            vals = [int.from_bytes(d[at:at + z], "big") for d in dumps]
            low[at:at + z] = min(vals).to_bytes(z, "big")
            high[at:at + z] = max(vals).to_bytes(z, "big")
        stem = golden_path.with_suffix("")
        for name, data in ((f"{stem.name}-low.bin", low), (f"{stem.name}-high.bin", high)):
            (golden_path.parent / name).write_bytes(bytes(data))
            rel = Path(s["golden"]).parent / name
            print(f"{sid} {len(dumps)} dumps  {rel.as_posix():40} {hashlib.sha256(bytes(data)).hexdigest()}")


if __name__ == "__main__":
    main()
