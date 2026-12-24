#!/usr/bin/env python3
"""Captures the pictures `sega-32x.manifest.toml` compares with, from PicoDrive (libretro), and prints their SHA-256.

    capture_32x_goldens.py [--goldens DIR]        (default ../goldens relative to the application checkout)

Paths: RC_ORACLE_CORES (the RetroArch cores folder), RC_SEGA_SOFTWARE (default machines/sega/software; its `32x` holds the games and
`32x/bios` the three BIOS files). The goldens are never committed; the manifest pins each by its hash."""
import argparse
import hashlib
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SEGA = HERE.parent
REPO = SEGA.parent.parent
CORES = Path(os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
SOFT = Path(os.environ.get("RC_SEGA_SOFTWARE", SEGA / "software")) / "32x"

# (golden file, game, frame)
PICTURES = [
    ("S1-vracing-240.png", "Virtua Racing Deluxe (USA).32x", 240),
    ("S3-doom-540.png", "Doom (Japan, USA).32x", 540),
    ("S3-blackthorne-540.png", "more/Blackthorne (USA).32x", 540),
    ("S3-primalrage-360.png", "more/Primal Rage (USA, Europe).32x", 360),
    ("S3-kolibri-1020.png", "Kolibri (USA, Europe).32x", 1020),
]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--goldens", default=str(REPO.parent / "goldens"))
    out = Path(ap.parse_args().goldens) / "sega-32x"
    out.mkdir(parents=True, exist_ok=True)
    for name, game, frame in PICTURES:
        target = out / name
        cmd = [sys.executable, "-I", str(REPO / "rctools/scripts/libretro_run.py"), str(CORES / "picodrive_libretro.dll"), str(SOFT / game),
               "--frames", str(frame), "--system-dir", str(SOFT / "bios"), "--out-frame", str(target)]
        subprocess.run(cmd, check=True, capture_output=True, text=True, timeout=900)
        print(f"{name:24} {hashlib.sha256(target.read_bytes()).hexdigest()}")


main()
