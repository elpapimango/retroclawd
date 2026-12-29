#!/usr/bin/env python3
"""Turns BASIC text into an auto-starting .tap for the ZX Spectrum: the disk interface scenarios are BASIC programs.

    make_basic_tap.py OUT.tap 'FORMAT "test"' 'CAT' ...      (one argument a line, numbered 10, 20, ...)

Keywords are written in capitals; text inside quotes is left alone. Numbers get their five-byte form.
"""
import re
import struct
import sys

TOKENS = """RND INKEY$ PI FN POINT SCREEN$ ATTR AT TAB VAL$ CODE VAL LEN SIN COS TAN ASN ACS ATN LN EXP INT SQR SGN ABS PEEK
IN USR STR$ CHR$ NOT BIN OR AND <= >= <> LINE THEN TO STEP DEF_FN CAT FORMAT MOVE ERASE OPEN# CLOSE# MERGE VERIFY BEEP CIRCLE INK
PAPER FLASH BRIGHT INVERSE OVER OUT LPRINT LLIST STOP READ DATA RESTORE NEW BORDER CONTINUE DIM REM FOR GO_TO GO_SUB INPUT LOAD LIST
LET PAUSE NEXT POKE PRINT PLOT RUN SAVE RANDOMIZE IF CLS DRAW CLEAR RETURN COPY""".split()
CODES = {name.replace("_", " "): 0xA5 + i for i, name in enumerate(TOKENS)}
WORDS = sorted(CODES, key=len, reverse=True)
PATTERN = re.compile(
    r'("[^"]*")|(' + "|".join(re.escape(w) + (r"(?![A-Za-z])" if w[-1].isalpha() else "") for w in WORDS) + r")|(?<![A-Za-z\d])(\d+)|( )|(.)"
)


def line(number, text):
    out = bytearray()
    for quoted, word, digits, space, other in PATTERN.findall(text):
        if word:
            out.append(CODES[word])
        elif digits:
            out += digits.encode() + b"\x0e\x00\x00" + struct.pack("<H", int(digits)) + b"\x00"
        elif not space:
            out += (quoted or other).encode()
    out.append(0x0D)
    return struct.pack(">H", number) + struct.pack("<H", len(out)) + bytes(out)


def block(flag, data):
    data = bytes([flag]) + data
    check = 0
    for b in data:
        check ^= b
    data += bytes([check])
    return struct.pack("<H", len(data)) + data


def main():
    out, lines = sys.argv[1], sys.argv[2:]
    program = b"".join(line(10 * (i + 1), text) for i, text in enumerate(lines))
    header = b"\x00program   " + struct.pack("<HHH", len(program), 10, len(program))
    with open(out, "wb") as f:
        f.write(block(0, header) + block(0xFF, program))


if __name__ == "__main__":
    main()
