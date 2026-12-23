#!/usr/bin/env python3
"""A chip bus contention probe for the A500 (68000): timed `body; dbf` loops under bitplane DMA and running blits, and how long line blits stay busy.

    gen_slot_probe.py OUT.s OUT.json --part dma|blit|line

Times are CIA-A timer A counts (one per 10 68000 clocks), written as words at $40004 + 2k; $600DF00D at $40000 when all are done.
OUT.json holds N and the case names in order. `slot_check.py` runs it here and in the reference."""
import argparse
import json

N = 1500
BODIES = [
    ("nop x8", ["nop"] * 8),
    ("move.w read x4", ["move.w  (a0),d1"] * 4),
    ("move.w write x4", ["move.w  d1,(a0)"] * 4),
    ("move.l read", ["move.l  (a0),d1"]),
    ("mulu.w", ["mulu.w  d1,d2"]),
    ("custom read", ["move.w  $dff002,d1"]),
]
# name, code address, data address (None: run in place in chip RAM)
PLACES = [("chip", None, "$50000"), ("slow", "$c10000", "$c20000"), ("fast", "$200000", "$210000")]
# name, BPLCON0 (lores planes or hires), DDFSTRT, DDFSTOP
DMA = [("off", None), ("lores4", (0x4200, 0x38, 0xD0)), ("lores5", (0x5200, 0x38, 0xD0)), ("lores6", (0x6200, 0x38, 0xD0)),
       ("hires4", (0xC200, 0x3C, 0xD4))]
# name, BLTCON0, BLTCON1, BLTPRI
BLITS = [("D", 0x0100, 0, False), ("A>D", 0x09F0, 0, False), ("ABCD", 0x0FCA, 0, False), ("A>D pri", 0x09F0, 0, True),
         ("D pri", 0x0100, 0, True)]
LINES = [16, 64, 256, 1000]


def head():
    return ["    .org $30000", "    move.w  #$7fff,$dff09a", "    move.w  #$7fff,$dff096", "    move.l  #sup,$80", "    trap    #0", "sup:",
            "    move.w  #$2700,sr", "    lea     $38000,a7", "    move.b  #$7f,$bfed01", "    lea     $40004,a3"]


def display(dma):
    if dma is None:
        return ["    move.w  #$0100,$dff096", "    move.w  #$0200,$dff100"]
    con0, start, stop = dma
    out = [f"    move.w  #${con0:04x},$dff100", "    move.w  #0,$dff102", "    move.w  #0,$dff104",
           f"    move.w  #${start:04x},$dff092", f"    move.w  #${stop:04x},$dff094", "    move.w  #$2c81,$dff08e", "    move.w  #$2cc1,$dff090",
           "    move.w  #0,$dff108", "    move.w  #0,$dff10a"]
    out += [f"    move.l  #$60000,$dff{0xE0 + 4 * p:03x}" for p in range(6)]
    return out + ["    move.w  #$8300,$dff096"]


def sync(k):
    # a timer at $ffff, then wait for line $40, inside the display window
    return ["    move.b  #$00,$bfee01", "    move.b  #$ff,$bfe401", "    move.b  #$ff,$bfe501",
            f"s{k}:", "    move.l  $dff004,d4", "    and.l   #$1ff00,d4", "    cmp.l   #$04000,d4", f"    bne.s   s{k}"]


STOP = ["    move.b  #$08,$bfee01", "    moveq   #0,d1", "    move.b  $bfe501,d1", "    lsl.w   #8,d1",
        "    move.b  $bfe401,d1", "    not.w   d1", "    move.w  d1,(a3)+"]


def blit_setup(con0, con1, pri):
    return ["b_wait{k}:", "    btst    #6,$dff002", "    bne.s   b_wait{k}",
            f"    move.w  #${0x8400 if pri else 0x0400:04x},$dff096", "    move.w  #$8240,$dff096",
            f"    move.w  #${con0:04x},$dff040", f"    move.w  #${con1:04x},$dff042", "    move.w  #$ffff,$dff044", "    move.w  #$ffff,$dff046",
            "    move.l  #$68000,$dff048", "    move.l  #$68000,$dff04c", "    move.l  #$68000,$dff050", "    move.l  #$68000,$dff054",
            "    move.w  #0,$dff060", "    move.w  #0,$dff062", "    move.w  #0,$dff064", "    move.w  #0,$dff066"]


