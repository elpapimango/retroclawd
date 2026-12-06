#!/usr/bin/env python3
"""Runs the PUAE libretro core (RetroArch's build) as the Amiga reference: a black box, driven by `libretro_run.py`, every option that changes the
machine pinned so a capture is reproducible. Writes a frame (PNG) and/or the chip RAM and prints their SHA-256.

    capture_amiga_puae.py MODEL KICKSTART [--frames N] [--adf FILE] [--out-frame F.png] [--out-ram R.bin] [--region pal|ntsc]
                          [--chip N] [--slow N] [--fast N] [--core puae_libretro.dll] [--system-dir DIR] [--print-options]

MODEL is a core model name (A500, A500OG, A500ECS, A500PLUS, A1200...). KICKSTART is the file name the core looks for in the system folder
(kick34005.A500 = 1.3, kick37175.A500 = 2.04, kick40068.A1200 = 3.1); the system folder is prepared from the firmware cache of `rcd` (RomM firmware
ids 280, 281, 286) when --system-dir is not given. The core's option units, found 2026-12-03 by RAM dump sizes: puae_chipmem_size counts 512 KiB
(1 = 512 KiB), puae_fastmem_size counts MiB; puae_bogomem_size's unit is not confirmed here (a probe settles it: see machines/amiga/docs).
`--out-ram` is the chip RAM only (RETRO_MEMORY_SYSTEM_RAM): slow and fast RAM are not in it.

Pinned options and why:
* puae_cpu_compatibility=exact: the cycle-exact 68000 mode, the one the machine here follows.
* puae_immediate_blits=waiting, puae_collision_level=playfields: the blitter takes its time and collisions are the A500's; neither "immediate" nor "full".
* puae_video_standard, puae_video_resolution/vresolution, puae_crop=disabled: a fixed picture window for comparison.
* puae_floppy_speed=100, puae_floppy_multidrive=disabled, puae_use_whdload=disabled: the disk runs at real speed; no WHDLoad glue on a plain ADF.
* puae_sound_interpol=none, puae_sound_filter=off: the core adds no filtering of its own to the audio it writes (--out-audio).
Standard library only."""
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CACHE = Path(os.environ.get("RETROCLAWD_CACHE_DIR") or Path(os.environ.get("LOCALAPPDATA", Path.home())) / "retroclawd" / "cache")
RETROARCH = Path(os.environ.get("RC_RETROARCH", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64"))
KICKSTARTS = {"kick34005.A500": "280", "kick37175.A500": "281", "kick33180.A500": "279", "kick40068.A1200": "286", "kick39106.A1200": "283"}


def options(a):
    opts = {
        "puae_model": a.model,
        "puae_kickstart": a.kickstart,
        "puae_video_standard": "PAL" if a.region == "pal" else "NTSC",
        "puae_cpu_compatibility": "exact",
        "puae_immediate_blits": "waiting",
        "puae_collision_level": "playfields",
        "puae_floppy_speed": "100",
        "puae_floppy_multidrive": "disabled",
        "puae_use_whdload": "disabled",
        "puae_crop": "disabled",
        "puae_video_resolution": "auto",
        "puae_video_vresolution": "auto",
        # audio: the core's own interpolation and filter are off so a capture is the chip's output (the A500 LED filter is the program's)
        "puae_sound_interpol": "none",
        "puae_sound_filter": "off",
        "puae_sound_stereo_separation": "100%",
    }
    if a.chip is not None:
        opts["puae_chipmem_size"] = str(a.chip)
    if a.slow is not None:
        opts["puae_bogomem_size"] = str(a.slow)
    if a.fast is not None:
        opts["puae_fastmem_size"] = str(a.fast)
    return opts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("model")
    ap.add_argument("kickstart")
    ap.add_argument("--frames", type=int, default=400)
    ap.add_argument("--adf")
    ap.add_argument("--region", choices=["pal", "ntsc"], default="pal")
    ap.add_argument("--chip", type=int, help="puae_chipmem_size (units of 512 KiB)")
    ap.add_argument("--slow", type=int, help="puae_bogomem_size")
    ap.add_argument("--fast", type=int, help="puae_fastmem_size (MiB)")
    ap.add_argument("--out-frame")
    ap.add_argument("--out-ram")
    ap.add_argument("--out-audio", help="the core's audio as a 16-bit stereo WAV (its own interpolation and filter are pinned off)")
    ap.add_argument("--core", default=str(RETROARCH / "cores" / "puae_libretro.dll"))
    ap.add_argument("--system-dir")
    ap.add_argument("--print-options", action="store_true")
    ap.add_argument("--type", action="append", default=[], metavar="FRAME:TEXT", help="type TEXT on the keyboard from FRAME (libretro_run.py --type)")
    ap.add_argument("--lr", action="append", default=[], metavar="ARG", help="a libretro_run.py argument passed on as given, e.g. --lr=--device --lr=0=1 (repeat)")
    ap.add_argument("--input", help="a libretro_run.py input script (RetroPad port 1 changes by frame)")
    ap.add_argument("--opt", action="append", default=[], metavar="KEY=VALUE", help="another core option, e.g. puae_cpu_model=68040")
    a = ap.parse_args()
    opts = options(a)
    for kv in a.opt:
        k, _, v = kv.partition("=")
        opts[k] = v
    if a.print_options:
        for k, v in opts.items():
            print(f"{k} = {v}")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        sysdir = a.system_dir
        if not sysdir:
            sysdir = tmp
            fw = KICKSTARTS.get(a.kickstart)
            src = CACHE / "romm" / f"fw-{fw}" / a.kickstart if fw else None
            if not src or not src.is_file():
                raise SystemExit(f"no {a.kickstart} in the firmware cache: run `rcd` with --rom romm:fw/{fw} once, or give --system-dir")
            shutil.copy(src, Path(sysdir) / a.kickstart)
        cmd = [sys.executable, "-I", str(HERE / "libretro_run.py"), a.core]
        cmd += [str(Path(a.adf).resolve())] if a.adf else ["--no-game"]
        cmd += ["--system-dir", str(sysdir), "--frames", str(a.frames)]
        for k, v in opts.items():
            cmd += ["--option", f"{k}={v}"]
        cmd += [x for l in a.lr for x in l.split(None, 1)] if False else a.lr
        for t in a.type:
            cmd += ["--type", t]
        if a.input:
            cmd += ["--input", a.input]
        if a.out_frame:
            cmd += ["--out-frame", a.out_frame]
        if a.out_ram:
            cmd += ["--out-ram", a.out_ram]
        if a.out_audio:
            cmd += ["--out-audio", a.out_audio]
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(f"the core run failed: {r.stderr[-400:]}")
    for f in (a.out_frame, a.out_ram, a.out_audio):
        if f:
            if not Path(f).is_file():
                raise SystemExit(f"{f}: not written")
            print(f"{f}  {hashlib.sha256(Path(f).read_bytes()).hexdigest()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
