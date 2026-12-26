"""The coin and fire sounds here against MAME's (a black box), for the Capcom 1942 board.

usage: check_sound.py MAME_EXE ROM_DIR GAME OUT_DIR RCD

Both play the same script: a coin, the start button, and (in a second run) repeated fire. The coin sound follows
silence, so it is compared as it is. The fire sound plays over the music, so what is compared is the difference between
the run with fire and the run without. Levels differ (the board's analogue filters are not modelled): the loudness
curves are compared by correlation.
"""
import math
import os
import struct
import subprocess
import sys
import wave
from array import array
from pathlib import Path

FPS = 59.637
FRAMES = 1850
COIN = 600
START = 720  # late enough for the coin sound to be alone
FIRE = range(1600, 1800, 20)
HOLD = 6
# our input lands one frame after MAME's scripted one (the pictures match with this shift)
SHIFT = 1
WINDOW = 960  # 20 ms at 48 kHz


def presses(fire):
    """(frame, down?, our key, MAME port, MAME field)"""
    out = [(COIN, "Coin1", ":SYSTEM", "Coin 1"), (START, "Start1", ":SYSTEM", "1 Player Start")]
    if fire:
        out += [(f, "Joy1A", ":P1", "P1 Button 1") for f in FIRE]
    return [(f + d, d == 0, k, port, field) for f, k, port, field in out for d in (0, HOLD)]


def run_ours(rcd, rom, out, fire):
    avi = out / f"ours-{fire}.avi"
    at = []
    for frame, down, key, _, _ in presses(fire):
        at += ["--at", f"{frame + SHIFT}:key_{'down' if down else 'up'}={key}"]
    subprocess.run([rcd, "arcade", "--rom", rom, "--headless", "--frames", str(FRAMES), "--video-out", str(avi), *at],
                   check=True, capture_output=True)
    data = avi.read_bytes()
    i, pcm = data.find(b"movi") + 4, bytearray()
    while i + 8 <= len(data):
        tag, n = data[i:i + 4], struct.unpack("<I", data[i + 4:i + 8])[0]
        if tag == b"idx1":
            break
        if tag == b"LIST":
            i += 12
            continue
        if tag[2:] == b"wb":
            pcm += data[i + 8:i + 8 + n]
        i += 8 + n + (n & 1)
    return array("h", bytes(pcm))


def run_mame(mame, roms, game, out, fire):
    lua = out / f"mame-{fire}.lua"
    lua.write_text(
        "local screen = manager.machine.screens[':screen']\n"
        "local script = {%s}\n" % ",".join(
            f"{{{f},'{port}','{field}',{int(down)}}}" for f, down, _, port, field in presses(fire))
        + "emu.register_frame_done(function()\n"
        "  local n = screen:frame_number()\n"
        "  for _, s in ipairs(script) do\n"
        "    if s[1] == n then manager.machine.ioport.ports[s[2]].fields[s[3]]:set_value(s[4]) end\n"
        "  end\n"
        "end)\n",
        encoding="ascii",
    )
    wav = out / f"mame-{fire}.wav"
    subprocess.run(
        [mame, game, "-rompath", roms, "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-cfg_directory", str(out / "cfg"), "-nvram_directory", str(out / "nvram"), "-autoboot_delay", "0",
         "-autoboot_script", str(lua), "-samplerate", "48000", "-wavwrite", str(wav),
         "-seconds_to_run", str(int(FRAMES / FPS) + 1)],
        check=True, cwd=out, capture_output=True,
    )
    with wave.open(str(wav)) as w:
        assert w.getframerate() == 48000
        return array("h", w.readframes(w.getnframes()))[:: w.getnchannels()]


def envelope(pcm, first, last):
    """Loudness (RMS about the mean) of each window between two frames."""
    a, b = int(first / FPS * 48000), int(last / FPS * 48000)
    out = []
    for i in range(a, b - WINDOW, WINDOW):
        w = pcm[i:i + WINDOW]
        m = sum(w) / len(w)
        out.append(math.sqrt(sum((x - m) ** 2 for x in w) / len(w)))
    return out


def correlation(x, y):
    mx, my = sum(x) / len(x), sum(y) / len(y)
    num = sum((a - mx) * (b - my) for a, b in zip(x, y))
    den = math.sqrt(sum((a - mx) ** 2 for a in x) * sum((b - my) ** 2 for b in y))
    return num / den if den else 0.0


def compare(name, ours, mame, need):
    # up to 100 ms apart
    best, lag = max((correlation(ours[max(k, 0):len(ours) + min(k, 0)], mame[max(-k, 0):len(mame) - max(k, 0)]), k)
                    for k in range(-5, 6))
    loud_ours, loud_mame = max(ours), max(mame)
    ok = loud_ours > 100 and loud_mame > 100 and best >= need
    print(f"{name}: {'ok' if ok else 'DIFFERS'}  correlation {best:.3f} (need {need}), ours {lag * 20:+d} ms, "
          f"peak loudness ours {loud_ours:.0f} / MAME {loud_mame:.0f}")
    return ok


def main() -> int:
    if len(sys.argv) != 6:
        print(__doc__)
        return 2
    mame, roms, game, out, rcd = sys.argv[1:]
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    rcd = str(Path(rcd).resolve())
    rom = os.path.join(roms, f"{game}.zip")
    ours = [run_ours(rcd, rom, out, f) for f in (0, 1)]
    theirs = [run_mame(mame, roms, game, out, f) for f in (0, 1)]
    ok = compare("coin", envelope(ours[0], COIN - 10, START - 5), envelope(theirs[0], COIN - 10, START - 5), 0.9)
    effect = [array("h", (max(-32768, min(32767, a - b)) for a, b in zip(r[1], r[0]))) for r in (ours, theirs)]
    ok &= compare("fire", *(envelope(e, FIRE.start, FIRE.stop + 30) for e in effect), 0.8)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
