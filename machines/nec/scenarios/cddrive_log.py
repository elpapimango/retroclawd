"""Prints the log the cddrive test-disc program (cards/cddrive.asm) leaves in RAM.

    python cddrive_log.py RAM.bin [RAM2.bin ...]

RAM.bin is the 8 KB of work RAM (bank $F8): the probe's RAMOUT, or libretro_run.py --out-ram (Beetle PCE's file is longer;
the first 8 KB are the same RAM). One line per command: the command byte, status, data-in bytes, polls until the drive
answered, the phases seen, phase-loop passes, $1803 at the first data byte and at the status byte, the first data bytes.
"""
import sys

for name in sys.argv[1:]:
    d = open(name, 'rb').read()
    print(name, 'finished' if d[0x1DFF] == 0x5A else 'NOT FINISHED')
    for i in range(28):
        r = d[0x1800 + i * 32:0x1800 + i * 32 + 32]
        if i > 0 and r[0] == 0 and r[7] == 0:
            break
        n = r[3] | r[4] << 8
        print(' cmd %02X st %02X n %5d wait %5d ph %02X tot %7d f1803 %02X/%02X data %s' % (
            r[0], r[1], n, r[5] | r[6] << 8, r[7], r[26] | r[27] << 8 | r[28] << 16, r[29], r[30],
            ' '.join('%02X' % x for x in r[8:8 + min(16, n)])))
