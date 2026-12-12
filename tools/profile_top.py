#!/usr/bin/env python3
"""Top functions of the profiles tools/profile_all.py recorded: self time, and the share of each crate.

    python tools/profile_top.py [--dir profiles] [--only TEXT] [--top N] [--symbolizer PATH]

Reads `<name>.json.gz` (samply's profile), takes the thread that ran the emulation (the one with the most samples) and turns the
instruction address of each sample into a function with `llvm-symbolizer` and the program's `.pdb` (build with
`cargo build --profile profiling -p retroclawd`, which keeps symbols, and keep `rcd.exe` and `rcd.pdb` where the profile was recorded).
With inlining on, a sample counts for the innermost inlined function, so a function called from one place still shows by name; a crate's
share is the sum over its functions. `llvm-symbolizer` is found on PATH, in Visual Studio's LLVM folder, or by `--symbolizer`.
"""

import argparse
import collections
import glob
import gzip
import json
import re
import struct
import shutil
import subprocess
from pathlib import Path


def find_symbolizer(given):
    if given:
        return given
    found = shutil.which("llvm-symbolizer")
    if found:
        return found
    for pattern in (
        "C:/Program Files/Microsoft Visual Studio/*/*/VC/Tools/Llvm/x64/bin/llvm-symbolizer.exe",
        "C:/Program Files (x86)/Microsoft Visual Studio/*/*/VC/Tools/Llvm/x64/bin/llvm-symbolizer.exe",
    ):
        hits = sorted(glob.glob(pattern))
        if hits:
            return hits[-1]
    raise SystemExit("llvm-symbolizer not found: install LLVM or Visual Studio's C++ Clang tools, or pass --symbolizer")


def symbolize(symbolizer, exe, addresses):
    """address -> (innermost function, 'file:line') for rva addresses."""
    ordered = sorted(addresses)
    done = subprocess.run(
        [symbolizer, f"--obj={exe}", "--relative-address", "--demangle", "--inlining"],
        input="\n".join(f"0x{a:x}" for a in ordered) + "\n",
        capture_output=True, text=True, errors="replace", check=True,
    )
    result = {}
    for address, block in zip(ordered, done.stdout.split("\n\n")):
        lines = [l for l in block.strip().splitlines() if l]
        if len(lines) >= 2:
            result[address] = (lines[0], lines[1])
        else:
            result[address] = (f"0x{address:x}", "")
    return result


def crate_of(name):
    head = name.lstrip("<").split("::")[0]
    return head if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", head) else "(other)"


def check_same_build(name, code_id, exe):
    """Stops when `exe` is not the build the profile was recorded with: the addresses would land on other functions and the summary
    would be nonsense (an Amiga profile with `pcengine` in it). The profile's `codeId` is the exe's link time and image size in hex."""
    try:
        with open(exe, "rb") as f:
            head = f.read(4096)
        pe = struct.unpack_from("<I", head, 0x3C)[0]
        stamp, = struct.unpack_from("<I", head, pe + 8)
        size, = struct.unpack_from("<I", head, pe + 24 + 56)
    except (OSError, struct.error):
        return  # the exe is gone or not a PE file: nothing to compare with
    now = f"{stamp:X}{size:x}"
    if code_id and code_id.lower() != now.lower():
        raise SystemExit(
            f"{name}: recorded with another build of {exe} (profile {code_id}, file on disk {now}).\n"
            "Do not rebuild between recording and reading. Run `cargo build --profile profiling -p retroclawd`, then "
            "`python tools/profile_all.py` again, then this."
        )


def summarize(path, symbolizer):
    profile = json.load(gzip.open(path))
    thread = max(profile["threads"], key=lambda t: len(t["samples"]["stack"]))
    frames, funcs, resources, stacks = thread["frameTable"], thread["funcTable"], thread["resourceTable"], thread["stackTable"]
    rcd = [i for i, lib in enumerate(profile["libs"]) if lib["name"].lower().startswith("rcd")]
    if not rcd:
        raise SystemExit(f"{path.name}: no rcd in the profile")
    exe = profile["libs"][rcd[0]]["path"]
    check_same_build(path.name, profile["libs"][rcd[0]].get("codeId", ""), exe)

    def leaf(stack):
        frame = stacks["frame"][stack]
        resource = funcs["resource"][frames["func"][frame]]
        lib = resources["lib"][resource] if resource >= 0 else None
        return lib == rcd[0], frames["address"][frame]

    leaves = collections.Counter()
    total = 0
    for stack in thread["samples"]["stack"]:
        if stack is None:
            continue
        total += 1
        leaves[leaf(stack)] += 1
    names = symbolize(symbolizer, exe, {a for (ours, a), _ in leaves.items() if ours and a is not None and a >= 0})
    selfs = collections.Counter()
    for (ours, address), n in leaves.items():
        selfs[names[address][0] if ours and address in names else "(outside rcd: system, drivers)"] += n
    crates = collections.Counter()
    for name, n in selfs.items():
        crates[crate_of(name) if not name.startswith("(") else name] += n
    return thread["name"], total, selfs, crates


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--dir", default=str(Path(__file__).resolve().parent.parent / "profiles"))
    p.add_argument("--only", default="")
    p.add_argument("--top", type=int, default=8)
    p.add_argument("--symbolizer", default="")
    a = p.parse_args()
    symbolizer = find_symbolizer(a.symbolizer)
    for path in sorted(Path(a.dir).glob("*.json.gz")):
        if a.only not in path.name:
            continue
        thread, total, selfs, crates = summarize(path, symbolizer)
        print(f"\n== {path.name.removesuffix('.json.gz')}  ({thread}, {total} samples)")
        print("   crates: " + ", ".join(f"{c} {100 * n / total:.0f}%" for c, n in crates.most_common(6)))
        for name, n in selfs.most_common(a.top):
            print(f"   {100 * n / total:5.1f}%  {name[:110]}")


if __name__ == "__main__":
    main()
