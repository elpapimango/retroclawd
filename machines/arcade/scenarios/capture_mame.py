"""Pictures from MAME (a black box) at chosen frames, to compare with ours. Goldens are never committed.

usage: capture_mame.py MAME_EXE ROM_DIR GAME OUT_DIR FRAME... [--compare RCD]

With --compare, each frame is also run here (`RCD arcade --headless`) and the nearest of MAME's frames within two is
reported with the number of pixels that differ.
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

WINDOW = 2


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("mame")
    p.add_argument("roms")
    p.add_argument("game")
    p.add_argument("out")
    p.add_argument("frames", type=int, nargs="+")
    p.add_argument("--compare", metavar="RCD")
    p.add_argument("--dips", help="our --dips text, for the program compared")
    p.add_argument("--mame-lua", default="", help="Lua run in MAME before the first frame (to set the same switches)")
    a = p.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    wanted = sorted({f + d for f in a.frames for d in range(-WINDOW, WINDOW + 1)})
    lua = out / "snap.lua"
    lua.write_text(
        a.mame_lua + "\nlocal want = {%s}\n" % ",".join(f"[{f}]=true" for f in wanted)
        + "local screen = manager.machine.screens[':screen']\n"
        + "emu.register_frame_done(function()\n"
        + "  local n = screen:frame_number()\n"
        + "  if want[n] then want[n] = nil; screen:snapshot(string.format('mame-%d.png', n)) end\n"
        + "end)\n",
        encoding="ascii",
    )
    seconds = wanted[-1] // 59 + 2
    subprocess.run(
        [a.mame, a.game, "-rompath", a.roms, "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-cfg_directory", str(out / "cfg"), "-nvram_directory", str(out / "nvram"), "-snapshot_directory", str(out),
         "-snapsize", "224x256", "-snapview", "native", "-autoboot_delay", "0", "-autoboot_script", str(lua),
         "-seconds_to_run", str(seconds)],
        check=True, cwd=out,
    )
    if not a.compare:
        return 0
    from PIL import Image, ImageChops

    worst = 0
    for frame in a.frames:
        ours = out / f"rcd-{frame}.png"
        subprocess.run(
            [str(Path(a.compare).resolve()), "arcade", "--rom", os.path.join(a.roms, f"{a.game}.zip"), "--headless", "--frames",
             str(frame), "--dump-screen", str(ours), *(["--dips", a.dips] if a.dips else [])],
            check=True, capture_output=True,
        )
        mine = Image.open(ours).convert("RGB")
        results = []
        for d in range(-WINDOW, WINDOW + 1):
            theirs = out / f"mame-{frame + d}.png"
            if not theirs.exists():
                continue
            diff = ImageChops.difference(mine, Image.open(theirs).convert("RGB"))
            count = sum(1 for px in diff.get_flattened_data() if px != (0, 0, 0))
            results.append((count, d))
        if not results:
            print(f"frame {frame}: MAME made no picture")
            return 1
        count, d = min(results)
        worst = max(worst, count)
        print(f"frame {frame}: {count} pixels differ (MAME frame {frame + d})")
    return 1 if worst else 0


if __name__ == "__main__":
    sys.exit(main())
