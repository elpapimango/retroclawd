#!/usr/bin/env python3
"""Generates a sprite probe (probes/p28_sprites.s): a static two-plane screen, eight sprites set up by a copper list (pointers reloaded every frame),
then CLXDAT read for a series of CLXCON values. Run it in the reference and in this machine:

    gen_sprite_probe.py [--bplcon2 N] [--attach] [--out FILE]
    run_probe.py probes/p28_sprites.s --frames 600 --len 0x100 --ours --compare-frame

Memory map: code at $30000 (the boot block loads it), results from $40000 (magic, then per CLXCON value two words: CLXDAT after two frames, and an
immediate second read, which shows the read-and-clear), copper list $50000, plane 0 $52000, plane 1 $55000, sprite n data at $58000 + $200 * n.
Every sprite is 16 lines high; sprite n is at HSTART $80 + 5 n, VSTART $50 + 3 n so that neighbours overlap. With --attach, the odd sprites carry the
attach bit in SPRxCTL."""
import argparse
from pathlib import Path

HERE = Path(__file__).resolve().parent
CLXCONS = [0x0000, 0xF000, 0xF0C0, 0xF0C1, 0xF0C2, 0xF0C3, 0xF040, 0xF041, 0xF080, 0xF082, 0x00C0, 0x30C3, 0x0040, 0x0041, 0x0080, 0x0082, 0x00C1, 0x00C2, 0x00C3]


WIDE = 0
SLOT = None
HEIGHT = 16
HBASE = 0x90
HSTEP = 0x48
PAD = None
CHAIN = False
GAP = 12
PAD2 = None
FMODE = 0
SH10 = False


def wide_words(n):
    """AGA sprite widths (fact A10): sprites 0-3 are 16 lines high, WIDE words (2 or 4) wide, every word lit at its first and last pixel; the control
    block is WIDE words (POS, CTL, padding) and a line is the A words then the B words (odd lines carry B = A)."""
    if n > 3:
        return [0] * 256
    hstart = HBASE + HSTEP * n
    vstart = 0x50 + 3 * n
    vstop = vstart + HEIGHT
    ctl = ((vstop & 0xFF) << 8) | ((vstart >> 8) << 2) | ((vstop >> 8) << 1) | (hstart & 1)
    words = [((vstart & 0xFF) << 8) | (hstart >> 1), ctl] + [0] * (2 * WIDE - 2 if PAD is None else PAD)
    if SLOT is not None:
        # one word of every line's 2*WIDE data words is lit (its first pixel): which slot the pixel appears in shows the layout
        for line in range(HEIGHT):
            words += [(0x8000 >> line) if k == SLOT else 0 for k in range(2 * WIDE)]
        if CHAIN:
            # a second control block 12 lines after the first one ends, 4 lines of the next slot's word
            v2 = vstop + GAP
            ctl2 = ((v2 + 4) & 0xFF) << 8 | (((v2 + 4) >> 8) << 1) | (hstart & 1)
            words += [((v2 & 0xFF) << 8) | (hstart >> 1), ctl2] + [0] * (2 * WIDE - 2 if PAD2 is None else PAD2)
            for line in range(4):
                words += [0x8000 if k == (SLOT + 1) % (2 * WIDE) else 0 for k in range(2 * WIDE)]
        return words + [0] * (256 - len(words))
    for line in range(16):
        a = [0x8001] * WIDE
        words += a + (a if line & 1 else [0] * WIDE)
    return words + [0] * (256 - len(words))


def sprite_words(n, attach, only=None, geom=None, edge=False):
    if WIDE:
        return wide_words(n)
    if edge:
        return edge_words(n) if only is None or n == only else [0, 0]
    if geom is not None:
        return geom_words(n, geom)
    if only is not None and n != only:
        return [0, 0]
    hstart = 0x80 + 5 * n
    vstart = 0x50 + 3 * n
    vstop = vstart + 16
    ctl = ((vstop & 0xFF) << 8) | (0x80 if attach and n % 2 else 0) | ((vstart >> 8) << 2) | ((vstop >> 8) << 1) | (hstart & 1)
    # --sh10: the top horizontal bit, which FMODE SSCAN2 turns into the sprite's scan-double enable (fact A12)
    words = [((vstart & 0xFF) << 8) | (hstart >> 1) | (0x80 if SH10 else 0), ctl]
    for line in range(8 if SH10 else 16):  # a doubled sprite of 16 lines has 8 rows
        a = 0xFF00 if n % 2 == 0 else 0x0FF0
        b = 0xFFFF if line & 1 else 0xF0F0
        words += [a, b]
    words += [0, 0]
    return words


