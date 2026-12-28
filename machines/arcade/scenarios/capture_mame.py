"""Pictures from MAME (a black box) at chosen frames, to compare with ours. Goldens are never committed.

usage: capture_mame.py MAME_EXE ROM_DIR GAME OUT_DIR FRAME... [--compare RCD]

With --compare, each frame is also run here (`RCD arcade --headless`) and the nearest of MAME's frames within two is
reported with the number of pixels that differ.

--input FRAME:CONTROL:HOLD (repeatable) presses a control on both sides: CONTROL by our name (Coin1, Start1, Joy1Right,
Joy1A ...), from our frame FRAME for HOLD frames. MAME gets it --offset frames earlier, its frame count being behind.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

WINDOW = 2
# our control names and MAME's input fields
FIELDS = {"Coin1": "Coin 1", "Coin2": "Coin 2", "Start1": "1 Player Start", "Start2": "2 Players Start",
          "Coin3": "Coin 3", "Start3": "3 Players Start", "Service": "Service 1"}
for n in (1, 2, 3):
    for mine, theirs in (("Up", "Up"), ("Down", "Down"), ("Left", "Left"), ("Right", "Right"),
                         ("A", "Button 1"), ("B", "Button 2"), ("C", "Button 3"), ("D", "Button 4"),
                         ("E", "Button 5"), ("F", "Button 6")):
        FIELDS[f"Joy{n}{mine}"] = f"P{n} {theirs}"
    # Street Fighter II names its six buttons: a field may have several names, the one the game has is pressed
    for mine, theirs in (("A", "Jab Punch"), ("B", "Strong Punch"), ("C", "Fierce Punch"), ("D", "Short Kick"),
                         ("E", "Forward Kick"), ("F", "Roundhouse Kick")):
        key = f"Joy{n}{mine}"
        FIELDS[key] = "|".join(filter(None, [FIELDS.get(key), f"P{n} {theirs}"]))


def mame_input(events, offset: int) -> str:
    """Lua that presses and releases the fields at MAME's frames."""
    if not events:
        return ""
    changes = {}
    for frame, control, hold in events:
        changes.setdefault(frame + offset, []).append((FIELDS[control], 1))
        changes.setdefault(frame + offset + hold, []).append((FIELDS[control], 0))
    table = ",".join(
        "[%d]={%s}" % (f, ",".join(f"{{'{name}',{v}}}" for name, v in c)) for f, c in sorted(changes.items())
    )
    return (
        "local changes = {%s}\n" % table
        + "local fields = {}\n"
        + "for _, port in pairs(manager.machine.ioport.ports) do\n"
        + "  for name, field in pairs(port.fields) do fields[name] = field end\n"
        + "end\n"
        + "local function field(names)\n"
        + "  for name in names:gmatch('[^|]+') do if fields[name] then return fields[name] end end\n"
        + "end\n"
        + "emu.register_frame_done(function()\n"
        + "  local c = changes[manager.machine.screens[':screen']:frame_number()]\n"
        + "  if c then for _, e in ipairs(c) do field(e[1]):set_value(e[2]) end end\n"
        + "end, 'input')\n"
    )


def event(text: str):
    frame, control, hold = text.split(":")
    if control not in FIELDS:
        raise argparse.ArgumentTypeError(f"unknown control {control}")
    return int(frame), control, int(hold)


def pressed_before(events, last: int):
    """Our --at arguments for the presses and releases before frame `last`."""
    out = []
    for frame, control, hold in events:
        for at, what in ((frame, "key_down"), (frame + hold, "key_up")):
            if at < last:
                out += ["--at", f"{at}:{what}={control}"]
    return out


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
    p.add_argument("--input", type=event, action="append", default=[], metavar="FRAME:CONTROL:HOLD")
    p.add_argument("--offset", type=int, default=-1, help="MAME's frame number minus ours")
    a = p.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    wanted = sorted({f + d for f in a.frames for d in range(-WINDOW, WINDOW + 1)})
    # MAME saves switch settings on exit: every run starts from the factory's
    for saved in ("cfg", "nvram"):
        shutil.rmtree(out / saved, ignore_errors=True)
    lua = out / "snap.lua"
    lua.write_text(
        a.mame_lua + "\n" + mame_input(a.input, a.offset) + "local want = {%s}\n" % ",".join(f"[{f}]=true" for f in wanted)
        + "local screen = manager.machine.screens[':screen']\n"
        + "emu.register_frame_done(function()\n"
        + "  local n = screen:frame_number()\n"
        + "  if want[n] then want[n] = nil; screen:snapshot(string.format('mame-%d.png', n)) end\n"
        + "end)\n",
        encoding="ascii",
    )
    seconds = wanted[-1] // 59 + 2
    subprocess.run(
        [a.mame, a.game, "-rompath", str(Path(a.roms).resolve()), "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-cfg_directory", str(out / "cfg"), "-nvram_directory", str(out / "nvram"), "-snapshot_directory", str(out),
         "-snapview", "native", "-autoboot_delay", "0", "-autoboot_script", str(lua),
         "-seconds_to_run", str(seconds)],
        check=True, cwd=out,
    )
    if not a.compare:
        return 0
    from PIL import Image, ImageChops

    worst = 0
    for frame in a.frames:
        ours = out / f"rcd-{frame}.png"
        ran = subprocess.run(
            [str(Path(a.compare).resolve()), "arcade", "--rom", os.path.join(a.roms, f"{a.game}.zip"), "--headless", "--frames",
             str(frame), "--nvram", "none", "--dump-screen", str(ours), *(["--dips", a.dips] if a.dips else []),
             *pressed_before(a.input, frame)],
            check=False, capture_output=True, text=True,
        )
        if ran.returncode:
            print(f"frame {frame}: {a.compare} failed: {ran.stderr.strip()}")
            return 1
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
