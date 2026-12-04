#!/usr/bin/env python3
"""Wraps a position-independent 68000 program in the boot block of an 880 KiB ADF, so Kickstart runs it at start-up.

    make_probe_adf.py CODE.bin OUT.adf [PAYLOAD.bin]

The boot block is the first two sectors (1024 bytes): `DOS\0`, a checksum, the root block number (880) and the code from offset 12.
Kickstart checks the checksum (the sum of the 256 longwords with the carry added back must be 0xFFFFFFFF) before it runs the code.
Standard library only."""
import struct
import sys

ADF_SIZE = 901120
BOOT_SIZE = 1024


def checksum_ok(block):
    s = 0
    for (v,) in struct.iter_unpack(">I", block):
        s += v
        if s > 0xFFFFFFFF:
            s = (s & 0xFFFFFFFF) + 1
    return s == 0xFFFFFFFF


def boot_block(code):
    if len(code) > BOOT_SIZE - 12:
        raise ValueError(f"{len(code)} bytes of code do not fit a boot block (limit {BOOT_SIZE - 12})")
    block = bytearray(BOOT_SIZE)
    block[0:4] = b"DOS\0"
    block[8:12] = struct.pack(">I", 880)
    block[12:12 + len(code)] = code
    s = 0
    for (v,) in struct.iter_unpack(">I", bytes(block)):
        s += v
        if s > 0xFFFFFFFF:
            s = (s & 0xFFFFFFFF) + 1
    block[4:8] = struct.pack(">I", (~s) & 0xFFFFFFFF)
    return bytes(block)


def make_adf(code, payload=b""):
    """`payload` goes at disk offset 1024 (sector 2): a boot block too small for the program loads it with trackdisk."""
    adf = bytearray(ADF_SIZE)
    adf[:BOOT_SIZE] = boot_block(code)
    adf[BOOT_SIZE:BOOT_SIZE + len(payload)] = payload
    return bytes(adf)


def main():
    if len(sys.argv) not in (3, 4):
        raise SystemExit(__doc__)
    code = open(sys.argv[1], "rb").read()
    payload = open(sys.argv[3], "rb").read() if len(sys.argv) > 3 else b""
    open(sys.argv[2], "wb").write(make_adf(code, payload))
    return 0


if __name__ == "__main__":
    sys.exit(main())
