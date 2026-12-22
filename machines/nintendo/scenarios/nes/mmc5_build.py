"""Makes the MMC5 probe cartridge `mmc5.nes` from `mmc5.asm`. Usage: mmc5_build.py RCASM OUTPUT.nes [SPLIT [SCROLL [FINEX]]] ($5200, $5201, fine X; numbers may be hex)"""
import pathlib
import subprocess
import sys
import tempfile

rcasm, output = sys.argv[1], pathlib.Path(sys.argv[2])
source = pathlib.Path(__file__).with_name('mmc5.asm')
settings = [int(a, 0) for a in sys.argv[3:]]
split, scroll, finex = settings + [0x8A, 0, 0][len(settings):]
with tempfile.TemporaryDirectory() as d:
    prg = pathlib.Path(d, 'prg.bin')
    main = pathlib.Path(d, 'main.asm')
    main.write_text(f'SPLIT = {split}\nSCROLL = {scroll}\nFINEX = {finex}\n' + source.read_text())
    subprocess.run([rcasm, str(main), '-o', str(prg)], check=True)
    program = prg.read_bytes()
assert len(program) == 0x2000, len(program)

# eight 4 KiB banks of tiles; a tile's shape says which bank and which tile it is
chr_rom = bytearray()
for bank in range(8):
    for tile in range(256):
        plane0 = [(tile ^ (row * 0x21)) & 0xFF for row in range(8)]
        plane1 = [(0xF0 >> ((row + bank) % 5)) & 0xFF for row in range(8)]
        chr_rom += bytes(plane0 + plane1)

# iNES: 2 x 16 KiB PRG, 4 x 8 KiB CHR, mapper 5
header = b'NES\x1a' + bytes([2, 4, 0x50, 0]) + bytes(8)
output.write_bytes(header + program * 4 + bytes(chr_rom))
