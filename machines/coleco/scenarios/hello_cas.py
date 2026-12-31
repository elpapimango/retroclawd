"""hello_cas.py OUT.cas: an MSX cassette image with a BASIC program saved as text."""
import sys

HEADER = bytes.fromhex("1FA6DEBACC137D74")
text = b'10 PRINT "HELLO FROM A TAPE"\r\n20 COLOR 1,3\r\n\x1a'
with open(sys.argv[1], "wb") as f:
    f.write(HEADER + b"\xea" * 10 + b"HELLO " + HEADER + text.ljust(256, b"\x1a"))
