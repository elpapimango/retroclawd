#!/usr/bin/env python3
"""Builds our own test cartridges for the Game Boy, to run here and in a reference emulator. No assembler is needed: the programs are put
together below.

    check.py cpu OUT.gb       every instruction that is no jump, with 256 pairs of operands and all flags, summed up; and how long 64 of each
                              take. The sums are the tiles on the screen: equal pictures are equal results.
    check.py picture OUT.gb   background, window, sprites (ten a line, 8 x 16, flipped, behind the background), scrolling changed by the line
                              interrupt, four sounds. With --color, colour palettes, both banks of video RAM and priorities too.
"""
import sys


class Code:
    def __init__(self, at):
        self.at, self.out, self.names, self.fix = at, bytearray(), {}, []

    def __call__(self, *items):
        """Bytes, or names: `name` is a word, `<name` a relative byte."""
        for i in items:
            if isinstance(i, str):
                self.fix.append((len(self.out), i))
                self.out += b"\0" if i[0] == "<" else b"\0\0"
            elif isinstance(i, (bytes, bytearray)):
                self.out += i
            else:
                self.out.append(i)

    def label(self, name):
        self.names[name] = self.at + len(self.out)

    def done(self):
        for at, name in self.fix:
            if name[0] == "<":
                d = self.names[name[1:]] - (self.at + at + 1)
                assert -128 <= d < 128, name
                self.out[at] = d & 255
            else:
                self.out[at : at + 2] = self.names[name].to_bytes(2, "little")
        return bytes(self.out)


LOGO = bytes.fromhex(
    "CEED6666CC0D000B03730083000C000D0008111F8889000EDCCC6EE6DDDDD999BBBB67636E0EECCCDDDC999FBBB9333E"
)


def cartridge(c, color, interrupts=b""):
    rom = bytearray(0x8000)
    rom[0x40 : 0x40 + len(interrupts)] = interrupts
    rom[0x100:0x104] = bytes([0, 0xC3, 0x50, 0x01])
    rom[0x104:0x134] = LOGO
    rom[0x134:0x13B] = b"RCCHECK"
    rom[0x143] = 0x80 if color else 0
    body = c.done()
    rom[0x150 : 0x150 + len(body)] = body
    check = 0
    for b in rom[0x134:0x14D]:
        check = (check - b - 1) & 255
    rom[0x14D] = check
    rom[0x14E:0x150] = (sum(rom) & 0xFFFF).to_bytes(2, "big")
    return bytes(rom)


def lcd_off(c):
    c.label("vblank")
    c(0xF0, 0x44, 0xFE, 0x90, 0x20, "<vblank", 0xAF, 0xE0, 0x40)


def copy(c, name, source, to, count):
    """`source` a name; clobbers everything."""
    c(0x21, source, 0x11, to & 255, to >> 8, 0x01, count & 255, count >> 8)
    c.label(name)
    c(0x2A, 0x12, 0x13, 0x0B, 0x78, 0xB1, 0x20, "<" + name)


def instructions():
    alu = [bytes([op]) for op in range(0x80, 0xC0)]
    misc = [bytes([op]) for op in (0x07, 0x0F, 0x17, 0x1F, 0x27, 0x2F, 0x37, 0x3F, 0x03, 0x0B, 0x13, 0x1B, 0x23, 0x2B)]
    single = [bytes([op]) for r in range(8) for op in (4 + 8 * r, 5 + 8 * r)]
    adds = [bytes([op]) for op in (0x09, 0x19, 0x29)]
    # ADD HL,SP, LD HL,SP+e and the round trip of ADD SP,e
    adds += [b"\x39", b"\xF8\x7F", b"\xF8\x81", b"\xE8\x35\xE8\xCB"]
    immediate = [bytes([op, n]) for op in range(0xC6, 0x100, 8) for n in (0x00, 0x9C)]
    loads = [bytes([op]) for op in range(0x40, 0x80) if op != 0x76 and not 0x60 <= op <= 0x6F]
    bits = [bytes([0xCB, op]) for op in range(256)]
    return alu + misc + single + adds + immediate + loads + bits


OPS, SUMS, BUFFER, CELL = 0xC000, 0xC800, 0xD000, 0xD800


