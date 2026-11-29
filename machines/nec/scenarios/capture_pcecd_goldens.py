#!/usr/bin/env python3
"""Prepares the media `pcengine-cd.manifest.toml` runs and captures the pictures it compares with from Beetle PCE Fast
(Mednafen's PC Engine core, through its libretro build). Prints the SHA-256 of every golden.

    capture_pcecd_goldens.py [--goldens DIR]

Media (never committed; machines/nec/software/ is ignored):
  software/cd/sfz.chd, software/cd/hd.chd   Space Fantasy Zone and Hyper Dyne SideArms Special, copied from RC_PCECD_DISCS
                                            (default D:\\chd; the owner's CHDs made by rcchd, RomM platform 134)
  software/cd/zw.chd                        Zero Wing, from RC_PCECD_DISCS or else retroclawd's RomM cache (RomM 8782;
                                            `rcd pcengine-cd --disc romm:8782 ...` fills it once)
  software/firmware/syscard*.pce            the System Cards, from RC_ORACLE_SYSTEM (RetroArch's system folder)
  software/cd/tone/test.cue                 a test disc (examples/mkdisc.rs) whose program plays its audio track 1, a
                                            1 kHz square of +-8000 for 2 s (cards/cddrive.asm with a two-command table)

Paths: RC_ORACLE_CORES, RC_ORACLE_SYSTEM, RCASM (retroclawd-tools' rcasm), RC_PCECD_DISCS.
"""
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NEC = HERE.parent
REPO = NEC.parent.parent
CORES = Path(os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
SYSTEM = Path(os.environ.get("RC_ORACLE_SYSTEM", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\system"))
DISCS = Path(os.environ.get("RC_PCECD_DISCS", r"D:\chd"))
RCASM = Path(os.environ.get("RCASM", REPO.parent / "retroclawd-tools" / "target" / "release" / "rcasm.exe"))
RUNNER = REPO / "rctools" / "scripts" / "libretro_run.py"
SOFT = NEC / "software"
CD = SOFT / "cd"
FW = SOFT / "firmware"

GAMES = {"sfz": "Space Fantasy Zone (Japan).chd", "hd": "Hyper Dyne SideArms Special (Japan).chd",
         "zw": "Zero Wing (Japan).chd"}
# a game not in RC_PCECD_DISCS is taken from retroclawd's RomM cache by its RomM id
ROMM_CACHE = Path(os.environ.get("LOCALAPPDATA", "")) / "retroclawd" / "cache" / "romm"
ROMM_IDS = {"zw": 8782}
CARDS = {  # file -> the core's pce_fast_cdbios value
    "syscard1": "System Card 1",
    "syscard2": "System Card 2",
    "syscard2u": "System Card 2 US",
    "syscard3": "System Card 3",
    "syscard3u": "System Card 3 US",
}
RUN = "400 start\n410 -\n"
# (golden, disc, card, frame, input script)
PICTURES = [(f"S1-{c}-300.png", CD / "sfz.chd", c, 300, None) for c in CARDS] + [
    ("S3-sfz-1500.png", CD / "sfz.chd", "syscard3", 1500, RUN),
    ("S3-hd-2400.png", CD / "hd.chd", "syscard3", 2400, RUN),
    ("S2-hd-menu.png", CD / "hd.chd", "syscard3", 2500, RUN + "2450 down\n2460 -\n"),
    # Zero Wing: its title, then two moments of its demo, which follows the reference only with the drive's record pace
    # (fact D16) and the video frame cut to the encoder's (fact V17)
    ("S3-zw-600.png", CD / "zw.chd", "syscard3", 600, RUN),
    ("S3-zw-1300.png", CD / "zw.chd", "syscard3", 1300, RUN),
    ("S3-zw-1700.png", CD / "zw.chd", "syscard3", 1700, RUN),
]


def tone_disc():
    """Builds the tone test disc from cards/cddrive.asm with a table that searches track 1 and plays it."""
    src = (HERE / "cards" / "cddrive.asm").read_text(encoding="utf-8")
    head = src[: src.index("cmds:")]
    table = (
        "cmds:\n"
        "    .byte 10, $D8,$00,$01,0,0,0,0,0,0,$80  ; search track 1\n"
        "    .byte 10, $D9,$02,$02,0,0,0,0,0,0,$80  ; play to track 2, normal\n"
        "    .byte 0\n"
    )
    work = CD / "tone"
    work.mkdir(parents=True, exist_ok=True)
    (work / "cdtone.asm").write_text(head + table, encoding="utf-8")
    subprocess.run([str(RCASM), "--force", str(work / "cdtone.asm"), "-o", str(work / "cdtone.bin")], check=True,
                   capture_output=True)
    subprocess.run(["cargo", "run", "-q", "--release", "-p", "pcengine", "--example", "mkdisc", "--",
                    str(CD / "sfz.chd"), str(work / "cdtone.bin"), str(work)], check=True, capture_output=True,
                   cwd=REPO)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--goldens", default=str(REPO.parent / "goldens"))
    args = ap.parse_args()
    CD.mkdir(parents=True, exist_ok=True)
    FW.mkdir(parents=True, exist_ok=True)
    for name, file in GAMES.items():
        if not (CD / f"{name}.chd").exists():
            src = DISCS / file
            if not src.exists() and name in ROMM_IDS:
                src = ROMM_CACHE / f"rom-{ROMM_IDS[name]}" / file
            shutil.copyfile(src, CD / f"{name}.chd")
    for card in CARDS:
        if not (FW / f"{card}.pce").exists():
            shutil.copyfile(SYSTEM / f"{card}.pce", FW / f"{card}.pce")
    tone_disc()
    out = Path(args.goldens) / "pcengine-cd"
    out.mkdir(parents=True, exist_ok=True)
    core = CORES / "mednafen_pce_fast_libretro.dll"
    for golden, disc, card, frame, inputs in PICTURES:
        target = out / golden
        cmd = [sys.executable, "-I", str(RUNNER), str(core), str(disc), "--frames", str(frame), "--device", "0=1",
               "--system-dir", str(SYSTEM), "--option", f"pce_fast_cdbios={CARDS[card]}", "--out-frame", str(target)]
        if inputs:
            script = out / (golden + ".input.txt")
            script.write_text(inputs)
            cmd += ["--input", str(script)]
        subprocess.run(cmd, check=True, capture_output=True, text=True, timeout=1800)
        print(f"{golden:22} {hashlib.sha256(target.read_bytes()).hexdigest()}")


main()
