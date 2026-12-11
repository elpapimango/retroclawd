#!/usr/bin/env python3
"""Runs a Mega-CD probe (NAME_main.s and NAME_sub.s in this folder) here and in the reference cores, and prints the result
words the main CPU leaves at $FFF000 side by side.

    run_mcd_probe.py NAME [--frames 900] [--words 32] [--work DIR] [--donor DONOR.cue] [--cores gpgx,picodrive]

The two halves are assembled with rcasm (68000). The disc's IP holds only stub_main.s (the BIOS loads 0x600 bytes of IP,
0x7C after the security block); the probe's main program, assembled for $FF1000, rides at $7000 behind the sub program,
whose init copies it to word RAM for the stub to fetch. Both are put on a disc by make_probe_disc.py (the security block and header from a
USA donor disc of the owner's) and booted by the USA BIOS: here with `rcdd sega-cd --firmware auto`, in Genesis Plus GX and
PicoDrive (libretro, black boxes) with `bios_CD_U.bin` from software/oracles/system_cd. A core's work RAM comes back as
16-bit words in the host's byte order; the 'MCDP' mark at $FFF000 tells which. Nothing made here is committed: the disc and
the dumps stay under --work
(each emulator's result bytes as NAME.result.bin there).

Paths: RCASM, RC_ORACLE_CORES, RETROCLAWD_BIN (default target/release/rcdd)."""
import argparse
import os
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SEGA = HERE.parent.parent
REPO = SEGA.parent.parent
RCASM = Path(os.environ.get("RCASM", REPO.parent / "retroclawd-tools" / "target" / "release" / "rcasm.exe"))
CORES = Path(os.environ.get("RC_ORACLE_CORES", r"C:\Users\matti\Workspace\Emulators\RetroArch-Win64\cores"))
RUNNER = REPO / "rctools" / "scripts" / "libretro_run.py"
SYSTEM = SEGA / "software" / "oracles" / "system_cd"
DONOR = SEGA / "software" / "discs" / "Eternal Champions - Challenge from the Dark Side (USA)" / \
    "Eternal Champions - Challenge from the Dark Side (USA).cue"
RCDD = Path(os.environ.get("RETROCLAWD_BIN", REPO / "target" / "release" / "rcdd.exe"))
CORE_FILES = {"gpgx": "genesis_plus_gx_libretro.dll", "picodrive": "picodrive_libretro.dll"}
BASE = 0xFFF000
SUB_ROOM = 0x1000  # the sub program at $6000; the main program follows at $7000
MARK = b"MCDP"


def assemble(src, out):
    r = subprocess.run([str(RCASM), "--force", "--cpu", "68000", "-f", "bin", str(src), "-o", str(out)],
                       capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"rcasm {src.name}: {r.stdout}{r.stderr}")


def run_ours(cue, frames, nbytes, audio=None):
    extra = ["--dump-audio", str(audio)] if audio else []
    r = subprocess.run([str(RCDD), "sega-cd", "--headless", "--firmware", "auto", "--disc", str(cue), "--frames", str(frames),
                        "--dump-memory", f"0x{BASE:X}:{nbytes}"] + extra, capture_output=True, text=True, cwd=REPO)
    data = bytearray()
    for line in r.stdout.splitlines():
        line = line.strip()
        if line.startswith("0x") and ":" in line:
            data += bytes(int(x, 16) for x in line.split(":", 1)[1].split())
    if not data:
        sys.exit(f"rcdd gave no memory: {r.stdout[-800:]}{r.stderr[-800:]}")
    return bytes(data)


def run_core(name, cue, frames, nbytes, work, audio=None):
    ram = work / f"{name}.bin"
    if ram.exists():
        ram.unlink()
    extra = ["--out-audio", str(audio)] if audio else []
    r = subprocess.run([sys.executable, "-I", str(RUNNER), str(CORES / CORE_FILES[name]), str(cue), "--frames", str(frames),
                        "--system-dir", str(SYSTEM), "--out-ram", str(ram)] + extra, capture_output=True, text=True, timeout=1800)
    if not ram.exists():
        print(f"{name}: no RAM ({r.stderr[-300:].strip()})", file=sys.stderr)
        return None
    raw = ram.read_bytes()
    off = BASE & 0xFFFF
    block = raw[off:off + nbytes]
    if block[:4] == MARK:
        return block
    swapped = bytes(block[i ^ 1] for i in range(len(block)))
    if swapped[:4] == MARK:
        return swapped
    print(f"{name}: no 'MCDP' mark at $FFF000 (did the probe run?)", file=sys.stderr)
    return swapped