def cpu():
    ops = instructions()
    c = Code(0x150)
    c(0xF3, 0x31, 0xFE, 0xDF)
    lcd_off(c)
    c(0x3E, 0x05, 0xE0, 0x07)  # the timer: a tick every 16 clocks
    c(0x11, SUMS & 255, SUMS >> 8, 0x21, "ops")
    c.label("next")
    c(0x2A, 0xB7, 0xCA, "show")  # length, 0 ends
    c(0x47, 0xD5, 0x11, BUFFER & 255, BUFFER >> 8)
    c.label("load")
    c(0x2A, 0x12, 0x13, 0x05, 0x20, "<load", 0x3E, 0xC9, 0x12)  # the instruction and RET
    c(0xD1, 0xE5, 0xD5)  # saved: where the list is, where the sums go
    # C600: the counter; C602: the sum
    c(0xAF, 0xEA, 0x00, 0xC6, 0xEA, 0x02, 0xC6, 0xEA, 0x03, 0xC6)
    c.label("each")
    c(0xFA, 0x00, 0xC6, 0x6F, 0x26, 0x00)  # the operands from a table by the counter
    c(0x29, 0x29, 0x29, 0x01, "values", 0x09)
    c(0x2A, 0xE6, 0xF0, 0x4F, 0x2A, 0x47, 0xC5)  # AF on the stack
    c(0x2A, 0x4F, 0x2A, 0x47, 0x2A, 0x5F, 0x2A, 0x57)
    c(0x2A, 0x66, 0x6F)  # HL: points into CELL
    c(0x70)  # (HL) = B
    c(0xF1, 0xCD, BUFFER & 255, BUFFER >> 8)
    c(0xE5, 0xD5, 0xC5, 0xF5)
    c(0xF8, 0x00, 0x11, 0x02, 0xC6, 0x0E, 0x08)  # HL = SP
    c.label("fold")  # sum = sum rotated + byte, in both bytes
    c(0x1A, 0x07, 0x86, 0x12, 0x13, 0x1A, 0x0F, 0xAE, 0x47, 0x1B, 0x1A, 0x80, 0x13, 0x12, 0x1B, 0x23, 0x0D, 0x20, "<fold")
    c(0xF1, 0xC1, 0xD1, 0xE1)
    c(0x21, 0x40, 0xD8, 0x11, 0x02, 0xC6, 0x1A, 0xAE, 0x12)  # the cell itself
    c(0x21, 0x00, 0xC6, 0x34, 0xC2, "each")
    # time: 64 copies
    c(0xD1, 0xE1, 0xFA, 0x02, 0xC6, 0x12, 0x13, 0xFA, 0x03, 0xC6, 0x12, 0x13, 0xE5, 0xD5)
    c(0x21, BUFFER & 255, BUFFER >> 8, 0x11, 0x00, 0xD1, 0x0E, 0x40)
    c.label("copies")
    c(0x21, BUFFER & 255, BUFFER >> 8)
    c.label("bytes")
    c(0x2A, 0xFE, 0xC9, 0x28, "<copied", 0x12, 0x13, 0x18, "<bytes")
    c.label("copied")
    c(0x0D, 0x20, "<copies", 0x3E, 0xC9, 0x12)
    c(0x21, CELL & 255 | 0x40, CELL >> 8, 0x01, 0x40, 0xD8, 0x11, 0x40, 0xD8, 0xAF, 0xE0, 0x04, 0xE0, 0x05, 0xCD, 0x00, 0xD1, 0xF0, 0x05)
    c(0xD1, 0xE1, 0x12, 0x13, 0xC3, "next")
    c.label("show")
    copy(c, "tiles", "sums", 0x8000, 0x1000)
    c(0x21, 0x00, 0x98)
    c.label("map")
    c(0x7D, 0x22, 0x7C, 0xFE, 0x9C, 0x20, "<map")
    c(0x3E, 0xE4, 0xE0, 0x47, 0x3E, 0x91, 0xE0, 0x40)
    c.label("end")
    c(0x18, "<end")
    c.names["sums"] = SUMS
    c.label("ops")
    for op in ops:
        # a list entry with a C9 inside would end the copying early
        assert 0xC9 not in op or op[0] == 0xCB
        c(len(op), op)
    c(0)
    c.label("values")
    state = 0x2A6D
    for i in range(256):
        row = []
        for _ in range(8):
            state = (state * 25173 + 13849) & 0xFFFF
            row.append(state >> 8)
        f, a, lo_c, b, e, d, _, _ = row
        if i < 32:
            a = (0, 1, 9, 0x0A, 0x0F, 0x10, 0x7F, 0x80, 0x99, 0x9A, 0xA0, 0xF0, 0xFF, 0x66, 0x88, 0x55)[i % 16]
        c(i << 4 & 0xF0, a, lo_c, b, e, d, 0x40, 0xD8)
    # the sums of `CB C9` cannot be timed by the loop above, which stops at C9: it takes the time of one CB, the same everywhere
    return cartridge(c, False), len(ops)


