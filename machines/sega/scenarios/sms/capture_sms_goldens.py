#!/usr/bin/env python3
"""Captures the pictures `machines/sega/sms.manifest.toml` compares with, from Genesis Plus GX (libretro), and prints their SHA-256.

    capture_sms_goldens.py [--goldens DIR] [--roms DIR]    (defaults: ../goldens and software/roms relative to the checkout)

The games are the owner's dumps (never committed), found below --roms as sms/NAME; no BIOS is used on either side. The goldens
are never committed; each is pinned by hash in the manifest, which is how a changed capture is noticed. Environment: RC_LIBRETRO_CORES
(the RetroArch cores folder), RC_FIRMWARE_DIR (its system folder)."""
import argparse, hashlib, os, subprocess, sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[4]
CORES = Path(os.environ.get("RC_LIBRETRO_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
SYSTEM = Path(os.environ.get("RC_FIRMWARE_DIR", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\system"))
RUNNER = REPO / "rctools" / "scripts" / "libretro_run.py"

# (golden file, game below roms/, frame)
PICTURES = [
    ("sms-alexkidd-60.png", "sms/Alex Kidd in Miracle World (Brazil) [p1][!].sms", 60),
    ("sms-alexkidd-300.png", "sms/Alex Kidd in Miracle World (Brazil) [p1][!].sms", 300),
    ("sms-alien-syndrome-900.png", "sms/Alien Syndrome (UE) [!].sms", 900),
    ("sms-after-burner-900.png", "sms/After Burner (UE) [!].sms", 900),
    ("sms-action-fighter-900.png", "sms/Action Fighter (UE) [!].sms", 900),
    ("sms-alien3-900.png", "sms/Alien 3 (UE) [!].sms", 900),
    ("sms-alien-storm-900.png", "sms/Alien Storm (UE) [!].sms", 900),
    ("sms-alf-900.png", "sms/ALF (UE) [!].sms", 900),
]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--goldens", default=str(REPO.parent / "goldens"))
    ap.add_argument("--roms", default=str(REPO / "software" / "roms"))
    args = ap.parse_args()
    out = Path(args.goldens) / "sms"
    out.mkdir(parents=True, exist_ok=True)
    core = CORES / "genesis_plus_gx_libretro.dll"
    for name, game, frame in PICTURES:
        target = out / name
        cmd = [sys.executable, "-I", str(RUNNER), str(core), str(Path(args.roms) / game), "--frames", str(frame),
               "--system-dir", str(SYSTEM), "--out-frame", str(target)]
        subprocess.run(cmd, check=True, capture_output=True, text=True, timeout=900)
        print(f"{name:30} {hashlib.sha256(target.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
