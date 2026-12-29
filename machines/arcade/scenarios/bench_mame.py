"""Times MAME `-bench` and our `rcbench arcade` on the same games and input, in turns, and prints the medians.

usage: bench_mame.py MAME_EXE ROM_DIR OUT_DIR GAME... --ours [NAME=]RCBENCH [--ours ...] [--rounds N]

Input is tools/bench/scripts/<game>-play.txt (sf2hf uses sf2's); a game without one runs its attract mode. Both play 60 s
of the machine's time: MAME without a window or sound output, ours with every frame drawn and all sound made. Runs
are never parallel, and their order turns round each round. Run it on a quiet computer: the range printed after each
median says how steady it was.
"""
import argparse
import re
import subprocess
from pathlib import Path
from statistics import median

from capture_mame import mame_input

SCRIPTS = Path(__file__).resolve().parents[3] / "tools" / "bench" / "scripts"
# the RetroPad names of the bench scripts, as rcbench puts them on the cabinet
PAD = {"select": "Coin1", "start": "Start1", "up": "Joy1Up", "down": "Joy1Down", "left": "Joy1Left", "right": "Joy1Right",
       "b": "Joy1A", "a": "Joy1B"}


def script_for(game: str):
    path = SCRIPTS / f"{'sf2' if game == 'sf2hf' else game}-play.txt"
    return path if path.exists() else None


def events(path: Path):
    """The script's presses as (frame, control, hold): each of its lines gives the buttons held from that frame."""
    down, out = {}, []
    for line in path.read_text(encoding="ascii").splitlines():
        words = line.split("#")[0].split()
        if not words:
            continue
        frame = int(words[0])
        now = {PAD[b] for b in words[1].split(",")} if len(words) > 1 else set()
        for control in [c for c in down if c not in now]:
            out.append((down[control], control, frame - down[control]))
            del down[control]
        for control in now:
            down.setdefault(control, frame)
    return out


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("mame")
    p.add_argument("roms")
    p.add_argument("out")
    p.add_argument("games", nargs="+")
    p.add_argument("--ours", action="append", required=True, metavar="[NAME=]RCBENCH")
    p.add_argument("--rounds", type=int, default=5)
    a = p.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    roms = Path(a.roms).resolve()
    programs = {}
    for given in a.ours:
        name, _, exe = given.rpartition("=")
        programs[name or "ours"] = str(Path(exe).resolve())

    def mame(game: str) -> float:
        script = script_for(game)
        lua = out / f"{game}.lua"
        lua.write_text(mame_input(events(script), -1) if script else "", encoding="ascii")
        ran = subprocess.run(
            [a.mame, game, "-rompath", str(roms), "-bench", "60", "-skip_gameinfo", "-cfg_directory", str(out / "cfg"),
             "-nvram_directory", str(out / "nvram"), "-autoboot_delay", "0", "-autoboot_script", str(lua)],
            check=True, cwd=out, capture_output=True, text=True)
        return float(re.search(r"Average speed: ([\d.]+)%", ran.stdout + ran.stderr)[1]) / 100

    def ours(exe: str, game: str) -> float:
        script = script_for(game)
        ran = subprocess.run([exe, "arcade", str(roms / f"{game}.zip"), "--frames", "3600",
                              *(["--input", str(script)] if script else [])], check=True, capture_output=True, text=True)
        return float(re.search(r"realtime=([\d.]+)x", ran.stdout)[1])

    for game in a.games:
        speeds = {name: [] for name in [*programs, "mame"]}
        for round_ in range(a.rounds):
            names = list(speeds)
            for name in names if round_ % 2 == 0 else names[::-1]:
                speeds[name].append(mame(game) if name == "mame" else ours(programs[name], game))
        theirs = median(speeds["mame"])
        print(game, *(f"{name} {median(s):.1f}x ({min(s):.1f}-{max(s):.1f}) {median(s) / theirs:.2f}" for name, s in speeds.items()),
              sep=" | ", flush=True)


if __name__ == "__main__":
    main()
