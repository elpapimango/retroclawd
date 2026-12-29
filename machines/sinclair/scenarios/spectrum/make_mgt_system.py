#!/usr/bin/env python3
"""A +D / DISCiPLE disk (.mgt, 800K) with a stand-in system file, to check that the interface's own ROM reads a disk with RUN.

    make_mgt_system.py OUT.mgt NAME      (NAME is "+SYS" for the +D, "SYSTEM" for the DISCiPLE)

The file is NOPs with a different register move in each sector and ends in a red border and a stop, so it can be
found in the interface's RAM. The layout is the one of docs/disk-interface-facts.md (512-byte sectors, ten a track, side
interleaved tracks, 510 data bytes and a track/sector link in each sector of a file, 256-byte directory entries).
"""
import struct
import sys

out, name = sys.argv[1:3]
SECTORS, PER_TRACK = 13, 10
image = bytearray(80 * 2 * PER_TRACK * 512)


def offset(track, sector):
    side, cylinder = track >> 7, track & 127
    return ((cylinder * 2 + side) * PER_TRACK + sector - 1) * 512


data = bytearray(SECTORS * 510 - 9)  # the file's nine-byte header comes first
for s in range(SECTORS):
    data[s * 510 + 17] = 0x40 + s  # LD B,B ... harmless register moves
data[-8:] = bytes([0x3E, 0x02, 0xD3, 0xFE, 0xF3, 0x18, 0xFE, 0x00])  # LD A,2 / OUT (0xFE),A / DI / JR $
size = len(data)
header = struct.pack("<BHHHH", 3, size, 0x2000, 0, 0)
body = header + data
place = [(4 + i // PER_TRACK, 1 + i % PER_TRACK) for i in range(SECTORS)]
for i, at in enumerate(place):
    link = place[i + 1] if i + 1 < SECTORS else (0, 0)
    image[offset(*at) : offset(*at) + 512] = body[i * 510 : i * 510 + 510] + bytes(link)
entry = bytearray(256)
entry[0] = 4
entry[1:11] = name.ljust(10).encode()
entry[11:13] = struct.pack(">H", SECTORS)
entry[13:15] = bytes(place[0])
for i in range(SECTORS):
    entry[15 + i // 8] |= 1 << (i % 8)
entry[211:220] = header
image[:256] = entry
open(out, "wb").write(image)
