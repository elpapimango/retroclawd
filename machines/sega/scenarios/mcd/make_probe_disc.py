#!/usr/bin/env python3
"""Builds a Mega-CD probe disc: a main-CPU program and a sub-CPU program that the BIOS boots like a game.

    make_probe_disc.py DONOR.cue MAIN.bin SUB.bin OUT_DIR [--name NAME]

The system area is what every disc has at its start, read from a donor disc of the owner's (a USA disc for the USA BIOS):

* bytes $000-$1FF: the header (`SEGADISCSYSTEM`, names, the IP and SP offsets and sizes at $30 and $40), copied from the donor
  with the disc name, the IP size and the SP offset and size changed;
* from $200: the IP. It begins with the region's security block, which the BIOS checks (on all ten of the owner's USA discs it
  is the same 0x584 bytes, $200-$783, and the game's own main-CPU code follows at $784); the BIOS runs the IP from $FF0000, so
  MAIN.bin (assembled for $FF0584) goes at $784. Whatever the header's IP size says, the USA BIOS loads the IP only up to $7FF
  (seen here: what follows at $FF0600 is the disc header again), so MAIN.bin may be at most 0x7C bytes: a stub that fetches the
  real program (stub_main.s, run_mcd_probe.py);
* SUB.bin (assembled for $6000 with the sub program's own header: name, the offset of its user header at +$18, and that user
  header's table of init/main/int2 offsets) goes at $1000, where the header says.

The donor's bytes stay on this machine: the disc is written to OUT_DIR (`probe.iso`, 2048-byte sectors, and `probe.cue`),
which must not be committed. Standard library only."""
import argparse
import os
import struct
from pathlib import Path

SECURITY_END = 0x784
IP_SIZE = 0x600
SP_OFFSET = 0x1000
SECTORS = 600


def system_area(cue):
    """The donor's first 8 sectors as 2048-byte user data (MODE1/2048 or MODE1/2352)."""
    text = Path(cue).read_text()
    data = Path(cue).parent / text.split('"')[1]
    raw = open(data, "rb").read(2352 * 8)
    if "MODE1/2352" in text:
        return b"".join(raw[i * 2352 + 16:i * 2352 + 16 + 2048] for i in range(8))
    return raw[:2048 * 8]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("donor")
    ap.add_argument("main")
    ap.add_argument("sub")
    ap.add_argument("out")
    ap.add_argument("--name", default="RCPROBE")
    a = ap.parse_args()
    donor = system_area(a.donor)
    if not donor.startswith(b"SEGADISCSYSTEM"):
        raise SystemExit(f"{a.donor}: no SEGADISCSYSTEM header")
    main_code = Path(a.main).read_bytes()
    sub_code = Path(a.sub).read_bytes()
    if len(main_code) > 0x200 + IP_SIZE - SECURITY_END:
        raise SystemExit(f"{a.main}: {len(main_code)} bytes, at most {0x200 + IP_SIZE - SECURITY_END}")
    disc = bytearray(SECTORS * 2048)
    disc[:SECURITY_END] = donor[:SECURITY_END]
    disc[0x10:0x1B] = a.name.encode().ljust(11)[:11]
    struct.pack_into(">II", disc, 0x30, 0x200, IP_SIZE)
    struct.pack_into(">II", disc, 0x40, SP_OFFSET, len(sub_code))
    disc[SECURITY_END:SECURITY_END + len(main_code)] = main_code
    disc[SP_OFFSET:SP_OFFSET + len(sub_code)] = sub_code
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "probe.iso").write_bytes(disc)
    (out / "probe.cue").write_text('FILE "probe.iso" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n')
    print(out / "probe.cue", f"main {len(main_code)} bytes, sub {len(sub_code)} bytes")


if __name__ == "__main__":
    main()
