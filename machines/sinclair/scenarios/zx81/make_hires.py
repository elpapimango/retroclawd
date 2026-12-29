"""Makes a ZX81 program that shows a 256 x 192 bitmap the "true hi-res" way: make_hires.py OUT.p

The program puts its own routine in the ROM's display vector (IX). Each line it loads I and R with the bitmap's address and
runs 32 NOPs above 0x8000, during which the video circuit reads the pattern bytes at the refresh address. Every line takes
207 T-states. Needs 16K of RAM. Facts: machines/sinclair/docs/zx81-display.md.
"""
import struct
import sys

CODE = 0x4082
BITMAP = 0x6000


def word(value):
    return struct.pack("<H", value)


def code():
    main = b"\xdd\x21" + b"??" + b"\x18\xfe"  # LD IX,routine; JR $
    routine = CODE + len(main)
    entry = (
        b"\x06\x08\x10\xfe"  # LD B,8; DJNZ $
        b"\x00\x3e\x00\x13"  # NOP; LD A,0; INC DE: 150 T-states with the three below
        + b"\x21" + word(BITMAP)  # LD HL,bitmap
        + b"\x11" + word(32)  # LD DE,32
        + b"\x06\xc0"  # LD B,192
    )
    loop = routine + len(entry)
    body = b"\x7c\xed\x47\x7d" + b"\xcd??" + b"\x19\x05" + b"\xc2" + word(loop)  # LD A,H; LD I,A; LD A,L; CALL line; ADD HL,DE; DEC B; JP NZ
    tail = b"\xcd\x92\x02\xcd\x20\x02\xdd\x21" + word(routine) + b"\xc3\xa4\x02"
    line = loop + len(body) + len(tail)
    body = body.replace(b"??", word(line | 0x8000))
    dots = b"\xed\x4f" + bytes(32) + b"\xd0"  # LD R,A; 32 NOPs; RET NC (11 T-states)
    return main.replace(b"??", word(routine)) + entry + body + tail + dots


def bitmap():
    data = bytearray(6144)
    for y in range(192):
        for x in range(256):
            circle = (x - 128) ** 2 + (y - 96) ** 2
            on = x in (0, 255) or y in (0, 191) or abs(circle - 6400) < 120 or x == y or (x < 64 and y < 32 and (x ^ y) & 4)
            if on:
                data[y * 32 + x // 8] |= 0x80 >> (x % 8)
    return bytes(data)


def main():
    machine = code()
    text = b"\xea" + machine + b"\x76"  # REM
    program = b"\x00\x0a" + word(len(text)) + text
    run = b"\xf9\xd4\x1d\x22\x21\x1d\x20\x7e\x8f\x01\x04\x00\x00\x76"  # RAND USR 16514
    program += b"\x00\x14" + word(len(run)) + run
    display = 0x407D + len(program)
    variables = display + 25
    e_line = BITMAP + 6144
    # The bitmap travels in the file as part of a string variable's place: everything from VARS up to E_LINE.
    filler = b"\x80".ljust(BITMAP - variables, b"\0")
    system = bytearray(0x407D - 0x4009)

    def put(address, data):
        system[address - 0x4009 : address - 0x4009 + len(data)] = data

    for address, value in [(0x400A, 10), (0x400C, display), (0x400E, display + 1), (0x4010, variables), (0x4014, e_line),
                           (0x4016, e_line), (0x401A, e_line + 5), (0x401C, e_line + 5), (0x401F, 0x405D), (0x4023, 10),
                           (0x4025, 0xFFFF), (0x4029, 0x407D), (0x4030, 0x0C8D), (0x4034, 0xFFFF)]:
        put(address, word(value))
    put(0x4022, b"\x02")
    put(0x4028, b"\x37")
    put(0x4038, b"\xbc\x21\x18\x40")
    put(0x405C, b"\x76")
    out = bytes(system) + program + b"\x76" * 25 + filler + bitmap()
    with open(sys.argv[1], "wb") as f:
        f.write(out)


main()
