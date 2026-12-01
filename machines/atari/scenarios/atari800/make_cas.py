#!/usr/bin/env python3
"""Wraps a cassette boot program (128-byte records, the standard boot header first: flags, record count, load address, init
address) into a .cas tape image: the FUJI chunk, a 600 baud chunk, one data chunk per record and an end-of-file record.

    make_cas.py BOOT.bin OUT.cas

A record on tape is two $55 speed bytes, a control byte ($FC a full record, $FE end of file), 128 data bytes and a checksum (the
bytes added with the carry folded back in); a .cas data chunk carries one record with the gap before it in milliseconds. This is
the layout atari-media reads and the one the firmware test writes (machines/atari/crates/machines/atari-8bit/tests/firmware.rs);
the Atari800 libretro core boots the result as well (S3-cas). The leader before the first record is 20 s, long enough to outlast
the OS's start-up. Standard library only."""
import sys

LEADER_MS = 20000
GAP_MS = 250


def record(control, data):
    assert len(data) == 128
    body = bytes([0x55, 0x55, control]) + data
    total = 0
    for byte in body:
        total += byte
        total = (total & 0xFF) + (total >> 8)
    return body + bytes([total])


def chunk(name, aux, payload):
    return name + len(payload).to_bytes(2, "little") + aux.to_bytes(2, "little") + payload


def cas(program):
    if len(program) % 128:
        program += bytes(128 - len(program) % 128)
    out = chunk(b"FUJI", 0, b"") + chunk(b"baud", 600, b"")
    for at in range(0, len(program), 128):
        out += chunk(b"data", LEADER_MS if at == 0 else GAP_MS, record(0xFC, program[at:at + 128]))
    return out + chunk(b"data", GAP_MS, record(0xFE, bytes(128)))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], "rb") as f:
        image = cas(f.read())
    with open(sys.argv[2], "wb") as f:
        f.write(image)
    print(sys.argv[2], len(image), "bytes")
