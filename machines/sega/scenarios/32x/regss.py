#!/usr/bin/env python3
"""The steps of the 32X register probe, as the list regs_68k.s runs. A line `;#text` names the next result."""
W, L, B = 2, 4, 1


def step(kind, size=0, addr=0, value=0):
    print(f"        dc.b {kind},{size},0,0\n        dc.l ${addr & 0xFFFFFFFF:X},${value & 0xFFFFFFFF:X}")


def m(addr, size=W, note=""):
    print(f";#68K {addr:06X}.{size} {note}")
    step(1, size, addr)


def mw(addr, value, size=W):
    step(2, size, addr, value)


def s(addr, size=W, note=""):
    print(f";#SH2 {addr:08X}.{size} {note}")
    step(5, size, addr)


def sw(addr, value, size=W):
    step(6, size, addr, value)


def sr(value):
    step(7, 0, 0, value)


def wait(loops):
    step(3, 0, 0, loops)


def blank():
    step(4)


SYS, VDP, PAL, FB = 0xA15100, 0xA15180, 0xA15200, 0x840000
S, V = 0x20004000, 0x20004100
COUNT = 0x2603E000


def fm(sh2):
    mw(SYS, 0x80 if sh2 else 0, B)


def system():
    m(0xA130EC, L), m(0xA130F0), m(0xA130F1, B)
    for o in range(0, 0x20, 2):
        m(SYS + o, W, "at the start")
    for o in range(0x30, 0x40, 2):
        m(SYS + o, W, "at the start")
    for o in (*range(0, 0x20, 2), *range(0x30, 0x40, 2)):
        if o != 0x12:
            s(S + o, W, "at the start")
    # what stays of $FFFF
    for o in (4, 8, 0xA, 0xC, 0xE, 0x10, 0x1A):
        mw(SYS + o, 0xFFFF), m(SYS + o, W, "after $FFFF")
        mw(SYS + o, 0), m(SYS + o, W, "after 0")
    for o in (0x14, 0x16, 0x18, 0x1C, 0x1E):
        mw(SYS + o, 0xFFFF), m(SYS + o, W, "after $FFFF")
    sw(S, 0x7FF0), s(S, W, "after $7FF0"), sw(S, 0)
    sw(S + 4, 0xFFFF), s(S + 4, W, "after $FFFF"), sw(S + 4, 0)
    for o in (8, 0xA, 0xC, 0xE, 0x10):
        sw(S + o, 0xFFFF), s(S + o, W, "after $FFFF by the SH-2")


def video():
    for who, base in ((0, VDP), (1, V)):
        fm(who)
        rd, wr = (s, sw) if who else (m, mw)
        for o in range(0, 0x10, 2):
            rd(base + o, W, "right owner, start")
        for o in (2, 4, 6):
            wr(base + o, 0xFFFF), rd(base + o, W, "after $FFFF"), wr(base + o, 0)
        for bit in (6, 7, 13):
            wr(base, 1 << bit), rd(base, W, f"after bit {bit}")
        wr(base, 0)
        other = (m, mw) if who else (s, sw)
        ob = VDP if who else V
        other[0](ob, W, "no right"), other[0](ob + 0xA, W, "no right")
        other[1](ob + 2, 1), rd(base + 2, W, "written without the right")
        other[0](FB if who else 0x24000000, W, "no right")
        other[0](PAL if who else 0x20004200, W, "no right")
    fm(0)


