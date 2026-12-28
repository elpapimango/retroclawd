"""Builds the raster probes: 48K .sna files that change the picture at known T-states of the frame.

make_raster.py OUTDIR [--delay N]    writes border.sna, attr.sna, palette.sna, timex.sna

Each program synchronises on the frame interrupt (IM 2, HALT), waits about N x 13 T-states and then runs one line's worth
of changes for 40 lines, so the T-state every change lands on is the same in every frame and every emulator. Compare the
pictures with compare_raster.py.
"""
import argparse, os, struct

ORG = 0x8000


def program(body, delay, setup=b""):
    code = bytearray()
    code += bytes([0xF3, 0x31, 0x00, 0xBF, 0x3E, 0x90, 0xED, 0x47, 0xED, 0x5E])  # DI; LD SP,BF00; LD A,90; LD I,A; IM 2
    code += setup
    loop = ORG + len(code)
    code += bytes([0xFB, 0x76])  # EI; HALT
    code += bytes([0x01]) + struct.pack("<H", delay)  # LD BC,delay
    wait = len(code)
    code += bytes([0x0B, 0x78, 0xB1, 0x20, 0x100 - 5])  # DEC BC; LD A,B; OR C; JR NZ (26 T a turn)
    assert len(code) - wait == 5
    code += bytes([0x16, 40])  # LD D,40
    line = len(code)
    code += body
    code += bytes([0x15, 0xC2]) + struct.pack("<H", ORG + line)  # DEC D; JP NZ,line (14 T)
    code += bytes([0xC3]) + struct.pack("<H", loop)
    return bytes(code)


def sna(code, screen):
    ram = bytearray(0xC000)
    ram[: len(screen)] = screen
    ram[ORG - 0x4000 : ORG - 0x4000 + len(code)] = code
    ram[0x5000:0x5101] = b"\x91" * 0x101  # the IM 2 table at 9000: vector 9191
    ram[0x5191:0x5194] = bytes([0xFB, 0xED, 0x4D])  # EI; RETI
    sp = 0xBF00
    ram[sp - 0x4000 : sp - 0x4000 + 2] = struct.pack("<H", ORG)
    head = bytearray(27)
    head[0] = 0x3F
    head[23:25] = struct.pack("<H", sp)
    head[25] = 1
    head[26] = 7
    return bytes(head) + bytes(ram)


def tc2048(snapshot):
    """The same as a .szx for a Timex TC2048 (a .sna makes a reference emulator switch to a 48K)."""
    def block(name, data):
        return name + struct.pack("<I", len(data)) + data

    ram = snapshot[27:]
    regs = bytearray(37)
    regs[20:22] = struct.pack("<H", 0xBF00)  # SP
    regs[22:24] = struct.pack("<H", ORG)  # PC
    regs[24] = 0x3F  # I
    regs[28] = 1  # IM 1
    pages = b"".join(
        block(b"RAMP", struct.pack("<HB", 0, page) + ram[at : at + 0x4000])
        for page, at in ((5, 0), (2, 0x4000), (0, 0x8000))
    )
    return b"ZXST" + bytes([1, 4, 8, 0]) + block(b"Z80R", bytes(regs)) + block(b"SPCR", bytes(8)) + block(b"SCLD", bytes(2)) + pages


def pad(body, used, total=224 - 14):
    """NOPs and one 7 T filler up to `total` T-states."""
    left = total - used
    while left % 4:
        body += bytes([0x3E, 0x00]) if left % 4 != 2 else bytes([0x03])  # LD A,n (7) / INC BC (6)
        left -= 7 if body[-2:] == b"\x3e\x00" else 6
    assert left >= 0
    return body + b"\x00" * (left // 4)


def out_fe(colour):
    return bytes([0x3E, colour, 0xD3, 0xFE])  # LD A,n; OUT (FE),A: 7 + 11 T


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--delay", type=int, default=700)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    blank = bytes(0x1800) + bytes([0x38]) * 0x300

    border = b"".join(out_fe(c) for c in (1, 2, 3, 4, 5, 6, 0, 7))
    files = {"border": sna(program(pad(border, 18 * 8), a.delay), blank)}

    # The same attribute cells rewritten along the line, solid ink: which cell shows which write.
    row = 0x5800 + 32 * 12
    solid = bytes([0xFF]) * 0x1800 + bytes([0x07]) * 0x300
    attr = b"".join(
        bytes([0x21]) + struct.pack("<H", row + col) + bytes([0x36, colour])  # LD HL,nn; LD (HL),n: 10 + 10 T
        for col, colour in ((2, 1), (8, 2), (14, 3), (20, 4), (26, 5), (2, 6), (8, 7), (14, 1))
    )
    files["attr"] = sna(program(pad(attr, 20 * 8), a.delay), solid)

    # ULAplus: entry 8 (paper 0 and border 0 of table 0) rewritten along the line.
    zero = bytes(0x1800) + bytes(0x300)

    def ula(reg, val):  # BC = BF3B, out reg; BC = FF3B, out val
        return bytes([0x01, 0x3B, 0xBF, 0x3E, reg, 0xED, 0x79, 0x06, 0xFF, 0x3E, val, 0xED, 0x79])

    setup = ula(0x40, 1) + ula(8, 0) + bytes([0xAF, 0xD3, 0xFE])  # palette on, border 0
    body = bytes([0x01, 0x3B, 0xFF])  # 10 T
    for v in (0x03, 0x1C, 0xE0, 0xFF, 0x1F, 0x00):
        body += bytes([0x3E, v, 0xED, 0x79])  # LD A,n; OUT (C),A: 19 T
    files["palette"] = sna(program(pad(body, 10 + 19 * 6), a.delay, setup), zero)

    # Timex: port FF set once a frame, both screens filled; each mode is its own file (compare with a TC2048).
    pattern = bytearray(0x3B00)
    for i in range(0x1800):
        pattern[i] = (i * 7 + (i >> 5)) & 0xFF
        pattern[0x2000 + i] = (i * 13 + (i >> 8) * 9) & 0x7F
    for i in range(0x300):
        pattern[0x1800 + i] = (i * 5) & 0x7F
        pattern[0x3800 + i] = (i * 11) & 0x7F
    for mode in (0x01, 0x02, 0x06, 0x16, 0x3E):
        setup = bytes([0x3E, mode, 0xD3, 0xFF, 0x3E, 0x05, 0xD3, 0xFE])
        files["timex%02x" % mode] = sna(program(b"", a.delay, setup), bytes(pattern))
    # The mode switched twice a line: 8x1 colours in one part, the second screen in the other.
    split = bytes([0x3E, 0x02, 0xD3, 0xFF]) + b"\x00" * 16 + bytes([0x3E, 0x01, 0xD3, 0xFF])
    files["timexsplit"] = sna(program(pad(split, 18 * 2 + 64), a.delay, setup[4:]), bytes(pattern))

    for name, data in files.items():
        with open(os.path.join(a.out, name + ".sna"), "wb") as f:
            f.write(data)
        if name.startswith("timex"):
            with open(os.path.join(a.out, name + ".szx"), "wb") as f:
                f.write(tc2048(data))


main()
