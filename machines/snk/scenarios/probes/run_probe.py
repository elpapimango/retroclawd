#!/usr/bin/env python3
"""Runs a measuring program (a 68000 source in this folder, assembled for $7C000) in this machine and in FinalBurn Neo, and
prints the work RAM words it leaves at $100000 side by side.

    run_probe.py lspc.asm [--frames 600] [--work DIR]

The program goes into Cyber-Lip's program ROM (`010-p1.p1`, 512 KiB, 16 KiB free at its end): USER ($122) jumps to its
`start`, the level 1 and 2 vectors ($64, $68) to its `vblank` and `timer`. FinalBurn Neo identifies sets by checksum; with
its option `fbneo-allow-patched-romsets` it takes the set from `<system>/fbneo/patched/`, so the script makes a private
system folder (the BIOS copied in) under --work and leaves the RetroArch install as it is. Nothing here is committed: the
sets, the BIOS and the outputs stay under --work.

With `--mame MAME.EXE` MAME runs it as a third column: the patched set and a `neogeo.zip` (MAME's own from `roms/` beside
MAME.EXE, else the reference's) go into a private rompath, and an autoboot Lua script writes the work RAM after the same number of frames
(MAME loads the set with a checksum warning; nothing in its install changes).

Paths: RC_NEOGEO_SETS (default machines/snk/software/sets), RC_ORACLE_CORES, RC_ORACLE_SYSTEM, RCASM.
"""
import argparse
import os
import shutil
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SNK = HERE.parent.parent
REPO = SNK.parent.parent
SETS = Path(os.environ.get("RC_NEOGEO_SETS", SNK / "software" / "sets"))
CORES = Path(os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
SYSTEM = Path(os.environ.get("RC_ORACLE_SYSTEM", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\system"))
RCASM = Path(os.environ.get("RCASM", REPO.parent / "retroclawd-tools" / "target" / "release" / "rcasm.exe"))
RUNNER = REPO / "rctools" / "scripts" / "libretro_run.py"
ORG = 0x7C000
P1 = "010-p1.p1"


def assemble(src, work):
    out, sym = work / "probe.bin", work / "probe.sym"
    subprocess.run([str(RCASM), "--force", "--cpu", "68000", str(src), "-o", str(out), "-s", str(sym)], check=True,
                   cwd=HERE, capture_output=True)
    syms = {}
    for line in sym.read_text().splitlines():  # "name = $07C000"
        name, _, value = line.partition(" = ")
        if value.startswith("$"):
            syms[name.strip()] = int(value[1:], 16)
    for p in ("start", "vblank", "timer"):
        if p not in syms:
            sys.exit(f"{sym}: no symbol {p}")
    return out.read_bytes(), syms


def patched_set(code, syms, work):
    """Cyber-Lip with the program in: the program ROM file is byte-swapped by words (fact N10)."""
    src = zipfile.ZipFile(SETS / "cyberlip.zip")
    p = bytearray(src.read(P1))
    be = bytearray(p[i ^ 1] for i in range(len(p)))
    assert be[0x100:0x107] == b"NEO-GEO"
    assert all(b == 0xFF for b in be[ORG:ORG + len(code)]), "the free space is not free"
    be[ORG:ORG + len(code)] = code
    be[0x122:0x128] = b"\x4e\xf9" + struct.pack(">I", syms["start"])  # jmp start
    assert struct.unpack_from(">II", be, 0x64) == (0x2296, 0x2408), "Cyber-Lip's handlers moved (GAMEVBL, GAMETIM)"
    struct.pack_into(">I", be, 0x64, syms["vblank"])
    struct.pack_into(">I", be, 0x68, syms["timer"])
    p = bytes(be[i ^ 1] for i in range(len(be)))
    out = work / "cyberlip.zip"
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for info in src.infolist():
            z.writestr(info.filename, p if info.filename == P1 else src.read(info.filename))
    return out


def run_ours(game, frames, work, aes=False):
    dump = work / "ours"
    dump.mkdir(exist_ok=True)
    env = dict(os.environ, RC_NEOGEO_ZIP=str(SYSTEM / "fbneo" / "neogeo.zip"), RC_GAME=str(game), RC_FRAMES=str(frames), RC_STEPS="1000000000",
               RC_DUMP_WORK=str(dump / "work.bin"))
    if aes:
        env.update(RC_AES="1", RC_BIOS_NAME="uni-bios_4_0.rom")
    r = subprocess.run(["cargo", "test", "-q", "--release", "-p", "neogeo", "--test", "bios", "--", "--ignored",
                        "--nocapture", "first_fetches"], cwd=REPO, env=env, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(r.stdout[-2000:] + r.stderr[-2000:])
    return (dump / "work.bin").read_bytes()


def run_reference(game, frames, work, aes=False):
    system = work / "system"
    (system / "fbneo" / "patched").mkdir(parents=True, exist_ok=True)
    shutil.copyfile(SYSTEM / "fbneo" / "neogeo.zip", system / "fbneo" / "neogeo.zip")
    shutil.copyfile(game, system / "fbneo" / "patched" / "cyberlip.zip")
    ram = work / "ref.bin"
    cmd = [sys.executable, "-I", str(RUNNER), str(CORES / "fbneo_libretro.dll"), str(SETS / "cyberlip.zip"),
           "--frames", str(frames), "--system-dir", str(system), "--option", "fbneo-allow-patched-romsets=enabled",
           "--out-ram", str(ram)]
    if aes:
        cmd += ["--option", "fbneo-neogeo-mode=UNIBIOS", "--option", "fbneo-dipswitch-cyberlip-Unibios_mode=AES"]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=1800)
    if r.returncode != 0 or not ram.exists():
        sys.exit(r.stdout[-2000:] + r.stderr[-2000:])
    if "Patched romset found" not in r.stdout + r.stderr:
        print("warning: the reference's log does not say it took the patched set", file=sys.stderr)
    return ram.read_bytes()


MAME_LUA = """
local frames, target, path = 0, %d, [[%s]]
local function done()
  frames = frames + 1
  if frames == target then
    local mem = manager.machine.devices[":maincpu"].spaces["program"]
    local f = io.open(path, "wb")
    for a = 0x100000, 0x1000FF do f:write(string.char(mem:read_u8(a))) end
    f:close()
    manager.machine:exit()
  end
end
if emu.add_machine_frame_notifier then _G.rc_sub = emu.add_machine_frame_notifier(done) else emu.register_frame_done(done) end
"""


def run_mame(game, frames, work, mame):
    roms = work / "mame-roms"
    roms.mkdir(exist_ok=True)
    bios = Path(mame).parent / "roms" / "neogeo.zip"
    shutil.copyfile(bios if bios.exists() else SYSTEM / "fbneo" / "neogeo.zip", roms / "neogeo.zip")
    shutil.copyfile(game, roms / "cyberlip.zip")
    ram = work / "mame.bin"
    if ram.exists():
        ram.unlink()
    lua = work / "dump.lua"
    lua.write_text(MAME_LUA % (frames, ram))
    cmd = [str(mame), "cyberlip", "-rompath", str(roms), "-autoboot_script", str(lua), "-nothrottle", "-video", "none",
           "-sound", "none", "-skip_gameinfo", "-nomouse", "-window", "-cfg_directory", str(work / "mame-cfg"),
           "-nvram_directory", str(work / "mame-nvram")]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=1800, cwd=str(Path(mame).parent))
    if not ram.exists():
        sys.exit(f"MAME wrote no RAM: {r.stdout[-1500:]} {r.stderr[-1500:]}")
    return ram.read_bytes()


def words(ram, swapped):
    """The first 128 words of work RAM, big-endian as the 68000 sees them."""
    b = ram[:256]
    if swapped:
        b = bytes(b[i ^ 1] for i in range(len(b)))
    return [struct.unpack_from(">H", b, i)[0] for i in range(0, 256, 2)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("source")
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--work", default=str(REPO / "target" / "neogeo-probe"))
    ap.add_argument("--mame", help="mame.exe: add MAME as a third column")
    ap.add_argument("--aes", action="store_true", help="the console: ours as snk-neo-geo, the reference with the Universe BIOS in AES mode")
    args = ap.parse_args()
    work = Path(args.work)
    work.mkdir(parents=True, exist_ok=True)
    code, syms = assemble(HERE / args.source, work)
    game = patched_set(code, syms, work)
    ours = words(run_ours(game, args.frames, work, args.aes), False)
    ref_raw = run_reference(game, args.frames, work, args.aes)
    # the core's RAM is little-endian words: the done mark $AAAA reads the same either way, so pick by the counters
    ref = words(ref_raw, True)
    if ref[1] > 0x1000 and words(ref_raw, False)[1] < 0x1000:
        ref = words(ref_raw, False)
    mame = words(run_mame(game, args.frames, work, args.mame), False) if args.mame else None
    print(f"{'off':>5} {'ours':>6} {'ref':>6}" + (f" {'mame':>6}" if mame else ""))
    for i, (a, b) in enumerate(zip(ours, ref)):
        c = mame[i] if mame else None
        if a or b or c:
            mark = "" if a == b and (c is None or c == b) else "  <>"
            print(f"${2 * i:03X}  {a:04X}   {b:04X}" + (f"   {c:04X}" if mame else "") + mark)


main()
