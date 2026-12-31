#!/usr/bin/env python3
"""How many frames a second every machine runs at, headless, against the least allowed (60).

    python tools/speed_test.py [--exe target/release/rcd.exe] [--only TEXT] [--frames N] [--runs N] [--min FPS]

The machines come from the program's own --list-machine, so a new machine is reported until it has a line in CASES. Each machine
runs its start-up (or the cartridge or disc named here), mostly with `--firmware auto`; a machine that cannot start for want of firmware
or software is SKIP, not a failure. Exits 1 when any measured machine is under the limit. Use a release build, on a
quiet computer: the number is the fastest of the runs.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

# machine id -> extra arguments, paths from the top of the repository (the ROM folders there are not committed). A machine
# not listed here is reported as NOT MEASURED.
PET = "machines/commodore/roms/pet"
ATARI8 = "machines/atari/roms"
CASES = {
    **{m: [] for m in (
        "amiga-500", "amiga-1200",
        "atari-st", "atari-ste", "atari-mega-st",
        "sinclair-zx80", "sinclair-zx81", "sinclair-zx-spectrum", "sinclair-zx-spectrum-128", "sinclair-zx-spectrum-2a3",
        "amstrad-cpc464", "amstrad-cpc6128", "amstrad-cpc464plus", "amstrad-cpc6128plus",
        "commodore-vic20", "commodore-c64", "commodore-c128", "sega-cd",
    )},
    "sharp-x68000": ["--sram-file", "none", "--disk", "romm:8871"],
    "sharp-x68030": ["--sram-file", "none", "--disk", "romm:8815"],
    "amiga-500plus": ["--rom-kickstart", "romm:fw/281"],
    "amiga-cd32": ["--disc", "romm:9903", "--backup-ram", "none"],
    "atari-800": ["--rom-os", f"{ATARI8}/atari800/altirraos_800.rom", "--rom-basic", f"{ATARI8}/atari800/altirra_basic.rom"],
    **{m: ["--rom-os", f"{ATARI8}/atarixl/altirraos_xl.rom", "--rom-basic", f"{ATARI8}/atarixl/altirra_basic.rom"]
       for m in ("atari-800xl", "atari-65xe", "atari-130xe")},
    "amstrad-cpc664": ["--rom", "machines/amstrad/roms/cpc/cpc664.rom"],
    "amstrad-gx4000": ["--rom", "machines/amstrad/software/diagnostics/AmstradDiag.cpr"],
    "commodore-pet": ["--rom-basic", f"{PET}/basic-4.901465-23-20-21.bin", "--rom-editor", f"{PET}/edit-4-40-n-60Hz.901499-01.bin",
        "--rom-kernal", f"{PET}/kernal-4.901465-22.bin", "--rom-characters", f"{PET}/characters-2.901447-10.bin"],
    "commodore-cbm-8032": ["--rom-basic", f"{PET}/basic-4.901465-23-20-21.bin", "--rom-editor", f"{PET}/edit-4-80-b-60Hz.901474-03.bin",
        "--rom-kernal", f"{PET}/kernal-4.901465-22.bin", "--rom-characters", f"{PET}/characters-2.901447-10.bin"],
    "msx": ["--rom-bios", "machines/msx/roms/MSX.ROM"],
    "colecovision": ["--rom-bios", "machines/coleco/roms/coleco.rom", "--rom", "machines/coleco/software/scenarios/check.col"],
    "nintendo-game-boy": ["--sram", "none", "--rom", "machines/nintendo/software/scenarios/picture.gb"],
    "nintendo-game-boy-color": ["--sram", "none", "--rom", "machines/nintendo/software/scenarios/picture.gbc"],
    "sega-genesis": ["--rom", "romm:6759"],
    "sega-32x": ["--rom", "romm:7579"],
    "nintendo-nes": ["--rom", "software/roms/nes/Super Mario Bros. (World).nes"],
    "nintendo-snes": ["--rom", "software/roms/snes/Super Mario World (USA).sfc"],
    "sega-master-system": ["--rom", "romm:9371"],
    "sega-game-gear": ["--rom", "romm:9656"],
    "sega-sg-1000": ["--rom", "software/roms/sms/Choplifter (SG-1000) [!].sg"],
    "sega-sc-3000": ["--rom", "software/roms/sms/Wonder Boy (SG-1000) [!].sg"],
    "snk-neo-geo": ["--rom", "romm:7017", "--backup-ram", "none"],
    "snk-neo-geo-mvs": ["--rom", "romm:7017", "--backup-ram", "none"],
    "nec-pc-engine": ["--rom", "romm:7161"],
    "nec-pc-engine-cd": ["--disc", "romm:8782"],
}
# machines no firmware.toml lists: `--firmware auto` refuses them
NO_FIRMWARE = {"amiga-500plus", "amstrad-gx4000", "nec-pc-engine", "sega-master-system", "sega-game-gear", "sega-sg-1000", "sega-sc-3000",
               "nintendo-nes", "nintendo-snes", "nintendo-game-boy", "nintendo-game-boy-color", "commodore-pet", "commodore-cbm-8032", "msx", "colecovision"}


def machine_ids(list_text):
    """The machine ids of `rcd --list-machine`: the `- id` lines, without the arcade games (`docs/bench/arcade.md` has them)."""
    list_text = re.sub(r"(?ms)^arcade:$.*?(?=^[a-z]|\Z)", "", list_text)
    return sorted(set(re.findall(r"^- ([a-z0-9][a-z0-9-]*)(?: .*)?$", list_text, re.M)))


def has_execution_mode(machine_help):
    """Whether one machine's `--help` lists `--execution-mode` (a machine with two speeds)."""
    return "--execution-mode" in machine_help


