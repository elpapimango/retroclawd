#!/usr/bin/env python3
"""The addresses of open_sh2.s, which the manual gives to nothing: address, 0 ends. Every address gives four longs."""
ADDRESSES = [0x4040, 0x4080, 0x40FC, 0x410C, 0x412C, 0x41FC, 0x4400, 0x8000, 0x10000, 0x100000, 0x1FFFFFC, 0x2400000, 0x2800000, 0x3FFFFFC, 0x4040000, 0x4060000, 0x4100000, 0x5000000,
             0x6040000, 0x6080010, 0x7000000, 0x7FFF010, 0x8000000, 0xA000000, 0x10000000, 0x1FFFFFF0]
for a in ADDRESSES:
    for what in ("read", "read again after a write of 5A5A1234", "read of the first copy", "read through the cache"):
        print(f";#{a:08X} {what}")
for what in ("FEN set in the picture, of 65536 reads", "FEN set in the vertical blank, of 2048 reads", "changes of FEN in the picture reads",
             "watchdog status after its flag was cleared unread", "watchdog status after a read and a clear"):
    print(f";#{what}")
for a in (0xA1510E, 0xA15140, 0xA15170, 0xA1518C, 0xA151A0, 0xA151FC):
    print(f";#68000 {a:06X} read, read after a write")
print("        .long " + ",".join(f"${a:08X}" for a in ADDRESSES + [0]))
