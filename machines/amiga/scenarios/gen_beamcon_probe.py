#!/usr/bin/env python3
"""Probe p80: what BEAMCON0, HTOTAL and VTOTAL do to the frame on an ECS Agnus (A500 Plus).

    gen_beamcon_probe.py OUT.s

For each case (BEAMCON0, HTOTAL, VTOTAL) three words at $40004 + 6k: the time of a frame in CIA-A timer A counts (VERTB to VERTB), the
highest line number read from VPOSR/VHPOSR and the highest horizontal position. $600DF00D at $40000 when done."""
import sys

# BEAMCON0 bits: $1000 VARVBEN, $0400 VARHSYEN.., $0080 VARBEAMEN, $0020 PAL
CASES = [(None, 0, 0), (0x0020, 0, 0), (0x0000, 0, 0), (0x00A0, 0xE2, 0x138), (0x00A0, 0xE2, 0x0C8), (0x00A0, 0x71, 0x138),
         (0x0080, 0xE2, 0x138), (0x0020, 0xC0, 0x100)]


def main():
    out = ["    .org $30000", "    move.w  #$7fff,$dff09a", "    move.w  #$7fff,$dff096", "    move.w  #$7fff,$dff09c",
           "    move.b  #$7f,$bfed01", "    lea     $40004,a3"]
    for k, (con, ht, vt) in enumerate([CASES[int(i)] for i in sys.argv[2:]] or CASES):
        if con is not None:
            out += [f"    move.w  #${ht:04x},$dff1c0", f"    move.w  #${vt:04x},$dff1c8", f"    move.w  #${con:04x},$dff1dc"]
        # two frames to settle, then time one
        for n in range(3):
            out += ["    move.w  #$0020,$dff09c", f"w{k}_{n}:", "    btst    #5,$dff01f", f"    beq.s   w{k}_{n}"]
        out += ["    move.b  #$00,$bfee01", "    move.b  #$ff,$bfe401", "    move.b  #$ff,$bfe501", "    move.b  #$11,$bfee01",
                "    move.w  #$0020,$dff09c", "    moveq   #0,d5", "    moveq   #0,d6",
                f"m{k}:", "    move.l  $dff004,d0", "    move.l  d0,d1", "    lsr.l   #8,d1", "    and.w   #$7ff,d1",
                "    cmp.w   d5,d1", f"    bls.s   up{k}", "    move.w  d1,d5", f"up{k}:", "    and.w   #$ff,d0", "    cmp.w   d6,d0", f"    bls.s   across{k}",
                "    move.w  d0,d6", f"across{k}:", "    btst    #5,$dff01f", f"    beq.s   m{k}",
                "    move.b  #$00,$bfee01", "    moveq   #0,d1", "    move.b  $bfe501,d1", "    lsl.w   #8,d1", "    move.b  $bfe401,d1",
                "    not.w   d1", "    move.w  d1,(a3)+", "    move.w  d5,(a3)+", "    move.w  d6,(a3)+"]
    out += ["    move.l  #$600df00d,$40000", "halt:", "    bra.s   halt"]
    open(sys.argv[1], "w", encoding="utf-8").write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
