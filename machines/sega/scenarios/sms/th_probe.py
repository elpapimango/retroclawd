"""th_probe.py RCASM OUTDIR: assembles th_probe.asm into th_japan.sms (header region 3) and th_export.sms (region 4)."""
import pathlib
import subprocess
import sys

rcasm, out = sys.argv[1], pathlib.Path(sys.argv[2])
binary = out / 'th.bin'
subprocess.run([rcasm, '-c', 'z80', '-o', str(binary), '-f', 'bin', str(pathlib.Path(__file__).with_name('th_probe.asm'))], check=True)
for name, region in (('japan', 3), ('export', 4)):
    rom = bytearray(0x8000)
    code = binary.read_bytes()
    rom[:len(code)] = code
    rom[0x7FF0:0x7FF8] = b'TMR SEGA'
    rom[0x7FFF] = region << 4 | 0x0C
    (out / f'th_{name}.sms').write_bytes(bytes(rom))
