"""hello.py OUT.prg: a two-line BASIC program for the PET, whose BASIC starts at $0401."""
import sys

lines = [(10, b'\x99"HELLO FROM A FILE"'), (20, b"\x97 33000,1")]  # PRINT, POKE
at, out = 0x401, bytearray(b"\x01\x04")
for number, text in lines:
    at += 5 + len(text)
    out += at.to_bytes(2, "little") + number.to_bytes(2, "little") + text + b"\0"
open(sys.argv[1], "wb").write(out + b"\0\0")
