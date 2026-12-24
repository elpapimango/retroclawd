#!/usr/bin/env python3
"""Builds a 32X probe cartridge and runs it in MAME, in PicoDrive and here: run_32x_probe.py NAME [--frames N] [--only mame,pico,ours]

NAME_sh2.s holds both SH-2 programs, assembled for the start of SDRAM (labels `master` and `slave` are where they start);
NAME_68k.s, if there is one, gives the 68000's `setup` and `finish`. main_copy.s is the 68000's main program: it leaves the
longs the master sends in work RAM from $FF0000. The results of each emulator are compared, and written to --work.

The cartridge needs Sega's initial program ($3F0-$7FF), which the BIOS checks: it is read from a cartridge of the owner's
(RC_32X_DONOR, default the first *.32x in software/32x) and, like everything built here, never committed. MAME needs its three
BIOS files in software/32x/mame/32x, PicoDrive in software/32x/bios.
Paths: RCASM, RC_MAME, RC_ORACLE_CORES, RC_SEGA_SOFTWARE, RETROCLAWD_BIN (or RC_32X_PROBE, the example of the sega32x crate)."""
import argparse
import os
import re
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
SEGA = HERE.parent.parent
REPO = SEGA.parent.parent
SOFT = Path(os.environ.get("RC_SEGA_SOFTWARE", SEGA / "software")) / "32x"
RCASM = os.environ.get("RCASM", "rcasm")
MAME = Path(os.environ.get("RC_MAME", r"C:\Users\matti\Workspace\Emulators\Mame"))
CORES = Path(os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
RCDD = os.environ.get("RETROCLAWD_BIN", str(REPO / "target" / "release" / "rcdd.exe"))
QUICK = os.environ.get("RC_32X_PROBE")  # the crate's own example `probe`, which builds in seconds
SDRAM_SOURCE = 0x20000  # where the SH-2 programs stand in the cartridge


def assemble(cpu, src, out):
    sym = out.with_suffix(".sym")
    r = subprocess.run([RCASM, "--cpu", cpu, "-f", "bin", str(src), "-o", str(out), "--symbols", str(sym), "--force"],
                       cwd=HERE, capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stderr or r.stdout)
    names = dict(re.findall(r"^(\S+) = \$([0-9A-Fa-f]+)", sym.read_text(), re.M))
    return out.read_bytes(), {k: int(v, 16) for k, v in names.items()}


def donor():
    path = os.environ.get("RC_32X_DONOR") or next(iter(sorted(SOFT.glob("*.32x"))), None)
    if not path:
        sys.exit("no donor cartridge: set RC_32X_DONOR")
    return Path(path).read_bytes()[0x3F0:0x800]


def build(name, work):
    if (HERE / f"{name}s.py").exists():
        inc = subprocess.run([sys.executable, str(HERE / f"{name}s.py")], capture_output=True, text=True, check=True).stdout
        (work / f"{name}s.inc").write_text(inc)
    sh2, names = assemble("sh2", with_includes(HERE / f"{name}_sh2.s", work), work / f"{name}_sh2.bin")
    own = HERE / f"{name}_68k.s"
    main = work / f"{name}_main.s"
    tail = own.read_text() if own.exists() else "setup:  rts\nfinish: rts\n"
    main.write_text((HERE / "main_copy.s").read_text() + tail)
    code, _ = assemble("68000", with_includes(main, work), work / f"{name}_main.bin")
    sh2 += bytes(-len(sh2) % 4)
    rom = bytearray(b"\xFF" * 0x80000)
    rom[0:8] = struct.pack(">II", 0x01000000, 0x3F0)
    for i in range(2, 64):
        rom[4 * i:4 * i + 4] = struct.pack(">I", 0x880200 + 6 * i)
        rom[0x200 + 6 * i:0x206 + 6 * i] = struct.pack(">HI", 0x4EF9, 0x880200 + 6 * i)  # an exception stays there
    text = lambda s, n: s.encode().ljust(n)[:n]
    rom[0x100:0x200] = (text("SEGA 32X", 16) + text("(C)RCLW 2026.DEC", 16) + text("RETROCLAWD PROBE", 48) * 2
                        + text("GM 00000000-00", 14) + b"\0\0" + text("J", 16)
                        + struct.pack(">IIII", 0, len(rom) - 1, 0xFF0000, 0xFFFFFF) + b" " * 64 + text("JUE", 16))
    rom[0x3C0:0x3F0] = b"MARS CHECK MODE " + struct.pack(
        ">8I", 0, SDRAM_SOURCE, 0, len(sh2), names["master"], names["slave"], 0x06000000, 0x06000000)
    rom[0x3F0:0x800] = donor()
    rom[0x800:0x800 + len(code)] = code
    rom[SDRAM_SOURCE:SDRAM_SOURCE + len(sh2)] = sh2
    rom[0x18E:0x190] = struct.pack(">H", sum(struct.unpack(f">{(len(rom) - 0x200) // 2}H", rom[0x200:])) & 0xFFFF)
    path = work / f"{name}.32x"
    path.write_bytes(rom)
    return path


def with_includes(src, work):
    """The source with its .include lines put in, from this folder or from what was made in `work`."""
    out = work / src.name
    lines = []
    for line in src.read_text().splitlines():
        m = re.match(r'\s*\.include\s+"(.+)"', line)
        if m:
            p = HERE / m[1]
            line = (p if p.exists() else work / m[1]).read_text()
        lines.append(line)
    out.write_text("\n".join(lines) + "\n")
    return out


def mame(rom, frames, work):
    out = work / "mame"
    out.mkdir(exist_ok=True)
    env = dict(os.environ, MAME_FRAMES=str(frames), MAME_OUT=str(out))
    subprocess.run([str(MAME / "mame.exe"), "32x", "-rompath", str(SOFT / "mame"), "-cart", str(rom), "-video", "none", "-sound",
                    "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run", str(frames // 50 + 5), "-autoboot_script",
                    str(HERE.parent / "mame_dump.lua"), "-cfg_directory", str(out), "-nvram_directory", str(out),
                    "-snapshot_directory", str(out)], cwd=MAME, env=env, capture_output=True)
    return (out / f"m{frames}.ram").read_bytes()


def pico(rom, frames, work):
    out = work / "pico.ram"
    subprocess.run([sys.executable, str(REPO / "rctools/scripts/libretro_run.py"), str(CORES / "picodrive_libretro.dll"), str(rom),
                    "--frames", str(frames), "--system-dir", str(SOFT / "bios"), "--out-ram", str(out), "--swap16"],
                   capture_output=True, check=True)
    return out.read_bytes()


def ours(rom, frames, work):
    out = work / "ours.ram"
    bios = SOFT / "bios"
    if QUICK:
        subprocess.run([QUICK, str(rom), "--bios", str(bios), "--frames", str(frames), "--out", str(work / "ours"), "--ram", str(out)],
                       check=True)
        return out.read_bytes()
    subprocess.run([RCDD, "sega-32x", "--rom", str(rom), "--headless", "--frames", str(frames), "--rom-bios-68k",
                    str(bios / "32X_G_BIOS.BIN"), "--rom-bios-master", str(bios / "32X_M_BIOS.BIN"), "--rom-bios-slave",
                    str(bios / "32X_S_BIOS.BIN"), "--dump-memory", "main@0xFF0000:0x10000", "--dump-memory-out", str(out)],
                   capture_output=True, check=True)
    return out.read_bytes()


def words(ram):
    n = next((i for i in range(0, 0xFFF0, 4) if ram[i:] and not any(ram[i:0xFFF0])), 0xFFF0)
    return struct.unpack(f">{n // 4}I", ram[:n]), ram[0xFFF0:0xFFF4].hex() == "600d600d"


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("name")
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--only", default="mame,pico,ours")
    ap.add_argument("--work", default=str(SOFT / "work"))
    ap.add_argument("--all", action="store_true", help="print every long, not only the ones that differ")
    a = ap.parse_args()
    work = Path(a.work)
    work.mkdir(parents=True, exist_ok=True)
    rom = build(a.name, work)
    runs = {k: {"mame": mame, "pico": pico, "ours": ours}[k] for k in a.only.split(",")}
    with ThreadPoolExecutor() as pool:
        got = dict(zip(runs, pool.map(lambda f: f(rom, a.frames, work), runs.values())))
    res = {}
    for k, ram in got.items():
        res[k], done = words(ram)
        print(f"{k}: {len(res[k])} longs, {'complete' if done else 'NOT FINISHED'}")
        (work / f"{a.name}.{k}.txt").write_text("\n".join(f"{v:08X}" for v in res[k]) + "\n")
    made = work / f"{a.name}s.inc"
    names = re.findall(r"^;#(.*)", made.read_text(), re.M) if made.exists() else []
    top = max(map(len, res.values()))
    for i in range(top):
        row = [r[i] if i < len(r) else None for r in res.values()]
        if a.all or len(set(row)) > 1:
            print(f"{names[i] if i < len(names) else i:42}", *("--------" if v is None else f"{v:08X}" for v in row))
