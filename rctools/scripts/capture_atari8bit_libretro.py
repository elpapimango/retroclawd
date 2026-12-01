#!/usr/bin/env python3
"""Captures the Atari 8-bit goldens the standalone Atari800 cannot make, with the Atari800 libretro core: S2 (`PRINT 12*34` typed
into BASIC) and S3-cas (a cassette boot, the 256 bytes at $4000 its program writes).

    capture_atari8bit_libretro.py MACHINE [--cas atari800-boot.cas] [--core atari800_libretro.dll] [--goldens DIR]

The standalone Atari800 7.2.1 used for the other goldens takes no printable keys from its monitor or SDL automation, so S2 comes
from the same program as a libretro core (Atari800 7.0.0 4e7fbc7, RetroArch's build), driven by `libretro_run.py --type`: a black
box, run without content so the machine boots its own OS and BASIC. Settings and why:

* `atari800_os_* = AltirraOS`, `atari800_basic_version = Altirra BASIC`: the core's built-in replacements, the same AltirraOS and
  Altirra BASIC 1.59 the manifests boot (Atari800's sources; the banner is identical).
* `atari800_sioaccel = disabled`: with SIO acceleration the core skips the OS's attempt to boot from the absent disk and takes keys
  from about frame 40; without it the OS waits for its serial time-outs as the machine does, and keys typed before about frame 185
  are lost in both emulators alike (checked key by key from frame 140 to 190). Typing starts at frame 250.
* `atari800_resolution = 336x240`, the standalone capture's frame size.
* S3-cas: the tape is the content and the keys are the scenario's own: START (the core's F4) held from power-on to frame 60 and
  Space pressed at frame 120, after the OS's beep. The core's `atari800_cassboot` option is left off: on its 400/800 it does not
  hold START and the tape is never read. BASIC is left out; the RAM is read after CAS_FRAMES frames through the core's system RAM.

The core's machines: atari-800 is `400/800 (OS B)`, atari-800xl and atari-65xe `800XL (64K)` (the core has no 65XE; both are 64K XL
OS machines), atari-130xe `130XE (128K)`. Writes MACHINE/S2-{pal,ntsc}.png (and S3-cas-{pal,ntsc}.bin) below the goldens folder
and prints their SHA-256. Standard library only (the frontend too)."""
import argparse
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SYSTEMS = {
    "atari-800": ("400/800 (OS B)", "atari800_os_800"),
    "atari-800xl": ("800XL (64K)", "atari800_os_xl"),
    "atari-65xe": ("800XL (64K)", "atari800_os_xl"),
    "atari-130xe": ("130XE (128K)", "atari800_os_xl"),
}
TYPE_AT = 250
FRAMES = 500
CAS_FRAMES = 2000
CAS_START, CAS_LEN = 0x4000, 256


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("machine", choices=sorted(SYSTEMS))
    ap.add_argument("--core", default=os.environ.get("RC_ATARI800_CORE", "atari800_libretro.dll"))
    ap.add_argument("--cas", help="also capture S3-cas from this boot tape (scenarios/build.sh makes atari800-boot.cas)")
    ap.add_argument("--goldens", default=os.environ.get("RC_GOLDENS", str(HERE.parent.parent.parent / "goldens")))
    a = ap.parse_args()
    system, os_option = SYSTEMS[a.machine]
    out_dir = Path(a.goldens) / a.machine
    out_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as sysdir:
        for region in ("pal", "ntsc"):
            out = out_dir / f"S2-{region}.png"
            cmd = [sys.executable, "-I", str(HERE / "libretro_run.py"), a.core, "--no-game", "--system-dir", sysdir,
                   "--frames", str(FRAMES),
                   "--option", f"atari800_system={system}",
                   "--option", f"atari800_ntscpal={region.upper()}",
                   "--option", f"{os_option}=AltirraOS",
                   "--option", "atari800_basic_version=Altirra BASIC",
                   "--option", "atari800_internalbasic=enabled",
                   "--option", "atari800_sioaccel=disabled",
                   "--option", "atari800_resolution=336x240",
                   "--type", f"{TYPE_AT}:PRINT 12*34\\n", "--symbols", "raw",
                   "--out-frame", str(out)]
            r = subprocess.run(cmd, capture_output=True, text=True)
            if r.returncode != 0 or not out.is_file():
                raise SystemExit(f"{out}: the core run failed: {r.stderr[-400:]}")
            print(f"{out}  {hashlib.sha256(out.read_bytes()).hexdigest()}")
            if not a.cas:
                continue
            ram = Path(sysdir) / "ram.bin"
            out = out_dir / f"S3-cas-{region}.bin"
            cmd = [sys.executable, "-I", str(HERE / "libretro_run.py"), a.core, str(Path(a.cas).resolve()), "--system-dir", sysdir,
                   "--frames", str(CAS_FRAMES),
                   "--option", f"atari800_system={system}",
                   "--option", f"atari800_ntscpal={region.upper()}",
                   "--option", f"{os_option}=AltirraOS",
                   "--option", "atari800_internalbasic=disabled",
                   "--option", "atari800_sioaccel=disabled",
                   "--option", "atari800_cassboot=disabled",
                   "--key-hold", "1:60:285", "--key-hold", "120:126:32",
                   "--out-ram", str(ram)]
            r = subprocess.run(cmd, capture_output=True, text=True)
            if r.returncode != 0 or not ram.is_file():
                raise SystemExit(f"{out}: the core run failed: {r.stderr[-400:]}")
            out.write_bytes(ram.read_bytes()[CAS_START:CAS_START + CAS_LEN])
            print(f"{out}  {hashlib.sha256(out.read_bytes()).hexdigest()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
