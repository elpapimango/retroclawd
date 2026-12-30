#!/usr/bin/env python3
"""Prepares the runs of the `atari-5200`, `atari-2600`, `atari-7800` and `atari-lynx` manifests: puts the owner's games and the tone
cartridges in `software/consoles/` (ignored by git) and captures the reference pictures (libretro cores, black boxes).

    prepare.py --games DIR --rcasm rcasm --cores DIR --machines machines --goldens DIR [--only ID ...] [--no-capture]

`--games` holds a2600/, a5200/, a7800/ and lynx/ with the dumps, plain or as .7z. The hashes it prints go in the manifests. Standard
library only (7z is found on the PATH or in Program Files)."""

import argparse
import concurrent.futures
import hashlib
import pathlib
import shutil
import subprocess
import sys
import tempfile

import sound

CORES = {
    "atari-2600": ("a2600", "a26", "stella_libretro.dll", ["stella_phosphor=off"]),
    "atari-5200": ("a5200", "a52", "a5200_libretro.dll", []),
    "atari-7800": ("a7800", "bin", "prosystem_libretro.dll", []),
    "atari-lynx": ("lynx", "lyx", "gearlynx_libretro.dll", []),
}
# machine, scenario, the dump, frame, the reference's input (libretro_run.py --input)
SHOTS = [
    ("atari-2600", "S1-riverraid", "River Raid (Europe)", 300, []),
    ("atari-2600", "S1-pitfall", "Pitfall! - Pitfall Harry's Jungle Adventure (USA)", 300, []),
    ("atari-2600", "S1-invaders", "Space Invaders (Europe) (Alt)", 900, []),
    ("atari-2600", "S2-pitfall", "Pitfall! - Pitfall Harry's Jungle Adventure (USA)", 360, ["300 right", "350 -"]),
    ("atari-5200", "S1-centipede", "Centipede (USA)", 300, []),
    ("atari-5200", "S1-defender", "Defender (USA)", 900, []),
    ("atari-5200", "S2-defender", "Defender (USA)", 1100, ["900 start", "910 -"]),
    ("atari-7800", "S1-xevious", "Xevious (USA)", 900, []),
    ("atari-7800", "S1-joust", "Joust (Europe)", 300, []),
    ("atari-7800", "S1-galaga", "Galaga (Europe)", 900, []),
    ("atari-7800", "S2-galaga", "Galaga (Europe)", 500, ["300 b", "310 -"]),
    ("atari-lynx", "S1-shanghai", "Shanghai (World) (Beta) (1990-11-07)", 300, []),
    ("atari-lynx", "S1-chips", "Chip's Challenge (World)", 300, []),
    ("atari-lynx", "S1-xybots", "Xybots (USA, Europe)", 300, []),
    ("atari-lynx", "S2-shanghai", "Shanghai (World) (Beta) (1990-11-07)", 1500, ["900 a", "915 -"]),
]
BIOS = [("a5200", "[BIOS] Atari 5200 (USA).a52", "5200.rom"), ("lynx", "Atari_LYNX_boot.img", "lynxboot.img")]


def fetch(folder, name, out):
    """The dump `name`, or its .7z's file, as `out`."""
    if (folder / name).exists():
        shutil.copy(folder / name, out)
        return
    archive = (folder / name).with_suffix(".7z")
    if not archive.exists():
        sys.exit(f"{folder / name}: not found, nor as .7z")
    seven = shutil.which("7z") or r"C:\Program Files\7-Zip\7z.exe"
    with tempfile.TemporaryDirectory() as work:
        subprocess.run([seven, "x", "-y", f"-o{work}", str(archive)], check=True, stdout=subprocess.DEVNULL)
        found = [p for p in pathlib.Path(work).rglob("*") if p.suffix == out.suffix]
        if len(found) != 1:
            sys.exit(f"{archive}: {len(found)} {out.suffix} files in it")
        shutil.copy(found[0], out)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("games", "cores", "machines", "goldens"):
        ap.add_argument(f"--{name}", type=pathlib.Path, required=True)
    ap.add_argument("--rcasm", required=True)
    ap.add_argument("--only", nargs="*", help="these scenarios only, e.g. atari-5200/S2-defender")
    ap.add_argument("--no-capture", action="store_true", help="the games and tone cartridges only")
    args = ap.parse_args()
    out = args.machines / "atari/software/consoles"
    out.mkdir(parents=True, exist_ok=True)
    for folder, name, short in BIOS:
        fetch(args.games / folder, name, out / short)
    for key, make in (("2600", sound.cart_2600), ("5200", sound.cart_5200), ("7800", sound.cart_7800)):
        text, size, header, _ = make()
        source, cart = out / f"tone{key}.s", out / f"tone{key}.{sound.MACHINES[key][3]}"
        source.write_text(text)
        subprocess.run([args.rcasm, str(source), "-o", str(cart), "--force"], check=True, stdout=subprocess.DEVNULL)
        body = cart.read_bytes()
        assert len(body) == size, f"{len(body):#x}"
        cart.write_bytes(header + body)
    shots = []
    for machine, scenario, game, frame, script in SHOTS:
        folder, ext, core, options = CORES[machine]
        # the manifests name the games by the first scenario's short name
        cart = out / f"{scenario.split('-')[1]}.{ext}"
        if not cart.exists():
            fetch(args.games / folder, f"{game}.{ext}", cart)
        if args.no_capture or (args.only and f"{machine}/{scenario}" not in args.only):
            continue
        golden = args.goldens / machine / f"{scenario}.png"
        golden.parent.mkdir(parents=True, exist_ok=True)
        cmd = [sys.executable, "-I", str(sound.RUNNER), str(args.cores / core), str(cart), "--system-dir", str(out), "--frames", str(frame),
               "--out-frame", str(golden)]
        if script:
            keys = out / f"{scenario}.input"
            keys.write_text("\n".join(script) + "\n")
            cmd += ["--input", str(keys)]
        for option in options:
            cmd += ["--option", option]
        shots.append((golden, cmd))
    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        for (golden, _), run in zip(shots, pool.map(lambda s: subprocess.run(s[1], timeout=300, capture_output=True, text=True), shots)):
            if run.returncode:
                print(run.stderr[-400:])
            print(f"{golden.parent.name}/{golden.name} {hashlib.sha256(golden.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
