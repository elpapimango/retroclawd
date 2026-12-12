#!/usr/bin/env python3
"""Record a samply profile of every machine running headless, one file each in profiles/.

    python tools/profile_all.py [--only TEXT] [--frames N] [--exe target/profiling/rcd.exe]

Build the program with symbols first: `cargo build --profile profiling -p retroclawd`. samply needs Administrator on Windows
(it loads a driver to sample), so start this from an elevated terminal. The machines and their arguments are those of
tools/speed_test.py (the same CASES); a machine that cannot start for want of firmware or software is skipped. Open a result
with `samply load profiles/<machine>.json.gz`. Each run uses `--unstable-presymbolicate`, so the function names are saved beside
the profile and it can be read on another computer.
"""

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import speed_test as st  # noqa: E402

ROOT = st.ROOT


def main():
    suffix = ".exe" if sys.platform == "win32" else ""
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--exe", default=str(ROOT / "target" / "profiling" / f"rcd{suffix}"))
    p.add_argument("--only", default="", help="machines whose id contains this")
    p.add_argument("--frames", type=int, default=1200, help="frames to record (default 1200, about 20 s of emulated time)")
    p.add_argument("--out", default=str(ROOT / "profiles"))
    a = p.parse_args()
    a.exe = str(Path(a.exe).resolve())
    samply = shutil.which("samply")
    if not samply:
        sys.exit("samply is not installed: cargo install samply")
    out = Path(a.out)
    out.mkdir(exist_ok=True)

    ids = st.machine_ids(st.run([a.exe, "--list-machine"]))
    if not ids:
        sys.exit(f"no machines found in `{a.exe} --list-machine`")
    two = st.with_execution_mode(a.exe, ids)
    failed = []
    for machine in ids:
        if a.only not in machine or machine not in st.CASES:
            continue
        for mode in ["fast", "accurate"] if machine in two else [None]:
            name = f"{machine}-{mode}" if mode else machine
            auto = [] if machine in st.NO_FIRMWARE else ["--firmware", "auto"]
            args = st.CASES[machine] + (["--execution-mode", mode] if mode else [])
            command = [
                samply, "record", "--save-only", "--no-open", "--unstable-presymbolicate",
                "-o", str(out / f"{name}.json.gz"), "--",
                a.exe, machine, *auto, "--headless", "--frames", str(a.frames), *args,
            ]
            done = subprocess.run(command, capture_output=True, text=True, errors="replace", cwd=ROOT)
            ok = done.returncode == 0 and (out / f"{name}.json.gz").exists()
            print(f"{name:28} {'saved' if ok else 'FAILED'}", flush=True)
            if not ok:
                failed.append(name)
                print("   ", (done.stderr or done.stdout).strip().splitlines()[-1:] or "no output")
    if failed:
        sys.exit(f"failed: {', '.join(failed)}")


if __name__ == "__main__":
    main()
