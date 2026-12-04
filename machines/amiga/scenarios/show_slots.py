#!/usr/bin/env python3
"""Prints the result slots of a generated probe (probes/NAME.s.slots) from the PUAE and rc-m68k dumps side by side:
show_slots.py p22_mmu040 [--frame-log]"""
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent.parent.parent / "target" / "amiga"
name = sys.argv[1]
puae = (OUT / f"{name}.puae.ram").read_bytes()
ours = (OUT / f"{name}.ours.ram").read_bytes()
long = lambda b, a: struct.unpack(">I", b[a:a + 4])[0]
for line in (HERE / "probes" / f"{name}.s.slots").read_text().splitlines():
    addr, what = line.split(" ", 1)
    addr = int(addr, 16)
    p, o = long(puae, addr), long(ours, addr)
    print(f"{addr:#07x} {what:52} PUAE {p:08x}  ours {o:08x}  {'' if p == o else '<<<'}")
if "--frame-log" in sys.argv:
    for n in range(8):
        a = 0x43000 + 64 * n
        pw, ow = puae[a:a + 60], ours[a:a + 60]
        if pw == bytes(60) and ow == bytes(60):
            continue
        print(f"fault {n}:")
        for off in range(0, 60, 4):
            p, o = long(puae, a + off), long(ours, a + off)
            print(f"   +{off:02x} PUAE {p:08x} ours {o:08x} {'' if p == o else '<<<'}")
