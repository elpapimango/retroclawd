"""irq_variants.py irq_probe.asm OUTDIR RCASM: builds irq192/224/240.sms, the probe in each picture height (fact V19).
Run each in a reference and in `cargo run -p sms --example ramdump` (PAL=1 for 50 Hz) and compare the RAM from $C100."""
import subprocess, sys, pathlib
src = pathlib.Path(sys.argv[1]).read_text(); out = pathlib.Path(sys.argv[2]); rcasm = sys.argv[3]
for name, r0, r1 in (('192', None, None), ('224', '06', '70'), ('240', '06', '68')):
    s = src
    if r0:
        on = r1; line_r1 = f'{int(r1, 16) & ~0x20:02X}'
        for a, b in (('regs:   .byte $04,$80, $60,$81', f'regs:   .byte ${r0},$80, ${on},$81'), ('ld a,$40\n', f'ld a,${line_r1}\n'), ('ld a,$14\n', 'ld a,$16\n'), ('ld a,$04\n', f'ld a,${r0}\n')):
            assert s.count(a) == 1, a
            s = s.replace(a, b)
    (out / f'irq{name}.asm').write_text(s)
    subprocess.run([rcasm, '--force', '-c', 'z80', '-f', 'bin', '-o', str(out / f'irq{name}.bin'), str(out / f'irq{name}.asm')], check=True, stdout=subprocess.DEVNULL)
    code = (out / f'irq{name}.bin').read_bytes(); rom = bytearray(0x8000); rom[:len(code)] = code
    rom[0x7FF0:0x7FF8] = b'TMR SEGA'; rom[0x7FFF] = 0x4C
    (out / f'irq{name}.sms').write_bytes(bytes(rom))
