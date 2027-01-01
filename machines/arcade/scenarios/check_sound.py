"""Sound here against MAME's (a black box): the coin and fire sounds of 1942, the whole of a played run of any other game.

usage: check_sound.py MAME_EXE ROM_DIR GAME OUT_DIR RCD

Both play the same script: a coin, the start button, and (in a second run) repeated fire. The coin sound follows
silence, so it is compared as it is. The fire sound plays over the music, so what is compared is the difference between
the run with fire and the run without. Levels differ (the board's analogue filters are not modelled): the loudness
curves are compared by correlation.

A game on the other boards has music most of the time: the loudness curve and the pitch of the whole run are compared, with
QSound for each of its two channels.
"""
import itertools
import math
import os
import shutil
import struct
import subprocess
import sys
import wave
from array import array
from datetime import datetime
from pathlib import Path

from capture_mame import mame_input, pressed_before

FPS = 59.637
FRAMES = 1850
COIN = 600
START = 720  # late enough for the coin sound to be alone
FIRE = range(1600, 1800, 20)
HOLD = 6
WINDOW = 960  # 20 ms at 48 kHz


# games on QSound boards: two channels
STEREO = {"19xx", "1944", "gigawing", "sfa2", "sfa3", "avsp", "wof", "dino", "punisher", "slammast", "mbombrd"}
# games on the Irem M72 family's boards: 55 frames a second
IREM_M72 = {"rtype", "nspirit", "imgfight", "dbreed", "rtype2", "hharry", "airduel", "ltswords"}
# games on the 68000 boards of Cave, 57.55 frames a second
CAVE = {"ddonpach", "agallet", "hotdogst", "theroes"}
# frames MAME takes longer to start a game (capture_mame.py's --offset; -1 for the others)
LATER = {"rtype": 12}
# games without a start button
NO_START = {"mpumpkin"}
# games silent for longer than the usual run: the frames theirs takes
LONG = {"ghouls": 5400, "ddonpach": 4200}


def presses(game, fire):
    """Our (frame, control, frames held)."""
    out = [(COIN, "Coin1", HOLD)]
    if game not in NO_START:
        out.append((START, "Start1", HOLD))
    if fire:
        out += [(f, "Joy1A", HOLD) for f in FIRE]
    return out


def run_ours(rcd, game, rom, out, fire, channel=0):
    avi = out / f"ours-{fire}.avi"
    at = pressed_before(presses(game, fire), FRAMES)
    subprocess.run([rcd, "arcade", "--rom", rom, "--nvram", "none", "--rtc_time", f"{datetime.now():%Y-%m-%d %H:%M:%S}",
                    "--headless", "--frames", str(FRAMES), "--video-out", str(avi), *at],
                   check=True, capture_output=True)
    data = avi.read_bytes()
    # the sound stream's format: its tag, its channels and its rate
    auds = data.index(b"auds")
    channels, rate = struct.unpack("<HI", data[data.index(b"strf", auds) + 10:][:6])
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
    pcm = array("h", bytes(pcm))[channel % channels::channels]
    if rate == 48000:
        return pcm
    # a line between each two samples
    out_len = (len(pcm) - 1) * 48000 // rate
    at = ((i * rate // 48000, i * rate % 48000) for i in range(out_len))
    return array("h", (pcm[n] + (pcm[n + 1] - pcm[n]) * part // 48000 for n, part in at))


def run_mame(mame, roms, game, out, fire, channel=0):
    lua = out / f"mame-{fire}.lua"
    lua.write_text(mame_input(presses(game, fire), LATER.get(game, -1)), encoding="ascii")
    wav = out / f"mame-{fire}.wav"
    # MAME keeps settings and saved memory on exit, and gives a board's clock the time of day
    for saved in ("cfg", "nvram"):
        shutil.rmtree(out / saved, ignore_errors=True)
    ran = subprocess.run(
        [mame, game, "-rompath", roms, "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-cfg_directory", str(out / "cfg"), "-nvram_directory", str(out / "nvram"), "-autoboot_delay", "0",
         "-autoboot_script", str(lua), "-samplerate", "48000", "-wavwrite", str(wav),
         "-seconds_to_run", str(int(FRAMES / FPS) + 1)],
        check=True, cwd=out, capture_output=True, text=True, errors="replace",
    )
    if "[LUA ERROR]" in ran.stdout + ran.stderr:
        sys.exit(f"MAME's script failed: {ran.stdout}{ran.stderr}")
    with wave.open(str(wav)) as w:
        assert w.getframerate() == 48000
        pcm = array("h", w.readframes(w.getnframes()))[channel % w.getnchannels():: w.getnchannels()]
    return pcm[int(LATER.get(game, 0) / FPS * 48000):]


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


def crossings(pcm, first, last):
    """Upward zero crossings a second in each half second: a pitch that survives a difference of level. Taken below
    about 1 kHz (a running mean of 1 ms), where the two resamplers' differences above hearing's core do not reach. With
    each its loudness: a silence has no pitch."""
    size = 24000
    out = []
    for i in range(int(first / FPS * 48000), int(last / FPS * 48000) - size, size):
        sums = list(itertools.accumulate(pcm[i:i + size], initial=0))
        w = [(sums[k + 48] - sums[k]) / 48 for k in range(size - 48)]
        m = sum(w) / len(w)
        loud = math.sqrt(sum((x - m) ** 2 for x in w) / len(w))
        out.append((2 * sum(1 for a, b in zip(w, w[1:]) if a <= m < b), loud))
    return out


def whole(ours, mame) -> bool:
    ok = compare("whole run", envelope(ours, 60, FRAMES - 10), envelope(mame, 60, FRAMES - 10), 0.9)
    pairs = [(a, b) for a, b in zip(crossings(ours, 60, FRAMES - 10), crossings(mame, 60, FRAMES - 10))
             if b[0] > 50 and max(a[1], b[1]) > 10]
    ratio = sorted(a[0] / b[0] for a, b in pairs)[len(pairs) // 2]
    print(f"pitch: median ratio of zero crossings ours/MAME {ratio:.3f}")
    return ok and 0.95 < ratio < 1.05


def main() -> int:
    if len(sys.argv) != 6:
        print(__doc__)
        return 2
    global FRAMES, FPS
    mame, roms, game, out, rcd = sys.argv[1:]
    FRAMES = LONG.get(game, FRAMES)
    if game in IREM_M72:
        FPS = 8_000_000 / (512 * 284)
    if game in CAVE:
        FPS = 16_000_000 / 278_016
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    rcd = str(Path(rcd).resolve())
    cps1 = not game.startswith("1942")
    rom = os.path.join(roms, f"{game}.zip")
    if game in STEREO:
        good = [whole(run_ours(rcd, game, rom, out, 1, c), run_mame(mame, roms, game, out, 1, c)) for c in (0, 1)]
        return 0 if all(good) else 1
    ours = [run_ours(rcd, game, rom, out, f) for f in (0, 1)]
    theirs = [run_mame(mame, roms, game, out, f) for f in (0, 1)]
    if cps1:
        return 0 if whole(ours[1], theirs[1]) else 1
    ok = compare("coin", envelope(ours[0], COIN - 10, START - 5), envelope(theirs[0], COIN - 10, START - 5), 0.9)
    effect = [array("h", (max(-32768, min(32767, a - b)) for a, b in zip(r[1], r[0]))) for r in (ours, theirs)]
    ok &= compare("fire", *(envelope(e, FIRE.start, FIRE.stop + 30) for e in effect), 0.8)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
