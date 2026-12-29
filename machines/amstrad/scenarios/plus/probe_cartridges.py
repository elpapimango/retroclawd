#!/usr/bin/env python3
"""Writes the probe cartridges behind docs/plus-comparison.md into DIR; compare them with compare_plus.py --frames 60 --step 20.

    probe_cartridges.py DIR

split<N>.cpr: random picture data and a screen split at line N (0: none), in and at the end of a character row.
romsel.cpr:   for a memory dump (libretro_run.py --ram-at): &4000 = the byte read at &C100 after writing &55 there at power-on (&55 is
              RAM), &4100-&41FF = the cartridge page each upper ROM number shows (page N is filled with N)."""

import pathlib
import random
import sys


def out(port, value):
    return f"01 {value:02x} {port:02x} ED 49 "  # LD BC,port:value / OUT (C),C


def poke(address, value):
    return f"3E {value:02x} 32 {address & 255:02x} {address >> 8:02x} "


def cartridge(code, pages, fill):
    body = b"AMS!"
    for page in range(pages):
        data = bytearray(fill(page))
        if page == 0:
            data[: len(code)] = code
        body += b"cb%02d" % page + len(data).to_bytes(4, "little") + data
    return b"RIFF" + len(body).to_bytes(4, "little") + body


def split(line):
    code = "F3 31 00 B0 " + out(0x7F, 0x82)
    for page, to in ((0x81, 0x40), (0x82, 0xC0)):  # picture data to &4000 and &C000
        code += out(0xDF, page) + f"21 00 C0 11 00 {to:02x} 01 00 40 ED B0 "
    for register, value in enumerate([63, 40, 46, 0x8E, 38, 0, 25, 30, 0, 7, 0, 0, 0x30, 0]):
        code += out(0xBC, register) + out(0xBD, value)
    for value in bytes.fromhex("FF00FF77B351A8D462399C462B158ACDEE"):  # unlock the ASIC
        code += out(0xBC, value)
    code += out(0x7F, 0xB8)  # its registers at &4000
    for address, value in ((0x6400, 0), (0x6401, 0), (0x6402, 0xFF), (0x6403, 0x0F), (0x6420, 0), (0x6421, 0), (0x6800, 0),
                           (0x6801, line), (0x6802, 0x10), (0x6803, 0), (0x6804, 0)):
        code += poke(address, value)
    code += out(0x7F, 0xA0) + "18 FE"
    rng = random.Random(5)
    return cartridge(bytes.fromhex(code), 8, lambda page: rng.randbytes(16384) if page else bytes(16384))


ROM_SELECT = bytes.fromhex(
    "F3 3E 55 32 00 C1 3A 00 C1 32 00 40"  # &55 to &C100 and back, to &4000
    "21 00 41 01 00 DF"  # HL = &4100, BC = &DF00
    "ED 49 3A 00 C1 77 23 0C 20 F6 18 FE"  # OUT (C),C / LD (HL),(&C100) for every C
)


def main():
    folder = pathlib.Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    for line in (0, 99, 102, 103, 104):
        (folder / f"split{line}.cpr").write_bytes(split(line))
    (folder / "romsel.cpr").write_bytes(cartridge(ROM_SELECT, 32, lambda page: bytes([page]) * 16384))


if __name__ == "__main__":
    main()
