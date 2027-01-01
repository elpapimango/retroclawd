#!/usr/bin/env python3
"""Runs every machine through the libretro core and through `rcd`, and compares the pictures.

    python tools/libretro_check.py [--core DLL] [--rcd EXE] [--media DIR] [--only a,b] [--jobs N] [--keep DIR]

Each case starts a machine in both for the same number of frames: the last picture has to be equal to the pixel. Then the
core saves its state, runs on, loads the state and runs on again: both pictures have to be equal too. Cases whose media or
system ROMs are not on this computer are skipped and named. `--media` is the checkout that holds the git-ignored media
(default: this one); `romm:<id>` cases use rcd's own download cache and never download.

The system ROMs are the files of `machines/*/roms` and of rcd's firmware cache. The core gets them as a frontend's system
folder, `rcd` as its cache, so a case also shows that both find the same ROMs. The programs for the home computers are made
here.
"""

import argparse
import concurrent.futures
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "rctools" / "scripts"))

# name | machine | frames | the flag of rcd and the file ("" starts the machine alone) | more arguments of rcd
ALONE = """sinclair-zx80 sinclair-zx81 sinclair-zx-spectrum sinclair-zx-spectrum-128 sinclair-zx-spectrum-2a3 amstrad-cpc464
amstrad-cpc664 amstrad-cpc6128 amstrad-cpc464plus amstrad-cpc6128plus commodore-c64 commodore-c128 commodore-vic20
commodore-pet commodore-cbm-8032 msx colecovision atari-800 atari-800xl atari-65xe atari-130xe atari-st atari-mega-st
atari-ste atari-5200 amiga-500 amiga-500plus amiga-1200 amiga-cd32 sharp-x68000 sharp-x68030 sega-cd""".split()
GAMES = [
    ("2600", "atari-2600", "--rom", "romm:10142"),
    ("5200", "atari-5200", "--rom", "romm:10911"),
    ("7800", "atari-7800", "--rom", "romm:11093"),
    ("lynx", "atari-lynx", "--rom", "romm:11416"),
    ("genesis", "sega-genesis", "--rom", "romm:6761"),
    ("32x", "sega-32x", "--rom", "romm:7579"),
    ("segacd", "sega-cd", "--disc", "romm:7657"),
    ("sms", "sega-master-system", "--rom", "software/roms/sms/*.sms"),
    ("gamegear", "sega-game-gear", "--rom", "software/roms/gg/A*.gg"),
    ("sg1000", "sega-sg-1000", "--rom", "software/roms/sms/Choplifter*.sg"),
    ("nes", "nintendo-nes", "--rom", "romm:8638"),
    ("snes", "nintendo-snes", "--rom", "romm:7893"),
    ("gameboy", "nintendo-game-boy", "--rom", "machines/nintendo/software/scenarios/picture.gb"),
    ("gameboycolor", "nintendo-game-boy-color", "--rom", "machines/nintendo/software/scenarios/picture.gbc"),
    ("pcengine", "nec-pc-engine", "--rom", "romm:7161"),
    ("pcenginecd", "nec-pc-engine-cd", "--disc", "machines/nec/software/cd/*.chd"),
    ("cd32", "amiga-cd32", "--disc", "romm:9903"),
    ("neogeo", "snk-neo-geo", "--rom", "romm:7017"),
    ("neogeo-mvs", "snk-neo-geo-mvs", "--rom", "romm:7017"),
    ("arcade", "arcade", "--rom", "machines/arcade/software/1942.zip"),
    ("arcade-cps1", "arcade", "--rom", "machines/arcade/software/willow.zip"),
    ("x68000", "sharp-x68000", "--disk", "romm:8807"),
    ("gx4000", "amstrad-gx4000", "--rom", "machines/amstrad/software/diagnostics/*.cpr"),
]
# the machine the core has to find by itself, where a file can be for several
CHOSEN = {"gx4000", "neogeo-mvs"}


