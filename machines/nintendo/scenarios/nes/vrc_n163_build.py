"""Makes probe cartridges for the boards no game at hand uses: Konami's VRC2, VRC4, VRC6 and VRC7 (mappers 21-26, 85) and Namco's 163
(19). Written for this project. Usage: vrc_n163_build.py RCASM OUTPUT_DIR [--silent]

Each cartridge scrolls a screen of all 256 tiles, whose shapes say which CHR bank they come from, and every 8 frames (32 with sound) changes the
PRG banks (whose numbers are drawn as tiles), the mirroring or the nametables, the pattern table and, on the chips that have one, the
line of an interrupt that swaps the CHR banks in mid-picture. The VRC6 and the 163 also play their voices, one after the other.
Compare the pictures with `ORACLE_ROMS=... cargo test --release -p nes --test oracle` and the sound, whose parts last 32 frames,
with `AUDIO_ROMS=... AUDIO_WINDOW=8 cargo test --release -p nes --test audio`."""
import pathlib
import subprocess
import sys
import tempfile

PHASES = 8


def pins(a, b):
    """The four register addresses of a board whose select pins are the address bits a and b."""
    return [0, a, b, a | b]


def vrc4(p, irq=True, mirrors=4):
    def chr_banks(base):
        out = []
        for slot in range(8):
            page = 0xB000 + 0x1000 * (slot // 2)
            bank = base + slot * 5
            out += [(page | p[slot % 2 * 2], bank & 15), (page | p[slot % 2 * 2 + 1], bank >> 4)]
        return out

    def phase(n):
        out = [(0x8000, n + 1), (0xA000, 14 - n), (0x9000, n % mirrors)]
        return out + ([(0x9000 | p[2], n >> 1 & 2)] if irq else [])

    def arm(n):
        line = 0x100 - (40 + 9 * n)
        return [(0xF000, line & 15), (0xF000 | p[1], line >> 4), (0xF000 | p[2], 2)]

    return dict(chr=chr_banks, phase=phase, arm=arm if irq else None, ack=[(0xF000 | p[2], 0)])


def vrc6(p):
    def phase(n):
        return [(0x8000, n), (0xC000, 13 - n), (0xB000 | p[3], 0xA0 | (n % 4) << 2)]

    return dict(chr=lambda base: [(0xD000 + 0x1000 * (s // 4) | p[s % 4], base + s * 5) for s in range(8)], phase=phase,
                arm=lambda n: [(0xF000, 0x100 - (40 + 9 * n)), (0xF000 | p[1], 2)], ack=[(0xF000 | p[1], 0)],
                sound=lambda n: [
                    (0x9000, 0x3F), (0x9000 | p[1], 0xFD), (0x9000 | p[2], 0x80 if n in (0, 3) else 0),
                    (0xA000, 0x7A if n != 5 else 0x8A), (0xA000 | p[1], 0x80), (0xA000 | p[2], 0x82 if n in (1, 3) else 0x02),
                    (0xB000, 0x2A), (0xB000 | p[1], 0x40), (0xB000 | p[2], 0x83 if n in (2, 3) else 0x03),
                    (0x9000 | p[3], 0)])


def vrc7(pin):
    def phase(n):
        return [(0x8000, n + 1), (0x8000 | pin, 14 - n), (0x9000, n + 3), (0xE000, n % 4)]

    return dict(chr=lambda base: [(0xA000 + 0x1000 * (s // 2) | pin * (s % 2), base + s * 5) for s in range(8)], phase=phase,
                arm=lambda n: [(0xE000 | pin, 0x100 - (40 + 9 * n)), (0xF000, 2)], ack=[(0xF000, 0)])


def n163():
    def phase(n):
        tables = [[0xE0, 0xE1, 0xE0, 0xE1], [0xE0, 0xE0, 0xE1, 0xE1], [0xE0, 0x05, 0xE1, 0x06], [0xE1, 0xE0, 0xE1, 0xE0]][n % 4]
        out = [(0xE000, n + 1), (0xE800, 14 - n | (0xC0 if n & 2 else 0)), (0xF000, n + 3)]
        return out + [(0xC000 + 0x800 * i, v) for i, v in enumerate(tables)]

    def arm(n):
        count = 0x7FFF - (40 + 9 * n) * 114
        return [(0x5000, count & 0xFF), (0x5800, 0x80 | count >> 8)]

    def sound(n):
        voices = [1, 1, 2, 4, 8, 1, 1, 1][n]
        out = [(0xF800, 0x80)]
        out += [(0x4800, v) for v in [0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]]
        for v in range(8):
            f = 0x2000 + 0x0A00 * v if n != 1 else 0x5000
            place = 0x10 if n == 5 else 0
            out += [(0xF800, 0xC0 + v * 8)]
            out += [(0x4800, b) for b in [f & 0xFF, 0, f >> 8 & 0xFF, 0, 0xF0 if n != 6 else 0xE0, 0, place,
                                          (voices - 1) << 4 | (15 if v >= 8 - voices else 0)]]
        return out

    # bank $E1 is nametable memory in the phases that let the lower table use it
    return dict(chr=lambda base: [(0x8000 + 0x800 * s, base + s * 5 if s != 3 else 0xE1) for s in range(8)], phase=phase, arm=arm,
                ack=[(0x5800, 0)], sound=sound)


BOARDS = {
    "19": (19, 0, n163()),
    "21-1": (21, 1, vrc4(pins(2, 4))),
    "21-2": (21, 2, vrc4(pins(0x40, 0x80))),
    "22": (22, 0, vrc4(pins(2, 1), irq=False, mirrors=2)),
    "23-1": (23, 1, vrc4(pins(1, 2))),
    "23-2": (23, 2, vrc4(pins(4, 8))),
    "23-3": (23, 3, vrc4(pins(1, 2), irq=False, mirrors=2)),
    "25-1": (25, 1, vrc4(pins(2, 1))),
    "25-2": (25, 2, vrc4(pins(8, 4))),
    "25-3": (25, 3, vrc4(pins(2, 1), irq=False, mirrors=2)),
    "24": (24, 0, vrc6(pins(1, 2))),
    "26": (26, 0, vrc6(pins(2, 1))),
    "85-1": (85, 1, vrc7(8)),
    "85-2": (85, 2, vrc7(16)),
}


def writes(pairs):
    lines, held = [], None
    for addr, value in pairs:
        if value != held:
            lines.append(f"        lda #${value & 0xFF:02X}")
            held = value
        lines.append(f"        sta ${addr:04X}")
    return "\n".join(lines)


def program(board, sound):
    chapters = []
    for n in range(PHASES):
        chapters.append(f"phase{n}:\n{writes(board['phase'](n) + (board['arm'](n) if board['arm'] else []))}\n        rts")
        play = board["sound"](n) if sound and "sound" in board else []
        chapters.append(f"sound{n}:\n{writes(play)}\n        rts")
    dispatch = "\n".join(f"        cmp #{n}\n        bne @no{n}\n        jmp %s{n}\n@no{n}:" for n in range(PHASES))
    return f"""        .cpu 6502
frame   = $00
part    = $01
        .org $E000
reset:  sei
        cld
        ldx #$40
        stx $4017
        ldx #$FF
        txs
        inx
        stx $2000
        stx $2001
        stx $4010
        stx $4015
        stx frame
        bit $2002
@w1:    bit $2002
        bpl @w1
@w2:    bit $2002
        bpl @w2
{writes(board['chr'](0) + board['phase'](0))}
        lda #$20
        sta $2006
        lda #0
        sta $2006
        ldy #8
        ldx #0
@nt:    txa
        sta $2007
        inx
        bne @nt
        inx                 ; the second table starts one tile on
        dey
        bne @nt
        lda #$3F
        sta $2006
        lda #0
        sta $2006
        ldx #0
@pal:   lda colours,x
        sta $2007
        inx
        cpx #16
        bne @pal
        lda #$0A
        sta $2001
        lda #$80
        sta $2000
        cli
main:   jmp main

nmi:    inc frame
        lda frame
{chr(10).join(["        lsr a"] * (5 if sound else 3))}
        and #7
        sta part
{writes(board['chr'](0))}
        lda part
        jsr phase
        lda #$20            ; the PRG banks' numbers
        sta $2006
        lda #$42
        sta $2006
        lda $8000
        sta $2007
        lda $A000
        sta $2007
        lda $C000
        sta $2007
        lda $9FFF
        sta $2007
        lda frame
        sta $2005
        lda #0
        sta $2005
        lda part            ; the pattern table changes with every other part
        and #1
        asl a
        asl a
        asl a
        asl a
        ora #$80
        sta $2000
        lda frame
        and #{31 if sound else 7}
        bne @done
        lda part
        jsr sound
@done:  rti

irq:    pha
{writes(board['ack'])}
{writes(board['chr'](0x30))}
        pla
        rti

phase:
{dispatch.replace('%s', 'phase')}
        rts
sound:
{dispatch.replace('%s', 'sound').replace('@no', '@so')}
        rts
{chr(10).join(chapters)}
colours:
        .byte $0F,$01,$21,$30, $0F,$06,$16,$26, $0F,$09,$19,$29, $0F,$04,$14,$24

        .org $FFFA
        .word nmi, reset, irq
"""


def main():
    rcasm, out = sys.argv[1], pathlib.Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    chr_rom = bytearray()  # 256 banks of 1 KiB: a tile's shape says which bank and which tile it is
    for bank in range(256):
        for tile in range(64):
            chr_rom += bytes([(tile * 4 ^ (row * 0x21)) & 0xFF for row in range(8)])
            chr_rom += bytes([(bank ^ (0x11 * row if row & 1 else 0)) & 0xFF for row in range(8)])
    for name, (mapper, submapper, board) in BOARDS.items():
        with tempfile.TemporaryDirectory() as d:
            source, prg = pathlib.Path(d, "main.asm"), pathlib.Path(d, "prg.bin")
            source.write_text(program(board, "--silent" not in sys.argv))
            subprocess.run([rcasm, str(source), "-o", str(prg)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            code = prg.read_bytes()
        assert len(code) == 0x2000, len(code)
        banks = b"".join(bytes([16 + b]) * 0x2000 for b in range(15)) + code
        # NES 2.0: 128 KiB PRG, 256 KiB CHR, 8 KiB of work RAM
        header = b"NES\x1a" + bytes([8, 32, (mapper & 15) << 4, mapper & 0xF0 | 8, submapper << 4, 0, 7, 0, 0, 0, 0, 0])
        (out / f"mapper{name}.nes").write_bytes(header + banks + bytes(chr_rom))


if __name__ == "__main__":
    main()