def buffer():
    fm(0)
    mw(VDP, 0)
    mw(FB + 0x1000, 0x1234), mw(FB + 0x1000, 0, B), m(FB + 0x1000, W, "byte 0 over $1234")
    mw(FB + 0x1000, 0x56, B), m(FB + 0x1000, W, "byte $56")
    mw(FB + 0x1000, 0), m(FB + 0x1000, W, "word 0")
    mw(FB + 0x1000, 0x1234), mw(FB + 0x21000, 0x5600), m(FB + 0x1000, W, "overwrite $5600"), m(FB + 0x21000, W, "image")
    mw(FB + 0x21000, 0, B), m(FB + 0x1000, W, "overwrite byte 0")
    # which buffer
    mw(VDP + 0xA, 1), wait(100), m(VDP + 0xA, W, "FS set in blank mode"), m(FB + 0x1000, W, "the other buffer")
    mw(VDP + 0xA, 0), wait(100), m(FB + 0x1000, W, "back")
    blank(), mw(VDP, 1), wait(6000)
    mw(VDP + 0xA, 1), m(VDP + 0xA, W, "FS set on the display"), blank(), wait(50), m(VDP + 0xA, W, "after the blank")
    mw(VDP + 0xA, 0), wait(50), m(VDP + 0xA, W, "cleared in the blank"), mw(VDP, 0)
    # fill: five words from the end of a page
    for i in range(0, 0x200, 2):
        pass
    for a in (0x1FFC, 0x1FFE, 0x1E00, 0x1E02, 0x1E04, 0x1E06, 0x2000):
        mw(FB + a, 0x1111)
    mw(VDP + 4, 4), mw(VDP + 6, 0x0FFE), mw(VDP + 8, 0xABCD), m(VDP + 0xA, W, "in the fill"), wait(100)
    m(VDP + 4, W, "length after"), m(VDP + 6, W, "address after"), m(VDP + 8, W, "data after")
    for a in (0x1FFC, 0x1FFE, 0x1E00, 0x1E02, 0x1E04, 0x1E06, 0x2000):
        m(FB + a, W, "filled")
    mw(PAL + 2, 0xFFFF), m(PAL + 2), mw(PAL + 2, 0x12, B), m(PAL + 2, W, "byte $12"), m(PAL + 3, B)
    fm(1)
    sw(0x24001000, 0x1234), sw(0x24001000, 0, B), s(0x24001000, W, "byte 0"), sw(0x24021000, 0x00560078, L)
    s(0x24001000, L, "overwrite long"), sw(0x20004202, 0x1F1F), sw(0x20004202, 0x77, B), s(0x20004202, W, "byte $77")
    fm(0)


def cartridge():
    for a in (0x70, 0x100, 0x200, 0x3C0, 0x200000):
        m(a, W, "RV=0")
    mw(0x70, 0x1234), mw(0x72, 0x5678), m(0x70, L, "vector written"), mw(0x74, 0x9ABC), m(0x74, W, "not a vector")
    for rv in (1, 0):
        mw(SYS + 6, rv)
        for a in (0x70, 0x74, 0x100, 0x3C0, 0x880100, 0x9003C0):
            m(a, W, f"RV={rv}")
        s(S + 6, W, f"RV={rv}")
    mw(SYS + 4, 1), m(0x9003C0, W, "bank 1"), mw(SYS + 4, 0)
    s(0x220003C0, L)


def queue():
    mw(SYS + 0x10, 16)
    mw(SYS + 0x12, 0x5555), m(SYS + 0x10, W, "word without 68S"), s(S + 6, W)
    mw(SYS + 6, 4), m(SYS + 6, W, "68S"), s(S + 6, W, "68S")
    for i in range(1, 9):  # MAME's 68000 waits for ever when it writes a ninth
        mw(SYS + 0x12, 0x100 + i), m(SYS + 6, W, f"{i} words"), s(S + 6, W, f"{i} words"), m(SYS + 0x10, W, f"{i} words")
    for i in range(1, 11):
        s(S + 0x12, W, f"word {i}"), s(S + 6, W, f"{i} taken")
    m(SYS + 0x10, W, "left"), mw(SYS + 6, 0), s(S + 6, W, "ended"), m(SYS + 0x10, W, "ended")
    # a whole transfer by DMA channel 0
    for i in range(8):
        sw(0x2603E100 + 4 * i, 0, L)
    sw(0xFFFFFF80, 0x20004012, L), sw(0xFFFFFF84, 0x2603E100, L), sw(0xFFFFFF88, 8, L), sw(0xFFFFFE71, 0, B)
    s(0xFFFFFF8C, L), sw(0xFFFFFF8C, 0x44E1, L), sw(0xFFFFFFB0, 1, L)
    mw(SYS + 0x10, 8), mw(SYS + 6, 4)
    for i in range(1, 9):
        mw(SYS + 0x12, 0x200 + i)
    wait(100)
    m(SYS + 6, W, "after the DMA"), m(SYS + 0x10, W, "after the DMA"), s(0xFFFFFF8C, L), s(0xFFFFFF88, L)
    for i in range(4):
        s(0x2603E100 + 4 * i, L, "moved")
    mw(SYS + 6, 0), sw(0xFFFFFFB0, 0, L), sw(0xFFFFFF8C, 0, L)