def ctl_of(vstart, vstop, hstart, attach=False):
    return ((vstop & 0xFF) << 8) | (0x80 if attach else 0) | ((vstart >> 8) << 2) | ((vstop >> 8) << 1) | (hstart & 1)


def pos_of(vstart, hstart):
    return ((vstart & 0xFF) << 8) | (hstart >> 1)


EDGE2 = False
BORDER = False


def edge_words(n):
    """Vertical edge cases, one per sprite: 0 crosses line 256 (V8 in VSTOP), 1 starts above line 25, 2 has VSTOP before VSTART,
    3 is used twice, 4 is one line, 5 has no height, 6 has an odd HSTART, 7 starts below line 256 (V8 in VSTART)."""
    lines = lambda k, a=0xFFFF, b=0x0000: [x for _ in range(k) for x in (a, b)]
    h = 0x80 + 12 * n
    if BORDER:
        # sprites across the top and bottom of the display window ($2C-$12C): the part in the border, is it drawn?
        v = {0: 0x28, 1: 0x122, 2: 0x1A, 3: 0x130}.get(n)
        if v is None:
            return [0, 0]
        return [pos_of(v, h), ctl_of(v, v + 16, h)] + lines(16) + [0, 0]
    if n == 0:
        return [pos_of(250, h), ctl_of(250, 262, h)] + lines(12) + [0, 0]
    if n == 1:
        return [pos_of(20, h), ctl_of(20, 64, h)] + lines(44) + [0, 0]
    if n == 2 and EDGE2:
        # VSTOP before VSTART, and the first data pair is a valid control pair: does the channel take it as the next header at line $50?
        return [pos_of(0x60, h), ctl_of(0x60, 0x50, h), pos_of(0xB0, 0xB0), ctl_of(0xB0, 0xB8, 0xB0)] + lines(8, 0xF0F0, 0x0F0F) + [0, 0]
    if n == 2:
        return [pos_of(0x60, h), ctl_of(0x60, 0x50, h)] + lines(16, 0xF0F0, 0x0F0F) + [0, 0]
    if n == 3:
        return [pos_of(0x50, h), ctl_of(0x50, 0x58, h)] + lines(8) + [pos_of(0x70, h + 20), ctl_of(0x70, 0x78, h + 20)] + lines(8, 0, 0xFFFF) + [0, 0]
    if n == 4:
        return [pos_of(0x90, h), ctl_of(0x90, 0x91, h)] + lines(1) + [0, 0]
    if n == 5:
        return [pos_of(0x92, h), ctl_of(0x92, 0x92, h)] + lines(3) + [0, 0]
    if n == 6:
        return [pos_of(0xA0, h + 1), ctl_of(0xA0, 0xA8, h + 1)] + lines(8) + [0, 0]
    return [pos_of(266, h), ctl_of(266, 274, h)] + lines(8) + [0, 0]


