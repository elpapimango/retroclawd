#!/usr/bin/env python3
"""Makes the test boot disk of the S3-boot-adf scenario: a boot block that shows eight colour bars from a copper list (boot_bars.s).

    make_test_adf.py OUT.adf

Needs rcasm (RC_TOOLS or ../retroclawd-tools/target/release). The bars are made by the program, not by the OS, so the picture does not depend on the
Kickstart's disk handling beyond reading and running a boot block."""
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
TOOLS = Path(os.environ.get("RC_TOOLS") or REPO.parent / "retroclawd-tools" / "target" / "release")


def main():
    out = Path(sys.argv[1])
    binf = out.with_suffix(".bin")
    subprocess.run([TOOLS / "rcasm", "--cpu", "68000", "-f", "bin", HERE / "boot_bars.s", "-o", binf, "--force"], check=True)
    subprocess.run([sys.executable, HERE / "make_probe_adf.py", binf, out], check=True)
    print(f"{out}: {out.stat().st_size} bytes")


main()
