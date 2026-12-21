#!/usr/bin/env python3
"""Writes probes/p51_cpu020.s: the 68020-only integer instructions (MULU.L/MULS.L with a 64-bit product, DIVU.L/DIVS.L with a 64-bit
dividend, the eight bit-field instructions in registers and in memory, EXTB.L, scaled index addressing) on random operands, each case's D0-D3, CCR
and the 16 bytes of memory it works on stored at $60000 + 36 * case. The code is raw words (rcasm has no 68020), run in user mode in the
reference and here (`run_probe.py ... --model A1200`). `--check` compares target/amiga/p51_cpu020.{puae,ours}.ram and names the cases that differ.

    gen_cpu020_probe.py [--seed N] [--cases N]
    gen_cpu020_probe.py --check"""
import argparse
import json
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent.parent.parent / "target" / "amiga"
BASE = 0x60000
REC = 84


def w(x):
    return f"    dc.w    ${x & 0xFFFF:04x}"


def li(reg, v):
    # move.l #v,dN
    return [f"    move.l  #${v & 0xFFFFFFFF:08x},d{reg}"]


def gen(cases, seed):
    rnd = random.Random(seed)
    interesting = [0, 1, 2, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF, 0xFFFF, 0x10000, 0x12345678, 0xFFFFFFFE, 0x80000001, 0x7FFF, 0x8000]

    def val():
        return rnd.choice(interesting) if rnd.random() < 0.35 else rnd.getrandbits(32)

    out = []
    meta = []

    def case(desc, setup, code, mem=None):
        n = len(meta)
        meta.append(desc)
        out.append(f"; case {n}: {desc}")
        for r in range(4):
            out.extend(li(r, setup[r]))
        out.append("    lea     $50000,a0")
        m = mem or [rnd.getrandbits(32) for _ in range(16)]
        m = (m + [rnd.getrandbits(32) for _ in range(16)])[:16]
        for i in range(16):
            out.append(f"    move.l  #${m[i]:08x},{4 * i}(a0)")
        # the bytes after the buffer too: a case can read past its end, and power-on RAM differs between the two
        for i in range(16, 20):
            out.append(f"    move.l  #0,{4 * i}(a0)")
        out.append("    lea     $50020,a0")
        out.append(f"    lea     ${BASE + REC * n:x},a2")
        out.extend(code)
        out.append(w(0x42C4))  # move.w ccr,d4 (68010+)
        out.append("    andi.l  #$1f,d4")
        out.append("    movem.l d0-d4,(a2)")
        out.append("    lea     $50000,a0")
        for i in range(0, 16, 1):
            out.append(f"    move.l  {4 * i}(a0),{20 + 4 * i}(a2)")

    for i in range(cases):
        kind = rnd.choice(["mul", "div", "bfreg", "bfmem", "bfmemreg", "extb", "idx", "unal"])
        s = [val() for _ in range(4)]
        if kind == "mul":
            sg = rnd.choice([0, 1])
            big = rnd.choice([0, 1])
            ext = (0 << 12) | (sg << 11) | (big << 10) | (2 if big else 0)  # Dl = d0, Dh = d2
            case(f"{'MULS' if sg else 'MULU'}.L d1,{'d2:d0' if big else 'd0'}", s, [w(0x4C01), w(ext)])
        elif kind == "div":
            sg = rnd.choice([0, 1])
            big = rnd.choice([0, 1])
            if rnd.random() < 0.5:
                s[1] = rnd.choice([1, 2, 3, 7, 0x10, 0xFFFF, 0xFFFFFFFF, 0x80000000, val()])
            # a zero divisor traps, and the probe has no handler: it would stop there
            s[1] = s[1] or 1
            # Dq = d0, Dr = d2 (the remainder register; the same as Dq gives only the quotient)
            dr = 2 if (big or rnd.random() < 0.5) else 0
            ext = (0 << 12) | (sg << 11) | (big << 10) | dr
            case(f"{'DIVS' if sg else 'DIVU'}.L d1,{'d2:d0' if big else ('d2:d0 (32-bit)' if dr == 2 else 'd0')}", s, [w(0x4C41), w(ext)])
        elif kind == "unal":
            off = rnd.randrange(1, 4) + 4 * rnd.randrange(0, 4)
            op = rnd.choice(["rl", "rw", "wl", "ww", "al", "aw", "movem", "clrl", "btst"])
            code = {
                "rl": [f"    move.l  {off}(a0),d0"],
                "rw": [f"    move.w  {off}(a0),d0"],
                "wl": [f"    move.l  d1,{off}(a0)"],
                "ww": [f"    move.w  d1,{off}(a0)"],
                "al": [f"    add.l   d1,{off}(a0)"],
                "aw": [f"    add.w   d1,{off}(a0)"],
                "movem": [f"    movem.l d1-d3,{off}(a0)", f"    movem.l {off + 20}(a0),d0"],
                "clrl": [f"    clr.l   {off}(a0)"],
                "btst": [f"    btst    d1,{off}(a0)"],
            }[op]
            case(f"UNAL {op} off {off}", s, code)
        elif kind == "extb":
            case("EXTB.L d0", s, [w(0x49C0)])
        elif kind == "bfreg":
            op = rnd.choice([0xE8C0, 0xE9C0, 0xEAC0, 0xEBC0, 0xECC0, 0xEDC0, 0xEEC0, 0xEFC0])
            off = rnd.randrange(32)
            wd = rnd.randrange(32)
            dreg = rnd.choice([0, 1, 2])
            ext = (dreg << 12) | (off << 6) | wd
            case(f"BF {op:04X} d3 off {off} w {wd or 32} dn {dreg}", s, [w(op | 3), w(ext)])
        elif kind == "bfmem":
            op = rnd.choice([0xE8C0, 0xE9C0, 0xEAC0, 0xEBC0, 0xECC0, 0xEDC0, 0xEEC0, 0xEFC0])
            off = rnd.randrange(32)
            wd = rnd.randrange(32)
            dreg = rnd.choice([0, 1, 2])
            ext = (dreg << 12) | (off << 6) | wd
            mem = [val() for _ in range(16)]
            case(f"BF {op:04X} (a0) off {off} w {wd or 32} dn {dreg}", s, [w(op | 0x10), w(ext)], mem)
        elif kind == "bfmemreg":
            op = rnd.choice([0xE8C0, 0xE9C0, 0xEAC0, 0xEBC0, 0xECC0, 0xEDC0, 0xEEC0, 0xEFC0])
            # offset in d3 (small positive or negative within the 16 bytes), width in d2 low 5 bits
            s[3] = rnd.choice([rnd.randrange(0, 200), (-rnd.randrange(1, 100)) & 0xFFFFFFFF])
            s[2] = rnd.getrandbits(32)
            dreg = rnd.choice([0, 1])
            ext = (dreg << 12) | (1 << 11) | (3 << 6) | (1 << 5) | 2
            mem = [val() for _ in range(16)]
            # a0 points to the middle of the buffer so negative offsets stay inside
            case(f"BF {op:04X} (a0) off d3={s[3]:#x} w d2={s[2] & 31} dn {dreg}", s, [w(op | 0x10), w(ext)], mem)
        else:
            sc = rnd.choice([0, 1, 2, 3])
            d8 = rnd.randrange(-128, 128)
            # lea (d8,a0,d1.l*scale),a1 then d0 = a1 - a0
            ext = (1 << 12) | (1 << 11) | (sc << 9) | (d8 & 0xFF)
            s[1] = rnd.choice([rnd.randrange(0, 1000), (-rnd.randrange(1, 1000)) & 0xFFFFFFFF])
            code = [w(0x43F0), w(ext), "    move.l  a1,d0", "    sub.l   a0,d0"]
            case(f"LEA ({d8},a0,d1.l*{1 << sc}),a1 d1={s[1]:#x}", s, code)
    return out, meta


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--cases", type=int, default=100)
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    meta_path = OUT / "p51_cpu020.json"
    if a.check:
        meta = json.loads(meta_path.read_text())
        p = (OUT / "p51_cpu020.puae.ram").read_bytes()
        o = (OUT / "p51_cpu020.ours.ram").read_bytes()
        bad = 0
        for n, d in enumerate(meta):
            pa, oa = p[BASE + REC * n : BASE + REC * (n + 1)], o[BASE + REC * n : BASE + REC * (n + 1)]
            if "DIV" in d and (pa[16:20][-1] & 2 or oa[16:20][-1] & 2):
                # overflow: only V and the untouched registers are defined
                pa = pa[:16] + bytes([0, 0, 0, pa[19] & 2]) + pa[20:]
                oa = oa[:16] + bytes([0, 0, 0, oa[19] & 2]) + oa[20:]
            if pa != oa:
                bad += 1
                f = lambda b: " ".join(b[i : i + 4].hex() for i in range(0, 20, 4)) + " | " + " ".join(b[i : i + 4].hex() for i in range(20, REC, 4))
                print(f"case {n}: {d}\n  puae {f(pa)}\n  ours {f(oa)}")
        print(f"{bad} of {len(meta)} cases differ")
        return 1 if bad else 0
    body, meta = gen(a.cases, a.seed)
    head = [
        f"; p51_cpu020.s: generated by gen_cpu020_probe.py --seed {a.seed} --cases {a.cases}",
        "    .org $30000",
        "    .opt autobranch",
        "    move.w  #$7fff,$dff09a",
        "    move.w  #$7fff,$dff096",
    ]
    tail = ["    move.l  #$600df00d,$400fc", "done: bra.s done"]
    (HERE / "probes" / "p51_cpu020.s").write_text("\n".join(head + body + tail) + "\n")
    OUT.mkdir(parents=True, exist_ok=True)
    meta_path.write_text(json.dumps(meta))
    print(f"probes/p51_cpu020.s: {len(meta)} cases")


if __name__ == "__main__":
    sys.exit(main())
