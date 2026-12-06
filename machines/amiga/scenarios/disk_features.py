#!/usr/bin/env python3
"""Reads the result areas of the disk probes p32 (reads) and p34 (timing) from a chip RAM dump and prints the numbers the facts F1-F9 are made of.

    disk_features.py p32|p34 RAMDUMP"""
import re
import struct
import sys

TICK_CC = 5  # one CIA E clock tick is five colour clocks


class Reader:
    def __init__(self, d, o=4):
        self.d, self.o = d, o

    def w(self):
        v = struct.unpack(">H", self.d[self.o:self.o + 2])[0]
        self.o += 2
        return v

    def stamp(self):
        tb, ta = self.w(), self.w()
        return (0xFFFF - tb) * 65536 + (0xFFFF - ta)


def p34(ram):
    r = Reader(ram[0x40000:0x40200])
    out = {"magic": ram[0x40000:0x40004].hex()}
    out["pra_selected_motor_off"] = r.w()
    s0 = r.stamp()
    out["pra_motor_on"] = r.w()
    s1 = r.stamp()
    out["pra_ready"] = r.w()
    out["spinup_cc"] = (s1 - s0) * TICK_CC
    ix = [r.stamp() for _ in range(8)]
    out["index_periods_cc"] = [(ix[i + 1] - ix[i]) * TICK_CC for i in range(7)]
    out["pra_chng"] = [r.w() for _ in range(4)]
    out["pra_off"] = [r.w() for _ in range(2)]
    return out


def p32(ram):
    r = Reader(ram[0x40000:0x40400])
    out = {"magic": ram[0x40000:0x40004].hex(), "tests": []}
    for _ in range(6):
        ln = r.w(); a = r.stamp(); b = r.stamp(); ir = r.w(); by = r.w(); to = r.w()
        out["tests"].append({"len": ln & 0x7FFF, "cc": (b - a) * TICK_CC, "intreqr": ir, "dskbytr": by, "timeout": to})
    ln = r.w(); to = r.w(); ir = r.w()
    out["single_write"] = {"timeout": to, "intreqr": ir, "buffer_unchanged": ram[0x69000:0x69010] == b"\x55" * 16}
    ln = r.w(); a = r.stamp(); b = r.stamp(); ir = r.w(); by = r.w(); to = r.w()
    out["len0"] = {"cc": (b - a) * TICK_CC, "intreqr": ir, "timeout": to}
    out["burst1"] = [r.w() for _ in range(49)]
    out["burst2"] = [r.w() for _ in range(65)]
    ln = r.w(); a = r.stamp(); b = r.stamp(); ir = r.w(); by = r.w(); to = r.w()
    out["from_index"] = {"cc": (b - a) * TICK_CC, "timeout": to}
    w = struct.unpack(">768H", ram[0x6C000:0x6C000 + 1536])
    bits = "".join(f"{x:016b}" for x in w)
    idx = [m.start() for m in re.finditer("(?=0100010010001001)", bits)]
    out["first_sync_bit_from_index_dma"] = idx[0] if idx else None
    # the sync pairs in the one-revolution-and-more capture of test 1
    cap = ram[0x60000:0x64000]
    bits = "".join(f"{x:08b}" for x in cap)
    idx = [m.start() for m in re.finditer("(?=0100010010001001)", bits)]
    pairs = [i for i in idx if i + 16 in idx]
    out["sector_pitch_bits"] = sorted({pairs[i + 1] - pairs[i] for i in range(len(pairs) - 1)})[:4]
    return out


if __name__ == "__main__":
    kind, path = sys.argv[1], sys.argv[2]
    ram = open(path, "rb").read()
    res = {"p32": p32, "p34": p34}[kind](ram)
    for k, v in res.items():
        print(f"{k}: {v}")