def tap_file():
    """A Spectrum tape whose BASIC program starts by itself and paints the screen: 10 BORDER 2: PAPER 2: CLS: PAUSE 0"""
    num = lambda n: str(n).encode() + bytes([14, 0, 0, n, 0, 0])
    line = b"\xe7" + num(2) + b":\xda" + num(2) + b":\xfb:\xf2" + num(0) + b"\r"
    basic = b"\0\x0a" + len(line).to_bytes(2, "little") + line
    size = len(basic).to_bytes(2, "little")
    header = b"\0\0" + b"red".ljust(10) + size + b"\x0a\0" + size

    def block(data):
        parity = 0
        for b in data:
            parity ^= b
        data += bytes([parity])
        return len(data).to_bytes(2, "little") + data

    return block(header) + block(b"\xff" + basic)


def prg_file(start, border, colour):
    """A Commodore BASIC program: 10 POKE border,colour : 20 GOTO 20"""
    def line(address, number, text):
        following = address + len(text) + 5
        return following.to_bytes(2, "little") + number.to_bytes(2, "little") + text + b"\0", following

    first, following = line(start, 10, b"\x97 %d,%d" % (border, colour))
    second, _ = line(following, 20, b"\x89 20")
    return start.to_bytes(2, "little") + first + second + b"\0\0"


# file name | bytes | machine the core has to find | frames | a colour the picture has to show over at least a tenth
TYPED = [
    ("red.tap", tap_file(), "sinclair-zx-spectrum", 900, (200, 0, 0)),
    ("c64.prg", prg_file(0x0801, 53280, 2), "commodore-c64", 400, None),
    ("vic20.prg", prg_file(0x1001, 36879, 42), "commodore-vic20", 400, None),
    ("c128.prg", prg_file(0x1C01, 53280, 2), "commodore-c128", 600, None),
]


def cache_dir():
    for name, tail in (("RETROCLAWD_CACHE_DIR", ""), ("LOCALAPPDATA", "retroclawd/cache"), ("XDG_CACHE_HOME", "retroclawd"),
                       ("HOME", ".cache/retroclawd")):
        if os.environ.get(name):
            return pathlib.Path(os.environ[name]) / tail
    return pathlib.Path(".")


class Lacking(Exception):
    """A system ROM is not here."""


def stage_firmware(media, work):
    """The system ROMs on this computer as the core's system folder and as a firmware cache for rcd."""
    import hashlib
    import shutil
    system, cache = work / "system", work / "cache" / "firmware"
    for folder in (system, cache):
        folder.mkdir(parents=True, exist_ok=True)
    files = list(media.glob("machines/*/roms/**/*")) + list((cache_dir() / "firmware").glob("*"))
    images = [p.read_bytes() for p in files if p.is_file() and p.stat().st_size <= 8 << 20]
    halves = {p.name: p.read_bytes() for p in media.glob("machines/commodore/roms/c128/basic?i-*.bin")}
    low, high = ([d for n, d in halves.items() if n.startswith(s)] for s in ("basiclo", "basichi"))
    halves = [low[0] + high[0]] if low and high else []
    for data in images + halves:
        name = hashlib.sha1(data).hexdigest() + ".bin"
        (cache / name).write_bytes(data)
        (system / name).write_bytes(data)
    for zipped in media.glob("machines/snk/roms/neogeo.zip"):
        shutil.copy(zipped, system)


def find(media, source):
    if source.startswith("romm:"):
        folder, pattern = cache_dir() / "romm" / f"rom-{source[5:]}", "*"
    else:
        folder, pattern = media, source
    files = sorted(p for p in folder.glob(pattern) if p.is_file() and p.suffix != ".part") if folder.is_dir() else []
    return files[0] if files else None