def counts(note, levels=(6, 8, 10, 12)):
    for level in levels:
        s(COUNT + 2 * level, L, f"{note}: level {level}")


def clear():
    for level in (6, 8, 10, 12, 14):
        sw(COUNT + 2 * level, 0, L)


def interrupts():
    clear(), sr(0)
    # the command interrupt
    sw(S, 2), mw(SYS + 2, 1), wait(100), counts("command", (8,)), m(SYS + 2, W, "after the command")
    sw(S, 0), mw(SYS + 2, 1), wait(100), m(SYS + 2, W, "masked"), counts("masked", (8,)), sw(S, 2), wait(100)
    counts("mask opened", (8,)), m(SYS + 2, W, "then")
    sw(S, 0), mw(SYS + 2, 1), mw(SYS + 2, 0), sw(S, 2), wait(100), counts("taken back", (8,)), sw(S, 0), clear()
    # V: masked when it comes, let in after
    blank(), wait(6000), blank(), wait(500), sw(S, 8), wait(200), counts("V masked, then let in", (12,))
    blank(), blank(), blank(), wait(200), counts("three V", (12,)), sw(S, 0), clear()
    sr(0xF0), sw(S, 8), blank(), wait(200), sw(S, 0), wait(200), sw(S, 8), sr(0), wait(200)
    counts("V held, masked, let in", (12,)), sw(S, 0), clear()
    # H: one frame
    for interval in (0, 1, 9, 255):
        for hen in (0, 0x80):
            sr(0xF0), sw(S + 4, interval), blank(), blank(), wait(500), sw(S + 0x18, 0), sr(0), sw(S, 4 | hen)
            blank(), wait(500), sw(S, 0), counts(f"H every {interval}, HEN {hen:X}", (10,)), clear()
    sw(S + 4, 0)


def pulses():
    sr(0), clear()
    for o in (0x34, 0x36, 0x38):
        m(SYS + o, W, "start")
    for i in range(1, 5):
        mw(SYS + 0x34, i), m(SYS + 0x34, W, f"left {i}"), m(SYS + 0x36, W, f"left {i}"), m(SYS + 0x38, W, f"left {i}")
    mw(SYS + 0x32, 0xFFFF), m(SYS + 0x32), mw(SYS + 0x30, 0xFFFF), m(SYS + 0x30, W, "by the 68000"), mw(SYS + 0x30, 0)
    sw(S + 0x30, 0xFFFF), s(S + 0x30, W, "by the SH-2"), sw(S + 0x30, 0)
    for cycle, timer in ((1047, 1), (1047, 2), (524, 0), (0, 1)):
        sw(S + 0x30, 0), sw(S + 0x32, cycle), clear(), sw(S, 1), blank(), sw(S + 0x30, timer << 8 | 5)
        for _ in range(60):
            blank()
        sw(S, 0), counts(f"cycle {cycle}, timer {timer}", (6,)), sw(S + 0x30, 0)
    sw(S + 0x32, 1047), sw(S + 0x30, 0x0105), wait(3000), m(SYS + 0x34, W, "running, empty"), sw(S + 0x30, 0)


system(), video(), buffer(), cartridge(), queue(), interrupts(), pulses()
step(0)
