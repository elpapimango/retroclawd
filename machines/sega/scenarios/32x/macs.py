#!/usr/bin/env python3
"""The cases of mac_sh2.s: MACH, MACL, operand, operand, 0 for MAC.W or 1 for MAC.L; prints macs.inc."""
CASES = [
    (0, 0, 2, 3, 0), (0, 5, -2, 3, 0), (-1, 0xFFFFFFFB, 2, 3, 0), (0, 0x7FFFFFF0, 0x100, 0x100, 0), (0, 0x80000010, -0x100, 0x100, 0),
    (-1, 0x80000010, -0x100, 0x100, 0), (5, 0x10, 2, 3, 0), (5, 0x7FFFFFF0, 0x100, 0x100, 0), (0, 0x10, -0x100, 0x100, 0),
    (0x12340000, 0x7FFFFFF0, 0x100, 0x100, 0), (-1, 0x10, -0x100, 0x100, 0),
    (0, 0, 2, 3, 1), (0, 5, -2, 3, 1), (-1, 0xFFFFFFFB, 2, 3, 1), (-1, 0xFFFFFFFB, 2, 1, 1), (0x7FFF, 0xFFFFFFFF, 1, 1, 1),
    (0x7FFF, 0xFFFFFFF0, 0x7FFFFFFF, 0x7FFFFFFF, 1), (0xFFFF8000, 0, -1, 1, 1), (0xFFFF8000, 0, 0x7FFFFFFF, -0x7FFFFFFF, 1),
    (0, 0, 0x7FFFFFFF, 0x7FFFFFFF, 1), (0, 0, 0x7FFFFFFF, -0x7FFFFFFF, 1), (0x8000, 0, 1, 1, 1), (0x1234, 0, 0, 0, 1),
    (0xFFFF, 0xFFFFFFFB, 2, 1, 1), (0x12348000, 0, 0, 0, 1),
]
for c in CASES + [(0, 0, 0, 0, -1)]:
    print("        .long " + ",".join(f"${v & 0xFFFFFFFF:08X}" for v in c))