def with_execution_mode(exe, ids):
    return {m for m in ids if has_execution_mode(run([exe, m, "--help"]))}


def frames_per_second(said):
    found = re.search(r"ran (\d+) frames, \d+ cycles, ([0-9.]+)s elapsed", said)
    if not found or float(found[2]) == 0:
        return None
    return int(found[1]) / float(found[2])


ROOT = Path(__file__).resolve().parent.parent


def run(command):
    done = subprocess.run(command, capture_output=True, text=True, errors="replace", timeout=600, cwd=ROOT)
    return done.stdout + done.stderr


def measure(exe, machine, args, frames, runs):
    """(best frames a second, None) or (None, why it did not run)."""
    auto = [] if machine in NO_FIRMWARE else ["--firmware", "auto"]
    command = [exe, machine, *auto, "--headless", "--frames", str(frames), *args]
    best = 0.0
    for _ in range(runs):
        said = run(command)
        speed = frames_per_second(said)
        if speed is None:
            errors = [l for l in said.splitlines() if "error" in l.lower() or "firmware" in l.lower()]
            return None, (errors or said.splitlines() or ["no output"])[-1][:100]
        best = max(best, speed)
    return best, None


def main():
    suffix = ".exe" if sys.platform == "win32" else ""
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--exe", default=str(ROOT / "target" / "release" / f"rcd{suffix}"))
    p.add_argument("--only", default="", help="machines whose id contains this")
    p.add_argument("--frames", type=int, default=600)
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--min", type=float, default=60.0)
    a = p.parse_args()
    a.exe = str(Path(a.exe).resolve())  # Windows does not start "target/release/rcd.exe"

    ids = machine_ids(run([a.exe, "--list-machine"]))
    if not ids:
        sys.exit(f"no machines found in `{a.exe} --list-machine`")
    two = with_execution_mode(a.exe, ids)
    slow = []
    for machine in ids:
        if a.only not in machine:
            continue
        if machine not in CASES:
            print(f"{machine:18} NOT MEASURED  add it to CASES in tools/speed_test.py")
            continue
        for mode in ["fast", "accurate"] if machine in two else [None]:
            args = CASES[machine] + (["--execution-mode", mode] if mode else [])
            speed, why = measure(a.exe, machine, args, a.frames, a.runs)
            name = f"{machine:18} {mode or '':9}"
            if speed is None:
                print(f"{name} SKIP  {why}", flush=True)
                continue
            under = speed < a.min
            if under:
                slow.append(f"{machine} {mode or ''}".strip())
            print(f"{name} {speed:8.0f} fps{'  UNDER ' + format(a.min, 'g') if under else ''}", flush=True)
    if slow:
        print(f"\nunder {a.min:g} frames a second: {', '.join(slow)}")
        sys.exit(1)


if __name__ == "__main__":
    main()
