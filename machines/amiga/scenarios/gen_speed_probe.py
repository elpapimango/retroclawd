#!/usr/bin/env python3
"""A 68EC020 speed probe for the A1200: timed `body; dbf` loops in chip and fast RAM, with the instruction cache off and on.

    gen_speed_probe.py OUT.s OUT.json [--dma off|lores8|hires4]

Each case starts at raster line $40 and runs N iterations timed by CIA-A timer A and leaves the E clocks taken as a word at $40004 + 2k; $600DF00D at $40000 when all are done. OUT.json
holds N and the cases in order. Clocks of the 68EC020 per iteration are value * 20 / N. `speed_check.py` runs it here and in the reference."""
import argparse
import json

N = 2000
# name, the loop body (before the dbf); {k} is the case number
BODIES = [
    ("empty", []),
    ("add.l x8", ["add.l   d1,d2"] * 8),
    ("move.w read", ["move.w  (a0),d1"]),
    ("move.l read", ["move.l  (a0),d1"]),
    ("move.l write", ["move.l  d1,(a0)"]),
    ("move.l read x4", ["move.l  (a0),d1"] * 4),
    ("mulu.w", ["mulu.w  d1,d2"]),
    ("divu.w", ["divu.w  d1,d2"]),
    ("lsl.l #8", ["lsl.l   #8,d1"]),
    ("bra.s", ["dc.w    $6002,$4e71"]),  # bra.s over a nop
    ("tst + bne not taken", ["tst.l   d3", "bne.s   x{k}"]),
    ("movem.l 6 regs", ["movem.l d2-d7,(a0)"]),
    ("bfextu", ["dc.w    $e9d0,$1008"]),  # bfextu (a0){{0:8}},d1
    ("read + add.l", ["move.l  (a0),d1", "add.l   d1,d2"]),
    ("muls.l", ["dc.w    $4c01,$2800"]),  # muls.l d1,d2
    ("divs.l", ["dc.w    $4c41,$2802"]),  # divs.l d1,d2
    ("lsl.l d1", ["dc.w    $e3aa"]),  # lsl.l d1,d2
    ("cia read", ["tst.b   $bfe001"]),
    ("cia read x2", ["tst.b   $bfe001", "tst.b   $bfe001"]),
]
# name, code in fast RAM, data in fast RAM, cache on
PLACES = [
    ("chip/chip off", False, False, False),
    ("chip/chip on", False, False, True),
    ("fast/chip off", True, False, False),
    ("fast/fast off", True, True, False),
    ("fast/fast on", True, True, True),
    # data read from the ROM (writes to it go nowhere)
    ("fast/rom on", True, None, True),
]
# BPLCON0, DDFSTRT, DDFSTOP
DMA = {"off": None, "lores8": (0x0210, 0x38, 0xD0), "hires4": (0xC200, 0x3C, 0xD4)}


def program(dma):
    out = ["    .org $30000", "    move.w  #$7fff,$dff09a", "    move.w  #$7fff,$dff096", "    move.l  #sup,$80", "    trap    #0", "sup:",
           "    move.w  #$2700,sr", "    lea     $38000,a7", "    move.b  #$7f,$bfed01", "    lea     $40004,a3"]
    if DMA[dma]:
        con0, start, stop = DMA[dma]
        out += [f"    move.w  #${con0:04x},$dff100", "    move.w  #0,$dff102", "    move.w  #0,$dff104", "    move.w  #0,$dff1fc",
                f"    move.w  #${start:04x},$dff092", f"    move.w  #${stop:04x},$dff094", "    move.w  #$2c81,$dff08e", "    move.w  #$2cc1,$dff090",
                "    move.w  #0,$dff108", "    move.w  #0,$dff10a"]
        out += [f"    move.l  #$60000,$dff{0xE0 + 4 * p:03x}" for p in range(8)]
        out += ["    move.w  #$8300,$dff096"]
    k = 0
    for _, code_fast, data_fast, cache in PLACES:
        for _, body in BODIES:
            cacr = 9 if cache else 8
            out += [f"    moveq   #{cacr},d0", "    dc.w    $4e7b,$0002", f"    lea     {'$f80100' if data_fast is None else '$210000' if data_fast else '$50000'},a0"]
            if code_fast:
                out += [f"    lea     r{k},a1", "    lea     $200000,a2", f"    move.w  #((e{k}-r{k})/2)-1,d7", f"c{k}:", "    move.w  (a1)+,(a2)+",
                        f"    dbf     d7,c{k}", f"    moveq   #{cacr},d0", "    dc.w    $4e7b,$0002", "    jsr     $200000"]
            else:
                out += [f"    jsr     r{k}"]
            out += [f"    bra.w   n{k}", f"r{k}:", "    moveq   #3,d1", "    move.l  #100000,d2", "    moveq   #0,d3", f"    move.w  #{N - 1},d0",
                    "    move.b  #$00,$bfee01", "    move.b  #$ff,$bfe401", "    move.b  #$ff,$bfe501",
                    # every case starts at line $40, inside the display window, so the DMA cases see DMA
                    f"s{k}:", "    move.l  $dff004,d4", "    and.l   #$1ff00,d4", "    cmp.l   #$04000,d4", f"    bne.s   s{k}",
                    "    move.b  #$19,$bfee01", f"l{k}:"]
            out += ["    " + i.format(k=k) for i in body]
            out += [f"    dbf     d0,l{k}", f"x{k}:", "    move.b  #$08,$bfee01", "    moveq   #0,d1", "    move.b  $bfe501,d1", "    lsl.w   #8,d1",
                    "    move.b  $bfe401,d1", "    not.w   d1", "    move.w  d1,(a3)+", "    rts", f"e{k}:", f"n{k}:"]
            k += 1
    out += ["    move.l  #$600df00d,$40000", "halt:", "    bra.s   halt"]
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("asm")
    ap.add_argument("json")
    ap.add_argument("--dma", choices=list(DMA), default="off")
    a = ap.parse_args()
    with open(a.asm, "w", encoding="utf-8") as f:
        f.write(program(a.dma))
    with open(a.json, "w", encoding="utf-8") as f:
        json.dump({"n": N, "cases": [[p[0], b[0]] for p in PLACES for b in BODIES]}, f)


if __name__ == "__main__":
    main()
