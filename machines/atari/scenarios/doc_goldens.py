#!/usr/bin/env python3
"""Goldens for the timing probes where Hatari 2.6.1 is not the measure, built from the documents instead.

    doc_goldens.py [--goldens DIR]      (default: the RC_GOLDENS variable, else ../goldens beside the repository)

Each golden is written under DIR next to Hatari's own dump and its SHA-256 printed, for the manifest's `golden_sha256`.
Nothing here is committed but this script.

- P21 (`timing/p21_mfp_serial_tx.s`, `atari-st/timing/p21-doc.bin`): Hatari 2.6.1 sends a byte at once with no RS-232 device
  attached, so it has no byte time to compare. The golden is the MC68901 data sheet's: a byte of 8N1 is 10 bits of
  16 x the transmitter clock, timer D's output toggling at 2 457 600 / (prescale 4 x data) Hz (data 2: 9600 baud, data 16:
  1200), on a PAL ST whose CPU clock is the 32 084 988 Hz crystal / 4. The probe's loop is 40 clocks (addq.l 8, btst #7,d(An)
  of the MFP 16 + 4 for the MFP's access (fact P18), beq.s taken 10, the bus aligned to 4) and each byte costs 46 more outside
  it (move.l d5,(a2)+ 12, move.b #,d(An) to the MFP 16 + 4, dbra 10, moveq 4). The first byte of each rate finds the
  transmitter idle and the buffer empties at once: 1.
- P22 (`timing/p22_acsi_timing.s`, `atari-st/timing/p22-doc.bin`): Hatari's dump with the DMA address counter after each
  command set to where the ACSI application notes (1985) and the ST spec's DMA chapter put it: moved on by the bytes moved,
  512 a block, from $020000 (TEST UNIT READY, READ 1, 8 and 32 blocks). Hatari 2.6.1 leaves it at $020000.
- P30 (`timing/gen_p30.py`, `atari-ste/timing/p30-doc.bin`): Hatari's dump with the Microwire data register reads of each
  experiment recomputed from its first read at one bit per 8 clocks: the STE Developer Information Addendum (1991) and the
  STE specification say a 16-bit transfer takes about 16 microseconds. The read loop is move.w abs.l,(An)+ 20 + PAD nops x 4
  + dbra 10, the bus aligned to 4: 32 + 4 x PAD clocks, so 4 + PAD / 2 bits a read. Hatari shifts 4, 3, 3, 3 bits a read in
  the tightest loop.
- P32 (`timing/gen_p32.py`, `atari-megast/timing/p32-doc.bin`): Hatari's dump with bank 1 and the mode register read back as
  the RP5C15 data sheet has them (Ricoh EK-086-9908, the address mapping and the MODE register): bank 1 is the clock output
  select (3 bits), ADJ (reads 0), the minute, hour, weekday and day alarms (4, 3, 4, 2, 3, 4, 2 bits), nothing at 9 and 12,
  the 12/24 select (1 bit) and the leap year counter (2 bits, a write sets what it reads), each read with the upper nibble
  $F as Hatari shows for registers 2 and 3; the mode register keeps D3, D2 and D0 and reads D1 as 0. Bank 0's time
  registers are left as Hatari's: Hatari follows the host's clock there and the sheet does not say what a write of an
  invalid digit ($0F) does, so the manifest does not compare those 39 bytes.
"""
import argparse
import hashlib
import os
import struct
from pathlib import Path

CPU_HZ = 32_084_988 / 4
MFP_HZ = 2_457_600
LOOP = 40
OVERHEAD = 46


def p21():
    out = bytearray(struct.pack(">I", 0x50323100))
    for data in (2, 16):
        byte_clocks = 10 * 16 * 2 * 4 * data / MFP_HZ * CPU_HZ
        loops = round((byte_clocks - OVERHEAD) / LOOP)
        out += struct.pack(">I", 1)
        out += struct.pack(">I", loops) * 7
    return bytes(out)


def p22(hatari: bytes):
    out = bytearray(hatari)
    for i, blocks in enumerate((0, 1, 8, 32)):
        struct.pack_into(">I", out, 4 + 8 * i + 4, 0x020000 + 512 * blocks)
    return bytes(out)


def p30(hatari: bytes):
    out = bytearray(hatari)
    pads = [0, 4, 12] * 2
    for e, pad in enumerate(pads):
        base = 4 + 56 * e
        first = struct.unpack_from(">H", out, base)[0]
        step = (32 + 4 * pad) // 8
        for k in range(20):
            struct.pack_into(">H", out, base + 2 * k, (first << (k * step)) & 0xFFFF)
    return bytes(out)


P32_BANK1_BITS = [3, 0, 4, 3, 4, 2, 3, 4, 2, 0, 1, 2, 0]  # registers 0-12 of bank 1; ADJ (1) and 9, 12 read 0


def p32(hatari: bytes):
    out = bytearray(hatari)
    writes = (0x0F, 0x00, 0x05)
    base = 4 + 48  # bank 1
    for r, bits in enumerate(P32_BANK1_BITS):
        for k, v in enumerate(writes):
            out[base + 3 * r + k] = 0xF0 | (v & ((1 << bits) - 1))
    mode = 4 + 96
    for v in range(16):
        out[mode + v] = 0xF0 | (v & 0x0D)
    return bytes(out)


def main():
    ap = argparse.ArgumentParser()
    default = os.environ.get("RC_GOLDENS") or str(Path(__file__).resolve().parents[4] / "goldens")
    ap.add_argument("--goldens", default=default)
    a = ap.parse_args()
    d = Path(a.goldens) / "atari-st" / "timing"
    made = {
        "p21-doc.bin": p21(),
        "p22-doc.bin": p22((d / "p22.bin").read_bytes()),
    }
    ste = Path(a.goldens) / "atari-ste" / "timing"
    mega = Path(a.goldens) / "atari-megast" / "timing"
    for folder, name, data in [(d, n, v) for n, v in made.items()] + [
        (ste, "p30-doc.bin", p30((ste / "p30.bin").read_bytes())),
        (mega, "p32-doc.bin", p32((mega / "p32.bin").read_bytes())),
    ]:
        (folder / name).write_bytes(data)
        print(f"{folder.parent.name}/timing/{name:12} {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