def picture(color):
    c = Code(0x150)
    c(0xF3, 0x31, 0xFE, 0xDF)
    lcd_off(c)
    if color:
        for index, data, table in ((0x68, 0x69, "bgcolors"), (0x6A, 0x6B, "objcolors")):
            c(0x3E, 0x80, 0xE0, index, 0x21, table, 0x06, 0x40)
            c.label(table + "loop")
            c(0x2A, 0xE0, data, 0x05, 0x20, "<" + table + "loop")
        c(0x3E, 0x01, 0xE0, 0x4F)
        copy(c, "bank1", "tiles1", 0x8000, 0x400)
        c(0x21, 0x00, 0x98)
        c.label("attributes")  # palette, bank, flips and priority from the place
        c(0x7D, 0xE6, 0xEF, 0x22, 0x7C, 0xFE, 0xA0, 0x20, "<attributes")
        c(0xAF, 0xE0, 0x4F)
    copy(c, "bank0", "tiles0", 0x8000, 0x400)
    c(0x21, 0x00, 0x98)
    c.label("map")
    c(0x7D, 0xAC, 0xE6, 0x3F, 0x22, 0x7C, 0xFE, 0xA0, 0x20, "<map")
    copy(c, "sprites", "oam", 0xFE00, 0xA0)
    sets = [(0x47, 0xE4), (0x48, 0x1B), (0x49, 0xD2), (0x42, 0x13), (0x43, 0x05), (0x4A, 0x58), (0x4B, 0x57), (0x45, 0x10), (0x41, 0x40)]
    # sound: two squares, wave, no noise (its phase is chance)
    wave = [(0x26, 0x80), (0x25, 0x77), (0x24, 0x77), (0x1A, 0x00)] + [(0x30 + i, i * 0x11) for i in range(16)]
    wave += [(0x25, 0x35), (0x11, 0x80), (0x12, 0xA0), (0x13, 0x06), (0x14, 0x87), (0x16, 0x40), (0x17, 0x70), (0x18, 0x00), (0x19, 0x86)]
    wave += [(0x1A, 0x80), (0x1C, 0x20), (0x1D, 0x00), (0x1E, 0x85)]
    for r, v in sets + wave:
        c(0x3E, v, 0xE0, r)
    c(0x3E, 0x02, 0xE0, 0xFF, 0xAF, 0xE0, 0x0F, 0x3E, 0xF7, 0xE0, 0x40, 0xFB)
    c.label("end")
    c(0x76, 0x00, 0x18, "<end")
    # the line interrupt: every eighth line another scroll and another palette
    c.label("line")
    c(0xF5, 0xF0, 0x45, 0xE0, 0x43, 0x0F, 0xEE, 0xE4, 0xE0, 0x47)
    c(0xF0, 0x45, 0xC6, 0x08, 0xFE, 0x90, 0x38, "<set", 0x3E, 0x08)
    c.label("set")
    c(0xE0, 0x45, 0xF1, 0xD9)
    state = 99

    def noise(n):
        nonlocal state
        out = bytearray()
        for _ in range(n):
            state = (state * 25173 + 13849) & 0xFFFF
            out.append(state >> 8)
        return out

    for name in ("tiles0", "tiles1"):
        c.label(name)
        for t in range(64):
            c(noise(16) if t % 4 == 1 else bytes((0xFF if (t >> (r & 1)) & 1 else 0x3C >> (r >> 2) if t & 2 else 0) & 255 for r in range(16)))
    c.label("oam")
    for i in range(40):
        c(20 + i // 12 * 34 + i % 3, 8 + i * 13 % 160 if i < 36 else i % 4, i & 63, i * 0x1D & 0xF7)
    if color:
        for table in ("bgcolors", "objcolors"):
            c.label(table)
            c(noise(64))
    rom = bytearray(8) + bytes([0xC3]) + b"\0\0"
    c.done()
    rom[9:11] = c.names["line"].to_bytes(2, "little")
    return cartridge(c, color, rom)


if __name__ == "__main__":
    kind, out = sys.argv[1:3]
    if kind == "cpu":
        rom, n = cpu()
        print(n, "instructions")
    else:
        rom = picture("--color" in sys.argv)
    open(out, "wb").write(rom)
