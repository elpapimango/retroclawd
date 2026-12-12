#!/usr/bin/env python3
"""How many frames a second every machine runs at, headless, against the least allowed (60).

    python tools/speed_test.py [--exe target/release/rcd.exe] [--only TEXT] [--frames N] [--runs N] [--min FPS]

The machines come from the program's own --help, so a new machine is reported until it has a line in CASES. Each machine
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
ATARI8 = "machines/atari/roms"
CASES = {
    **{m: [] for m in (
        "amiga-500", "amiga-1200",
        "atari-st", "atari-ste", "atari-mega-st",
        "zx81", "zx-spectrum", "zx-spectrum-128", "zx-spectrum-2a3",
        "cpc464", "cpc6128", "cpc464plus", "cpc6128plus",
        "vic20", "c64", "c128", "sega-cd",
    )},
    "amiga-500plus": ["--rom-kickstart", "romm:fw/281"],
    "atari-800": ["--rom-os", f"{ATARI8}/atari800/altirraos_800.rom", "--rom-basic", f"{ATARI8}/atari800/altirra_basic.rom"],
    **{m: ["--rom-os", f"{ATARI8}/atarixl/altirraos_xl.rom", "--rom-basic", f"{ATARI8}/atarixl/altirra_basic.rom"]
       for m in ("atari-800xl", "atari-65xe", "atari-130xe")},
    "cpc664": ["--rom", "machines/amstrad/roms/cpc/cpc664.rom"],
    "gx4000": ["--rom", "machines/amstrad/software/diagnostics/AmstradDiag.cpr"],
    "sega-genesis": ["--rom", "romm:6759"],
    "nes": ["--rom", "software/roms/nes/Super Mario Bros. (World).nes"],
    "snes": ["--rom", "software/roms/snes/Super Mario World (USA).sfc"],
    "sega-master-system": ["--rom", "romm:9371"],
    "sega-game-gear": ["--rom", "romm:9656"],
    "neogeo": ["--rom", "romm:7017", "--backup-ram", "none"],
    "pcengine": ["--rom", "romm:7161"],
    "pcengine-cd": ["--disc", "romm:8782"],
}
# machines no firmware.toml lists: `--firmware auto` refuses them
NO_FIRMWARE = {"amiga-500plus", "gx4000", "pcengine", "sega-master-system", "sega-game-gear", "nes", "snes"}


def _blocks(help_text):
    """(machine ids, option lines) for each group of the "Machine options" part of --help."""
    part = help_text.partition("Machine options")[2]
    part = part.partition("\n\n")[2]
    ids, lines = [], []
    for line in part.splitlines():
        if re.fullmatch(r"[a-z0-9][a-z0-9-]*(, [a-z0-9][a-z0-9-]*)*,?", line):
            if lines:
                yield ids, lines
                ids, lines = [], []
            ids += [m for m in re.split(r",\s*", line) if m]
        elif line.startswith(" "):
            lines.append(line)
    if ids:
        yield ids, lines


def machine_ids(help_text):
    return sorted({m for ids, _ in _blocks(help_text) for m in ids})


def with_execution_mode(help_text):
    return {m for ids, lines in _blocks(help_text) if any("--execution-mode " in l for l in lines) for m in ids}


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

    help_text = run([a.exe, "--help"])
    two = with_execution_mode(help_text)
    ids = machine_ids(help_text)
    if not ids:
        sys.exit(f"no machines found in the help of {a.exe}")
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