def read_png(path):
    """Width, height and RGB bytes of a PNG as rcd writes them."""
    import struct
    import zlib
    data, at, packed, head = path.read_bytes(), 8, b"", None
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        if kind == b"IHDR":
            head = struct.unpack(">IIBBBBB", data[at + 8:at + 8 + size])
        elif kind == b"IDAT":
            packed += data[at + 8:at + 8 + size]
        at += size + 12
    width, height, depth, colour = head[:4]
    channels = {2: 3, 6: 4}[colour]
    assert depth == 8
    raw, stride, rows, before = zlib.decompress(packed), width * channels, [], bytes(width * channels)
    for y in range(height):
        start = y * (stride + 1)
        kind, row = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        for x in range(stride) if kind else ():
            a = row[x - channels] if x >= channels else 0
            b, c = before[x], before[x - channels] if x >= channels else 0
            if kind == 4:
                p = a + b - c
                near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
            row[x] = (row[x] + {1: a, 2: b, 3: (a + b) // 2, 4: near if kind == 4 else 0}[kind]) & 255
        before = bytes(row)
        rows.append(before if channels == 3 else bytes(v for i, v in enumerate(before) if i % 4 != 3))
    return width, height, b"".join(rows)


def core_side(args):
    """One case in the core, in a process of its own: prints what happened, writes the picture."""
    import libretro_run
    os.makedirs(args.saves, exist_ok=True)
    front = libretro_run.Frontend(args.core, args.saves, dict(o.split("=", 1) for o in args.option))
    if args.system:
        front.system_dir = args.system.encode()
    front.load(args.file or None)
    assert front.av.timing.fps > 20 and front.av.timing.sample_rate > 8000, "timing"
    for _ in range(args.frames):
        front.core.retro_run()
    width, height, rgb = front.frame
    pathlib.Path(args.picture).write_bytes(libretro_run.png_bytes(width, height, rgb))
    sound = max(map(abs, front.audio), default=0)
    seconds = len(front.audio) / 2 / front.av.timing.sample_rate
    expected = args.frames / front.av.timing.fps
    state = front.state()
    front.core.retro_unserialize.argtypes = [libretro_run.ctypes.c_void_p, libretro_run.ctypes.c_size_t]
    front.core.retro_unserialize.restype = libretro_run.ctypes.c_bool
    again = []
    for _ in range(2 if state else 0):
        if again and not front.core.retro_unserialize(state, len(state)):
            again.append("refused")
            break
        for _ in range(40):
            front.core.retro_run()
        again.append(front.frame)
    verdict = "STATE DIFFERS: none" if not state else "state ok" if again[0] == again[1] else "STATE DIFFERS"
    front.core.retro_unload_game()
    front.core.retro_deinit()
    print(f"{verdict}, {len(state) // 1024} KB, {width}x{height}, {front.av.timing.fps:.2f} Hz, "
          f"{f'{front.av_changes} rate changes, ' if front.av_changes else ''}sound {seconds / expected * 100:.0f}% peak {sound}", flush=True)
    os._exit(0)


def run_core(args, work, name, file, frames, options):
    picture = work / f"{name}-core.png"
    command = [sys.executable, __file__, "--core", args.core, "--core-side", "--frames", str(frames), "--picture", str(picture),
               "--saves", str(work / f"{name}-saves"), "--file", str(file or ""), "--system", str(work / "system")]
    for option in options:
        command += ["--option", option]
    env = dict(os.environ, RETROCLAWD_CACHE_DIR=str(work / "no-cache"))
    done = subprocess.run(command, capture_output=True, text=True, timeout=400, errors="replace", env=env)
    if done.returncode != 0:
        lines = (done.stderr + done.stdout).strip().splitlines()
        said = [line for line in lines if line.startswith("core says:")]
        if any("System ROMs go in" in line for line in said):
            raise Lacking(said[-1])
        raise RuntimeError(f"core: exit {done.returncode}: " + " / ".join(said[-2:] or lines[-2:]))
    return picture, done.stdout.strip()


def compare(args, work, name, machine, frames, flag, file, chosen):
    options = [f"retroclawd_machine={machine}"] if chosen or not file else []
    picture, said = run_core(args, work, name, file, frames, options)
    other = work / f"{name}-rcd.png"
    command = [args.rcd, machine, "--headless", "--frames", str(frames), "--dump-screen", str(other), "--firmware", "auto"]
    folder = work / f"{name}-rcd"
    folder.mkdir(exist_ok=True)
    env = dict(os.environ, RETROCLAWD_CONFIG_DIR=str(folder), RETROCLAWD_CACHE_DIR=str(work / "cache"))
    if machine.startswith("snk-"):
        command += ["--memory-card", str(folder / "card.bin")]  # the core has a card in the slot, and the BIOS looks at it
    done = subprocess.run(command + ([flag, str(file)] if file else []), capture_output=True, text=True, timeout=400, cwd=folder,
                          env=env, errors="replace")
    if done.returncode != 0:
        raise RuntimeError("rcd: " + " / ".join(done.stderr.strip().splitlines()[-2:]))
    a, b = read_png(picture), read_png(other)
    if a[:2] != b[:2]:
        return False, f"SIZE {a[0]}x{a[1]}, rcd {b[0]}x{b[1]}; {said}"
    differ = sum(a[2][i:i + 3] != b[2][i:i + 3] for i in range(0, len(a[2]), 3)) if a[2] != b[2] else 0
    flat = " (one colour)" if a[2] == a[2][:3] * (len(a[2]) // 3) else ""
    bad = differ or "DIFFERS" in said
    return not bad, (f"{differ} PIXELS DIFFER" if differ else "equal") + f"{flat}; {said}"


def typed(args, work, name, data, machine, frames, colour):
    file = work / name
    file.write_bytes(data)
    label = name.replace(".", "-")
    picture, said = run_core(args, work, label, file, frames, [])
    log = said
    width, height, rgb = read_png(picture)
    # the program paints a border or a screen the machine does not start with
    empty, _ = run_core(args, work, label + "-empty", None, frames, [f"retroclawd_machine={machine}"])
    w, h, plain = read_png(empty)
    corner, before = tuple(rgb[:3]), tuple(plain[:3])
    good = (w, h) == (width, height) and corner != before and "DIFFERS" not in said
    return good, f"border {before} -> {corner}; {log}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    exe, dll = (".exe", "retroclawd_libretro.dll") if os.name == "nt" else (
        "", "retroclawd_libretro." + ("dylib" if sys.platform == "darwin" else "so"))
    release = ROOT / "target" / "release"
    parser.add_argument("--core", default=str(release / dll))
    parser.add_argument("--rcd", default=str(release / ("rcd" + exe)))
    parser.add_argument("--media", type=pathlib.Path, default=ROOT)
    parser.add_argument("--only", default="")
    parser.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 4) // 3))
    parser.add_argument("--keep", type=pathlib.Path)
    parser.add_argument("--frames", type=int, default=300)
    for hidden in ("--picture", "--saves", "--file", "--system"):
        parser.add_argument(hidden, help=argparse.SUPPRESS)
    parser.add_argument("--option", action="append", default=[], help=argparse.SUPPRESS)
    parser.add_argument("--core-side", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.core_side:
        return core_side(args)
    args.core, args.rcd = os.path.abspath(args.core), os.path.abspath(args.rcd)

    work = args.keep or pathlib.Path(tempfile.mkdtemp(prefix="libretro-check-"))
    work.mkdir(parents=True, exist_ok=True)
    work = work.resolve()
    stage_firmware(args.media, work)
    wanted = set(filter(None, args.only.split(",")))
    jobs, skipped = {}, []
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for machine in ALONE:
            if not wanted or machine in wanted:
                jobs[machine] = pool.submit(compare, args, work, machine, machine, args.frames, "", None, True)
        for name, machine, flag, source in GAMES:
            if wanted and name not in wanted:
                continue
            file = find(args.media, source)
            if file is None:
                skipped.append(f"{name}: no {source}")
                continue
            jobs[name] = pool.submit(compare, args, work, name, machine, args.frames, flag, file, name in CHOSEN)
        for name, data, machine, frames, colour in TYPED:
            if not wanted or name in wanted:
                jobs[name] = pool.submit(typed, args, work, name, data, machine, frames, colour)
        failed = good_ones = 0
        for name, job in jobs.items():
            try:
                good, text = job.result()
            except Lacking as e:
                skipped.append(f"{name}: {e}")
                continue
            except Exception as e:  # noqa: BLE001: one case must not end the run
                good, text = False, str(e)
            failed += not good
            good_ones += good
            print(f"{'ok  ' if good else 'FAIL'} {name}: {text}", flush=True)
    for name in skipped:
        print(f"skip {name}")
    print(f"{good_ones} good, {failed} bad, {len(skipped)} skipped; pictures in {work}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