def steps(wav):
    """The large steps of the left channel's level: 20 ms block means, each change bigger than a third of the largest,
    as (seconds, change)."""
    import wave
    w = wave.open(str(wav))
    rate, ch, n = w.getframerate(), w.getnchannels(), w.getnframes()
    data = struct.unpack(f"<{n * ch}h", w.readframes(n))
    left = data[::ch]
    block = rate // 50
    means = [sum(left[i:i + block]) / block for i in range(0, len(left) - block, block)]
    diffs = [(i, means[i] - means[i - 1]) for i in range(1, len(means))]
    if not diffs:
        return []
    big = max(abs(d) for _, d in diffs)
    return [(i / 50, d) for i, d in diffs if big and abs(d) > big / 3]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("name")
    ap.add_argument("--frames", type=int, default=900)
    ap.add_argument("--words", type=int, default=32)
    ap.add_argument("--work", default=str(REPO / "target" / "mcd-probe"))
    ap.add_argument("--donor", default=str(DONOR))
    ap.add_argument("--cores", default="gpgx,picodrive")
    ap.add_argument("--audio", action="store_true", help="also record the sound and list the level's large steps")
    ap.add_argument("--diff-only", action="store_true", help="print only the words the emulators disagree on")
    a = ap.parse_args()
    work = Path(a.work) / a.name
    work.mkdir(parents=True, exist_ok=True)
    assemble(HERE / "stub_main.s", work / "stub.bin")
    assemble(HERE / f"{a.name}_main.s", work / "main.bin")
    assemble(HERE / f"{a.name}_sub.s", work / "sub.bin")
    sub, prog = (work / "sub.bin").read_bytes(), (work / "main.bin").read_bytes()
    if len(sub) > SUB_ROOM or len(prog) > 0x1000:
        sys.exit(f"sub program {len(sub)} bytes (at most {SUB_ROOM}), main program {len(prog)} (at most 4096)")
    (work / "sp.bin").write_bytes(sub.ljust(SUB_ROOM, bytes(1)) + prog)
    subprocess.run([sys.executable, "-I", str(HERE / "make_probe_disc.py"), a.donor, str(work / "stub.bin"),
                    str(work / "sp.bin"), str(work)], check=True, capture_output=True)
    cue = work / "probe.cue"
    nbytes = a.words * 2
    wav = (lambda n: work / f"{n}.wav") if a.audio else (lambda n: None)
    columns = [("ours", run_ours(cue, a.frames, nbytes, wav("ours")))]
    for c in [c for c in a.cores.split(",") if c]:
        columns.append((c, run_core(c, cue, a.frames, nbytes, work, wav(c))))
    if a.audio:
        for n, _ in columns:
            if wav(n).exists():
                print(f"{n}: " + ", ".join(f"{t:.2f} s {d:+.0f}" for t, d in steps(wav(n))[:12]))
    for n, d in columns:
        if d is not None:
            (work / f"{n}.result.bin").write_bytes(d)
    print("addr     " + " ".join(f"{n:>9}" for n, _ in columns))
    for i in range(0, nbytes, 2):
        vals = [None if d is None or len(d) < i + 2 else struct.unpack_from(">H", d, i)[0] for _, d in columns]
        if not any(vals):
            continue
        shown = [v for v in vals if v is not None]
        mark = "" if len(set(shown)) <= 1 else "  <>"
        if a.diff_only and not mark:
            continue
        print(f"${BASE + i:06X}  " + " ".join(f"{'-' if v is None else f'{v:04X}':>9}" for v in vals) + mark)


if __name__ == "__main__":
    main()