def geom_words(n, geom):
    """Collision geometry: sprites 0, 2, 4, 6 (groups 0-3) each show one pixel (a = $8000) at display x = 40 + geom[g], rows 16 lines."""
    if n % 2 or n // 2 >= len(geom):
        return [0, 0]
    hstart = 0x80 + 40 + geom[n // 2]
    vstart = 0x50 + 20 * (n // 2)
    vstop = vstart + 16
    ctl = ((vstop & 0xFF) << 8) | ((vstart >> 8) << 2) | ((vstop >> 8) << 1) | (hstart & 1)
    words = [((vstart & 0xFF) << 8) | (hstart >> 1), ctl]
    for _ in range(16):
        words += [0x8000, 0x0000]
    return words + [0, 0]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bplcon2", type=lambda s: int(s, 0), default=0x24)
    ap.add_argument("--attach", action="store_true")
    ap.add_argument("--geom", default=None, help="comma list of x offsets of the one-pixel sprites 0,2,4,6 against plane 1's single set column at x = 40")
    ap.add_argument("--edge", action="store_true", help="vertical edge cases (wrap at line 256, VSTART above 25, VSTOP before VSTART, reuse)")
    ap.add_argument("--edge2", action="store_true")
    ap.add_argument("--border", action="store_true", help="with --edge: sprites across the display window's top and bottom edges")
    ap.add_argument("--manual", action="store_true", help="sprite DMA off; the CPU writes the sprite registers (a vertical bar per sprite)")
    ap.add_argument("--only", type=int, default=None, help="only this sprite has data (the others get an empty list)")
    ap.add_argument("--pad", type=int, default=None, help="zero words between the control pair and the data (default WIDE-2)")
    ap.add_argument("--pad2", type=int, default=None)
    ap.add_argument("--bplcon0", type=lambda v: int(v, 0), default=0x2200)
    ap.add_argument("--fmode", type=lambda v: int(v, 0), default=0, help="extra FMODE bits ORed in")
    ap.add_argument("--brdsprt", action="store_true")
    ap.add_argument("--sh10", action="store_true", help="set SPRxPOS bit 7 (scan-double enable with FMODE SSCAN2)")
    ap.add_argument("--gap", type=int, default=12)
    ap.add_argument("--chain", action="store_true")
    ap.add_argument("--hbase", type=lambda v: int(v, 0), default=0x90)
    ap.add_argument("--hstep", type=lambda v: int(v, 0), default=0x48)
    ap.add_argument("--height", type=int, default=16)
    ap.add_argument("--slot", type=int, default=None)
    ap.add_argument("--wide", type=int, default=0, help="AGA sprite words (2 or 4): sets FMODE bit 2 or 3, sprites 0-3 wide, A1200 only")
    ap.add_argument("--out", default=str(HERE / "probes" / "p28_sprites.s"))
    a = ap.parse_args()
    global EDGE2, BORDER, WIDE, FMODE, SLOT, HEIGHT, HBASE, HSTEP, PAD, CHAIN, PAD2, GAP
    SLOT = a.slot
    HEIGHT = a.height
    HBASE = a.hbase
    HSTEP = a.hstep
    PAD = a.pad
    CHAIN = a.chain
    GAP = a.gap
    PAD2 = a.pad2
    WIDE = a.wide
    FMODE = {0: 0, 1: 0, 2: 4, 4: 12}[a.wide]
    EDGE2 = a.edge2
    BORDER = a.border
    global SH10
    SH10 = a.sh10
    geom = [int(x) for x in a.geom.split(",")] if a.geom else None
    clxcons = [0x0041, 0x0040, 0x0000] if geom else CLXCONS
    cop = []

    def mv(reg, val):
        cop.extend([reg, val & 0xFFFF])

    mv(0x8E, 0x2C81); mv(0x90, 0x2CC1); mv(0x92, 0x38); mv(0x94, 0xD0)
    mv(0x100, a.bplcon0); mv(0x102, 0); mv(0x104, a.bplcon2); mv(0x108, 0); mv(0x10A, 0)
    mv(0xE0, 0x0005); mv(0xE2, 0x2000); mv(0xE4, 0x0005); mv(0xE6, 0x5000)
    for i, c in enumerate([0x013, 0xF00, 0x0F0, 0x00F]):
        mv(0x180 + 2 * i, c)
    for i in range(16, 32):
        mv(0x180 + 2 * i, ((i * 5) & 15) << 8 | ((i * 9) & 15) << 4 | ((i * 3 + 7) & 15))
    for n in range(8):
        addr = 0x58000 + 0x200 * n
        mv(0x120 + 4 * n, addr >> 16)
        mv(0x122 + 4 * n, addr & 0xFFFF)
    if WIDE or a.fmode:
        mv(0x1FC, FMODE | a.fmode)
    if a.brdsprt:
        mv(0x106, 0x0002)  # BPLCON3 BRDSPRT: sprites show in the border (ECS/AGA)
    cop.extend([0xFFFF, 0xFFFE])
    if geom:
        # plane 1 holds one set column (display x = 40) on every line, plane 2 is empty
        fill = ["    lea     $52000,a0", "    move.w  #3999,d0", "g0: clr.l   (a0)+", "    dbra    d0,g0",
                "    lea     $52004,a0", "    move.w  #199,d3", "g1: move.l  #$00800000,(a0)", "    lea     40(a0),a0", "    dbra    d3,g1"]
    else:
        fill = ["    lea     $52000,a0", "    move.w  #1999,d0", "    move.l  #$ffff0000,d1",
                "f0: move.l  d1,(a0)+", "    dbra    d0,f0",
                "    lea     $55000,a0", "    moveq   #0,d2", "    move.w  #199,d3",
                "f1: move.w  d2,d4", "    lsr.w   #4,d4", "    andi.w  #1,d4", "    neg.b   d4", "    move.b  d4,d5", "    lsl.w   #8,d4", "    move.b  d5,d4",
                "    move.w  d4,d5", "    swap    d4", "    move.w  d5,d4", "    moveq   #9,d6",
                "f2: move.l  d4,(a0)+", "    dbra    d6,f2", "    addq.w  #1,d2", "    dbra    d3,f1"]
    manual = []
    if a.manual:
        for n in range(4):
            manual += [f"    move.w  #${(0x50 << 8) | ((0x90 + 9 * n) >> 1):04x},$dff{0x140 + 8 * n:03x}", f"    move.w  #${(0x90 << 8) | ((0x90 + 9 * n) & 1):04x},$dff{0x142 + 8 * n:03x}",
                       f"    move.w  #${0x0FF0 + n:04x},$dff{0x146 + 8 * n:03x}", f"    move.w  #${0xFF00 >> n & 0xFFFF:04x},$dff{0x144 + 8 * n:03x}"]
    lines = [f"; p28_sprites.s: generated by gen_sprite_probe.py ({'attached' if a.attach else 'plain'} sprites, BPLCON2 ${a.bplcon2:02X}): do not edit",
             "    .org $30000",
             "    move.w  #$7fff,$dff09a", "    move.w  #$7fff,$dff096",
             *fill,
             "    lea     copper(pc),a0", "    lea     $50000,a1", f"    move.w  #{len(cop) - 1},d0",
             "cc: move.w  (a0)+,(a1)+", "    dbra    d0,cc"]
    for n in range(8):
        lines += [f"    lea     spr{n}(pc),a0", f"    lea     ${0x58000 + 0x200 * n:x},a1", f"    move.w  #{len(sprite_words(n, a.attach, a.only, geom, a.edge)) - 1},d0",
                  f"s{n}: move.w  (a0)+,(a1)+", f"    dbra    d0,s{n}"]
    lines += ["    move.l  #$50000,$dff080", "    move.w  $dff088,d0", f"    move.w  #${0x8380 if a.manual else 0x83A0:04x},$dff096", *manual,
              "    lea     $40004,a2", "    lea     clxlist(pc),a3", f"    moveq   #{len(clxcons) - 1},d7",
              "nxt: move.w  (a3)+,$dff098", "    move.w  $dff00e,d0", "    bsr.s   vbl", "    bsr.s   vbl",
              "    move.w  $dff00e,(a2)+", "    move.w  $dff00e,(a2)+", "    dbra    d7,nxt",
              "    move.l  #$600df00d,$40000", "done: bra.s   done",
              "vbl: move.w  #$0020,$dff09c", "w1: btst    #5,$dff01f", "    beq.s   w1", "    rts",
              "clxlist:"]
    lines += [f"    dc.w    ${c:04x}" for c in clxcons]
    lines.append("copper:")
    lines += [f"    dc.w    ${cop[i]:04x},${cop[i + 1]:04x}" for i in range(0, len(cop), 2)]
    for n in range(8):
        w = sprite_words(n, a.attach, a.only, geom, a.edge)
        lines.append(f"spr{n}:")
        lines += ["    dc.w    " + ",".join(f"${x:04x}" for x in w[i:i + 8]) for i in range(0, len(w), 8)]
    Path(a.out).write_text("\n".join(lines) + "\n")
    print(f"{a.out}: {len(lines)} lines")


main()
