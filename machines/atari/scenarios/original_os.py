#!/usr/bin/env python3
"""Boots the Atari 8-bit machines with Atari's own OS and BASIC ROMs, here and in the Atari800 libretro core (a black box), and
compares the pictures.

    original_os.py --rcd rcd --core atari800_libretro.dll --roms DIR --media DIR --out DIR [--jobs 8]

DIR of `--roms` holds the owner's dumps under any names (they are found by MD5, which is how the core finds them as well), `--media`
is `software/scenarios` made by `scenarios/build.sh`. Nothing here is committed: the ROMs are Atari's. Cases, each in both execution
modes: BASIC types and runs a program that uses the OS's screen editor, floating point package and graphics handler; the OS without
BASIC and without a disk (the Memo Pad or the self test); a boot disk. A pixel counts as set when it is not the picture's most common
colour, so palettes and borders do not matter. Standard library and Pillow."""
import argparse
import concurrent.futures
import hashlib
import pathlib
import shutil
import subprocess
import sys
import tempfile

from PIL import Image

RUNNER = pathlib.Path(__file__).resolve().parents[3] / "rctools/scripts/libretro_run.py"
# label: (MD5, the core's option value)
OS_800 = {
    "A-NTSC": ("a3c1585b5d19719f8acfa2b093bea75f", "Rev. A NTSC"),
    "A-PAL": ("eb1f32f5d9f382db1bbfb8d7f9cb343a", "Rev. A PAL"),
    "B-NTSC": ("4177f386a3bac989a981d3fe3388cb6c", "Rev. B NTSC"),
}
OS_XL = {
    "BB00r1": ("9aea45e724d2588fbbeda658c7dc53ee", "BB00 Rev. 1"),
    "BB01r2": ("06daac977823773a3eea3422fd26a703", "BB01 Rev. 2"),
    "BB01r3": ("54e704558a6aedfc45cebf8f8ac9c312", "BB01 Rev. 3"),
}
BASIC = {
    "A": ("a4dc52536d526ecc51ea857b9fa2b90f", "Rev. A"),
    "B": ("04ea6a4e386601445ca5bfc8e37fb620", "Rev. B"),
    "C": ("0bac0c6a50104045d902df4503a4c30b", "Rev. C"),
}
MACHINES = {
    "atari-800": ("400/800 (OS B)", "atari800_os_800", OS_800),
    "atari-800xl": ("800XL (64K)", "atari800_os_xl", OS_XL),
    "atari-130xe": ("130XE (128K)", "atari800_os_xl", OS_XL),
}
# only characters typed without Shift: the core loses the others
PROGRAM = "10 GR.8\n20 COLOR 1\n30 PLOT 9,9\n40 DR.300,99\n50 PRINT 7/3-1.5\n60 GOTO 60\nRUN\n"
TYPE_AT, TYPED_FRAMES, IDLE_FRAMES = 900, 2200, 1500