def loop_case(k, body, code, data, before=()):
    """One timed loop, run where `code` says; `before` runs just ahead of the timer's start."""
    out = [f"    lea     {data},a0"]
    if code:
        out += [f"    lea     r{k},a1", f"    lea     {code},a2", f"    move.w  #((e{k}-r{k})/2)-1,d7", f"c{k}:", "    move.w  (a1)+,(a2)+",
                f"    dbf     d7,c{k}", f"    jsr     {code}"]
    else:
        out += [f"    jsr     r{k}"]
    out += [f"    bra.w   n{k}", f"r{k}:", "    moveq   #3,d1", "    moveq   #7,d2", f"    move.w  #{N - 1},d0"]
    out += sync(k) + [i.format(k=k) for i in before]
    out += ["    move.b  #$19,$bfee01", f"l{k}:"] + ["    " + i for i in body] + [f"    dbf     d0,l{k}"] + STOP
    return out + ["    rts", f"e{k}:", f"n{k}:"]


def program(part):
    out, names, k = head(), [], 0
    if part == "dma":
        for dma_name, dma in DMA:
            out += display(dma)
            for place, code, data in PLACES:
                for body_name, body in BODIES:
                    out += loop_case(k, body, code, data)
                    names.append(f"{dma_name} | {place} | {body_name}")
                    k += 1
    elif part == "blit":
        out += display(None)
        for blit_name, con0, con1, pri in BLITS:
            for place, code, data in PLACES:
                for body_name, body in BODIES[:5]:
                    # 1024 lines of 64 words: busier than the loop is long
                    before = blit_setup(con0, con1, pri) + ["    move.w  #0,$dff058"]
                    out += loop_case(k, body, code, data, before)
                    names.append(f"blit {blit_name} | {place} | {body_name}")
                    k += 1
    else:
        out += display(None) + ["    move.w  #$8240,$dff096"]
        # line mode: the busy time, polled by code in fast RAM
        for length in LINES:
            for name, con0 in (("AC D", 0x0BCA), ("ACD", 0x0BCA)):
                if name == "ACD":
                    continue
                before = ["    move.w  #$8240,$dff096", f"    move.w  #${con0:04x},$dff040", "    move.w  #$0001,$dff042", "    move.w  #$ffff,$dff044",
                          "    move.w  #$8000,$dff074", "    move.w  #$ffff,$dff072", "    move.l  #$00000,$dff050", "    move.l  #$68000,$dff048",
                          "    move.l  #$68000,$dff054", "    move.w  #40,$dff060", "    move.w  #40,$dff066", "    move.w  #0,$dff062", "    move.w  #0,$dff064"]
                out += [f"    lea     r{k},a1", "    lea     $200000,a2", f"    move.w  #((e{k}-r{k})/2)-1,d7", f"c{k}:", "    move.w  (a1)+,(a2)+",
                        f"    dbf     d7,c{k}", "    jsr     $200000", f"    bra.w   n{k}", f"r{k}:"]
                out += sync(k) + before + ["    move.b  #$19,$bfee01", f"    move.w  #${(length << 6) | 2:04x},$dff058", f"p{k}:", "    btst    #6,$dff002", f"    bne.s   p{k}"]
                out += STOP + ["    rts", f"e{k}:", f"n{k}:"]
                names.append(f"line {length} pixels")
                k += 1
    out += ["    move.l  #$600df00d,$40000", "halt:", "    bra.s   halt"]
    return "\n".join(out) + "\n", names


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("asm")
    ap.add_argument("json")
    ap.add_argument("--part", choices=["dma", "blit", "line"], required=True)
    a = ap.parse_args()
    asm, names = program(a.part)
    with open(a.asm, "w", encoding="utf-8") as f:
        f.write(asm)
    with open(a.json, "w", encoding="utf-8") as f:
        json.dump({"n": 1 if a.part == "line" else N, "cases": names}, f)


if __name__ == "__main__":
    main()
