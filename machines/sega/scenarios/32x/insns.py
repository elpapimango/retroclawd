#!/usr/bin/env python3
"""The opcodes insn_sh2.s runs: every instruction that stays in line, on r0-r2, with r1 = destination and r2 = source and once
more with r1 as both. Prints insns.inc (opcode, kind)."""


def opcodes():
    out = []

    def add(kind, *ops):
        out.extend((op, kind) for op in ops)

    for m in (2, 1):
        nm = 0x100 | m << 4
        add(0, *(0x2000 | nm | x for x in range(7, 16)))
        add(0, *(0x3000 | nm | x for x in (0, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15)))
        add(0, *(0x6000 | nm | x for x in (3, 7, 8, 9, 10, 11, 12, 13, 14, 15)), 0x0007 | nm)
        add(1, *(0x0000 | nm | x for x in (4, 5, 6, 12, 13, 14, 15)))
        add(1, *(0x1000 | nm | d for d in (0, 1, 5)), *(0x5000 | nm | d for d in (0, 1, 5)))
        add(1, *(0x2000 | nm | x for x in (0, 1, 2, 4, 5, 6)), *(0x6000 | nm | x for x in (0, 1, 2, 4, 5, 6)), 0x400F | nm)
        add(1, *(0x8000 | c << 8 | m << 4 | d for c in (0, 1, 4, 5) for d in (0, 1, 7)))
    add(0, 0x0008, 0x0018, 0x0028, 0x0009, 0x0019, 0x0129, 0x0102, 0x0112, 0x0122, 0x010A, 0x011A, 0x012A)
    add(0, *(0x4100 | x for x in (0x00, 0x20, 0x01, 0x21, 0x04, 0x05, 0x24, 0x25, 0x08, 0x18, 0x28, 0x09, 0x19, 0x29, 0x10, 0x11,
                                  0x15, 0x0A, 0x1A, 0x2A, 0x1E, 0x2E)))
    add(1, *(0x4100 | x for x in (0x02, 0x12, 0x22, 0x03, 0x13, 0x23, 0x06, 0x16, 0x26, 0x17, 0x27, 0x1B)))
    for i in (0, 1, 0x7F, 0x80, 0xFF):
        add(0, 0x7100 | i, 0x8800 | i, 0xE100 | i, *(c << 8 | i for c in (0xC8, 0xC9, 0xCA, 0xCB)))
        add(1, *(c << 8 | i for c in (0xCC, 0xCD, 0xCE, 0xCF)))
    for d in (0, 1, 3):
        add(1, *(0xC000 | c << 8 | d for c in (0, 1, 2, 4, 5, 6)))
    for op in (0x012F, 0x412F):
        add(3, op)
        add(5, op)
    return out


if __name__ == "__main__":
    for op, kind in opcodes():
        print(f"        .word ${op:04X},{kind}")
