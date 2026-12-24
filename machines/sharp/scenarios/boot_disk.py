#!/usr/bin/env python3
"""Makes a bootable X68000 floppy image (.xdf, 77 cylinders, 2 heads, 8 sectors of 1024 bytes) from a flat program assembled for $2000.

    boot_disk.py PROGRAM.bin OUT.xdf

The IPL ROM reads the first sector to $2000 and jumps there when it starts with BRA.S ($60xx); a longer program loads its own rest."""
import sys

SIZE = 77 * 2 * 8 * 1024
program = open(sys.argv[1], "rb").read()
if program[:1] != b"\x60" or len(program) > SIZE:
    sys.exit("the program must start with BRA.S and fit the disk")
open(sys.argv[2], "wb").write(program.ljust(SIZE, b"\0"))