def pixels(path, ours):
    """The 320 x 192 picture as set (1) and clear (0) pixels."""
    im = Image.open(path).convert("RGB")
    w, h = im.size
    if ours:
        im = im.resize((384, 240), Image.NEAREST).crop((32, 24, 352, 216)) if w != 336 else im
    else:
        im = im.crop(((w - 320) // 2, (h - 192) // 2, (w + 320) // 2, (h + 192) // 2))
    most = max(im.getcolors(1 << 20))[1]
    return [p != most for p in im.get_flattened_data()]


def run(case, args, roms):
    machine, region, os_name, basic, what = case
    system, os_option, os_list = MACHINES[machine]
    tag = "-".join([machine, region, os_name, basic or "none", what])
    reference = args.out / f"{tag}-ref.png"
    frames = TYPED_FRAMES if what == "basic" else IDLE_FRAMES
    disk = args.media / "atari800-boot.atr"
    cmd = [sys.executable, "-I", str(RUNNER), args.core] + ([str(disk)] if what == "disk" else ["--no-game"])
    cmd += ["--system-dir", str(args.system), "--frames", str(frames), "--out-frame", str(reference), "--symbols", "raw"]
    options = {
        "atari800_system": system, "atari800_ntscpal": region.upper(), os_option: os_list[os_name][1],
        "atari800_internalbasic": "enabled" if basic else "disabled", "atari800_sioaccel": "disabled",
        "atari800_resolution": "336x240", "atari800_basic_version": BASIC[basic or "C"][1],
    }
    for key, value in options.items():
        cmd += ["--option", f"{key}={value}"]
    if what == "basic":
        cmd += ["--type", f"{TYPE_AT}:" + PROGRAM.replace("\n", "\\n")]
    subprocess.run(cmd, capture_output=True, timeout=600)
    if not reference.exists():
        return [f"{tag}: no reference picture"]
    want = pixels(reference, False)
    lines = []
    for mode in ("fast", "accurate"):
        ours = args.out / f"{tag}-{mode}.png"
        cmd = [args.rcd, machine, "--headless", "--firmware", "off", "--region", region, "--execution-mode", mode, "--frames",
               str(frames), "--rom-os", str(roms[os_list[os_name][0]]), "--dump-screen", str(ours)]
        if basic:
            cmd += ["--rom-basic", str(roms[BASIC[basic][0]])]
        if what == "disk":
            cmd += ["--disk", str(disk)]
        if what == "basic":
            cmd += ["--type-after", str(TYPE_AT), "--type", PROGRAM]
        done = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
        if done.returncode:
            lines.append(f"{tag} {mode}: FAILS {(done.stderr or done.stdout).strip().splitlines()[-1]}")
            continue
        have = pixels(ours, True)
        wrong = sum(a != b for a, b in zip(want, have))
        lines.append(f"{tag} {mode}: {wrong} pixels differ, {sum(want)} set")
    return lines


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rcd", default="rcd")
    ap.add_argument("--core", required=True)
    ap.add_argument("--roms", type=pathlib.Path, required=True)
    ap.add_argument("--media", type=pathlib.Path, required=True)
    ap.add_argument("--out", type=pathlib.Path, required=True)
    ap.add_argument("--only", default="", help="cases whose name holds this")
    ap.add_argument("--jobs", type=int, default=8)
    args = ap.parse_args()
    args.rcd = shutil.which(args.rcd) or args.rcd  # Windows: finds the .exe
    args.out.mkdir(parents=True, exist_ok=True)
    known = {md5: name for table in (OS_800, OS_XL, BASIC) for name, (md5, _) in table.items()}
    roms = {}
    with tempfile.TemporaryDirectory() as system:
        args.system = pathlib.Path(system)
        for path in args.roms.iterdir():
            if path.is_file() and path.stat().st_size in (8192, 10240, 16384):
                data = path.read_bytes()
                md5 = hashlib.md5(data).hexdigest()
                if md5 in known and md5 not in roms:
                    roms[md5] = path
                    (args.system / path.name).write_bytes(data)
        missing = [name for md5, name in known.items() if md5 not in roms]
        if missing:
            print("not found, skipped:", ", ".join(missing))
        cases = []
        for machine, (_, _, table) in MACHINES.items():
            for name, (md5, _) in table.items():
                if md5 not in roms:
                    continue
                region = "pal" if name == "A-PAL" or machine != "atari-800" else "ntsc"
                basics = [b for b in BASIC if BASIC[b][0] in roms] if machine != "atari-130xe" else ["C"]
                cases += [(machine, region, name, b, "basic") for b in basics]
                cases += [(machine, region, name, None, "idle"), (machine, region, name, None, "disk")]
        cases = [c for c in cases if args.only in "-".join(str(part) for part in c)]
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            for lines in pool.map(lambda case: run(case, args, roms), cases):
                print("\n".join(lines), flush=True)


if __name__ == "__main__":
    main()
