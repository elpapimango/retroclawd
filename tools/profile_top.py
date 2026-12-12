#!/usr/bin/env python3
"""Top functions of the profiles tools/profile_all.py recorded: self time, and the share of each crate.

    python tools/profile_top.py [--dir profiles] [--only TEXT] [--top N]

Reads `<name>.json.gz` (samply's profile) and `<name>.json.syms.json` (its function names, saved by `--unstable-presymbolicate`)
and looks at the thread that ran the emulation (the one with the most samples). A function is where the program counter was;
with fat LTO much is inlined into its caller, so a crate's share is the more reliable number than one function's.
"""

import argparse
import bisect
import collections
import gzip
import json
import re
from pathlib import Path


def load(profile_path):
    profile = json.load(gzip.open(profile_path))
    syms_path = profile_path.with_name(profile_path.name.removesuffix(".json.gz") + ".json.syms.json")
    syms = json.load(open(syms_path))
    return profile, syms


def symbol_tables(profile, syms):
    """libs index -> (sorted rvas, [(size, name)]) for the libraries the syms file knows."""
    strings = syms["string_table"]
    by_debug_name = {entry["debug_name"]: entry for entry in syms["data"]}
    tables = {}
    for index, lib in enumerate(profile["libs"]):
        entry = by_debug_name.get(lib.get("debugName"))
        if not entry:
            continue
        rows = sorted(entry["symbol_table"], key=lambda r: r["rva"])
        tables[index] = ([r["rva"] for r in rows], [(r["size"], strings[r["symbol"]]) for r in rows])
    return tables


def crate_of(name):
    name = re.sub(r"^<", "", name)
    head = name.split("::")[0]
    return head if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", head) else "(other)"


def summarize(path, top):
    profile, syms = load(path)
    tables = symbol_tables(profile, syms)
    thread = max(profile["threads"], key=lambda t: len(t["samples"]["stack"]))
    frames, funcs, resources, stacks = thread["frameTable"], thread["funcTable"], thread["resourceTable"], thread["stackTable"]
    leaf_name = {}

    def name_of(frame):
        if frame in leaf_name:
            return leaf_name[frame]
        func = frames["func"][frame]
        resource = funcs["resource"][func]
        lib = resources["lib"][resource] if resource >= 0 else None
        address = frames["address"][frame]
        name = f"{thread['stringArray'][funcs['name'][func]]}"
        if lib in tables and address is not None and address >= 0:
            rvas, rows = tables[lib]
            i = bisect.bisect_right(rvas, address) - 1
            if i >= 0 and address < rvas[i] + max(rows[i][0], 1):
                name = rows[i][1]
        leaf_name[frame] = name
        return name

    selfs = collections.Counter()
    total = 0
    for stack in thread["samples"]["stack"]:
        if stack is None:
            continue
        total += 1
        selfs[name_of(stacks["frame"][stack])] += 1
    crates = collections.Counter()
    for name, n in selfs.items():
        crates[crate_of(name)] += n
    return thread["name"], total, selfs, crates


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--dir", default=str(Path(__file__).resolve().parent.parent / "profiles"))
    p.add_argument("--only", default="")
    p.add_argument("--top", type=int, default=8)
    a = p.parse_args()
    for path in sorted(Path(a.dir).glob("*.json.gz")):
        if a.only not in path.name:
            continue
        thread, total, selfs, crates = summarize(path, a.top)
        print(f"\n== {path.name.removesuffix('.json.gz')}  ({thread}, {total} samples)")
        print("   crates: " + ", ".join(f"{c} {100 * n / total:.0f}%" for c, n in crates.most_common(6)))
        for name, n in selfs.most_common(a.top):
            print(f"   {100 * n / total:5.1f}%  {name[:110]}")


if __name__ == "__main__":
    main()
