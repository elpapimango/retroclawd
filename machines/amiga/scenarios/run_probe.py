#!/usr/bin/env python3
"""Assembles a probe (a 68000 program for the boot block), makes its ADF, runs it in the PUAE reference core and, with --ours, in this
project's machine, then compares the chip RAM the two dumped.

    run_probe.py PROBE.s [--frames N] [--ours] [--ks kick34005.A500] [--model A500] [--from OFFSET --len N]

Output goes to target/amiga/<probe>.{bin,adf,puae.ram,ours.ram}. RC_TOOLS names the folder with rcasm (default ../retroclawd-tools/target/release).
A probe's convention: switch the OS off (INTENA and DMACON to $7FFF), write results to chip RAM from $40000, then loop. Standard library only."""
import argparse
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
OUT = REPO / "target" / "amiga"
TOOLS = Path(os.environ.get("RC_TOOLS") or REPO.parent / "retroclawd-tools" / "target" / "release")


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, text=True, **kw)
    if r.returncode != 0:
        raise SystemExit(f"{' '.join(map(str, cmd[:3]))}: {(r.stderr or r.stdout)[-600:]}")
    return r.stdout


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("probe")
    ap.add_argument("--frames", type=int, default=300)
    ap.add_argument("--ours", action="store_true")
    ap.add_argument("--cpu", default="68000", help="the processor rcasm assembles the big probe for (the boot block loader is 68000)")
    ap.add_argument("--asm-cpu", help="the processor name given to rcasm when it differs from --cpu (rcasm has no 68020: write dc.w for the new instructions and run with --cpu 68020 --asm-cpu 68000)")
    ap.add_argument("--ks", default="kick34005.A500")
    ap.add_argument("--model", default="A500")
    ap.add_argument("--opt", action="append", default=[], help="a PUAE core option KEY=VALUE (puae_cpu_model=68040)")
    ap.add_argument("--chip", default="1")
    ap.add_argument("--slow", default="4")
    ap.add_argument("--fast", default="1")
    ap.add_argument("--type", action="append", default=[], metavar="FRAME:TEXT", help="PUAE types TEXT from FRAME")
    ap.add_argument("--lr", action="append", default=[], help="a libretro_run.py argument for PUAE, as given (repeat)")
    ap.add_argument("--input", help="PUAE input script (RetroPad port 1 by frame)")
    ap.add_argument("--keys", help="ours: KEYS env of the probe example, FRAME:RAWCODE:1|0,... (raw Amiga key codes)")
    ap.add_argument("--joy", help="ours: JOY env of the probe example, FRAME:PORT:BITS,... (BITS: u d l r f letters or -)")
    ap.add_argument("--region", choices=["pal", "ntsc"], default="pal")
    ap.add_argument("--audio", action="store_true", help="also record the audio (PUAE: target/amiga/<probe>.puae.wav; ours: <probe>.ours.raw, 16-bit stereo)")
    ap.add_argument("--compare-frame", action="store_true", help="also compare the pictures (PUAE PNG against ours, compare_frame.py)")
    ap.add_argument("--from", dest="start", type=lambda s: int(s, 0), default=0x40000)
    ap.add_argument("--len", type=lambda s: int(s, 0), default=0x100)
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    name = Path(a.probe).stem
    binf, adf = OUT / f"{name}.bin", OUT / f"{name}.adf"
    puae, ours = OUT / f"{name}.puae.ram", OUT / f"{name}.ours.ram"
    png, ppm = OUT / f"{name}.puae.png", OUT / f"{name}.ours.ppm"
    src = Path(a.probe).read_text()
    if ".org $30000" in src:
        # a big probe: the boot block loads it from sector 2 to $30000 with trackdisk's DoIO (A1 = the IORequest, A6 = SysBase at boot)
        payload = OUT / f"{name}.payload.bin"
        run([TOOLS / "rcasm", "--cpu", a.asm_cpu or a.cpu, "-f", "bin", a.probe, "-o", payload, "--force"])
        size = (payload.stat().st_size + 511) // 512 * 512
        loader = OUT / f"{name}.loader.s"
        loader.write_text(
            "    .org $0\n    move.w  #2,28(a1)\n"
            f"    move.l  #{size},36(a1)\n"
            "    move.l  #$30000,40(a1)\n    move.l  #1024,44(a1)\n    jsr     -456(a6)\n    jmp     $30000\n"
        )
        run([TOOLS / "rcasm", "--cpu", "68000", "-f", "bin", loader, "-o", binf, "--force"])
        run([sys.executable, HERE / "make_probe_adf.py", binf, adf, payload])
    else:
        run([TOOLS / "rcasm", "--cpu", "68000", "-f", "bin", a.probe, "-o", binf, "--force"])
        run([sys.executable, HERE / "make_probe_adf.py", binf, adf])
    run([sys.executable, REPO / "rctools" / "scripts" / "capture_amiga_puae.py", a.model, a.ks, "--frames", str(a.frames),
         "--chip", a.chip, "--slow", a.slow, "--fast", a.fast, "--adf", adf, "--out-ram", puae, "--region", a.region]
        + [x for o in a.opt for x in ("--opt", o)] + [x for t in a.type for x in ("--type", t)] + [x for l in a.lr for x in (f"--lr={l}",)] + (["--input", a.input] if a.input else []) + (["--out-frame", str(png)] if a.compare_frame else []) + (["--out-audio", str(OUT / f"{name}.puae.wav")] if a.audio else []))
    p = puae.read_bytes()[a.start:a.start + a.len]
    print(f"PUAE   {a.start:#x}: {p.hex()}")
    if not a.ours:
        return 0
    if a.cpu != "68000":
        # a 68010-68040 probe runs in rc-m68k (retroclawd-core's rc-mmu040 example): a flat program at $30000 in supervisor mode
        core = Path(os.environ.get("RC_CORE") or REPO.parent / "retroclawd-core")
        run(["cargo", "run", "--release", "-q", "-p", "rc-mmu040", "--example", "run_probe", "--", payload, "30000", ours], cwd=core)
        o = ours.read_bytes()[a.start:a.start + a.len]
        print(f"ours   {a.start:#x}: {o.hex()}")
        if o != p:
            diff = [i for i in range(len(p)) if p[i] != o[i]]
            print(f"DIFFERENT at {len(diff)} of {len(p)} bytes, first at {a.start + diff[0]:#x}")
            return 1
        print("same")
        return 0
    key = os.environ.get("RC_KICKSTART")
    if not key:
        raise SystemExit("--ours needs RC_KICKSTART (the Kickstart file)")
    # the probe code is injected after Kickstart has started (Amiga::inject_program); the probe's own boot disk is in DF0 as in the reference
    env = dict(os.environ, KS=key, FRAMES=str(a.frames), ADF=str(adf), RAMOUT=str(ours), FRAMEOUT=str(ppm))
    if ".org $30000" in src:
        env["INJECT"] = str(payload)  # a small boot-block probe is booted from the disk in DF0 instead (the floppy works since Task 3)
    env["REGION"] = a.region
    env["MODEL"] = a.model
    if a.keys:
        env["KEYS"] = a.keys
    if a.joy:
        env["JOY"] = a.joy
    if a.audio:
        env["AUDIOOUT"] = str(OUT / f"{name}.ours.wav")
    run(["cargo", "run", "--release", "-q", "-p", "amiga", "--example", "amiga-probe"], cwd=REPO, env=env)
    o = ours.read_bytes()[a.start:a.start + a.len]
    print(f"ours   {a.start:#x}: {o.hex()}")
    bad = 0
    if o != p:
        diff = [i for i in range(len(p)) if p[i] != o[i]]
        print(f"DIFFERENT at {len(diff)} of {len(p)} bytes, first at {a.start + diff[0]:#x}")
        bad = 1
    else:
        print("same")
    if a.compare_frame:
        # the reference picture as a PPM too, for tests/picture_vs_puae.rs (no image library there)
        from PIL import Image

        Image.open(png).convert("RGB").save(png.with_suffix(".ppm"))
        bad |= subprocess.run([sys.executable, HERE / "compare_frame.py", ppm, png]).returncode
    return bad


if __name__ == "__main__":
    sys.exit(main())
