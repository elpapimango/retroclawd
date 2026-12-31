"""Builds a probe of the finer points of the VIC-II's bus and runs it in VICE's x64sc (a black box), PAL.

    vic_limits.py DIR [--rcasm PATH] [--x64sc PATH]

DIR gets limits.prg and limits.bin, the memory $4000-$7FFF it leaves in VICE; `crates/machines/c64/tests/vic_limits.rs`
compares ours with it. The parts (PARTS): sprite-sprite and sprite-background collisions for every X of a sprite against
one that stands still; the cycle in which the registers show them; what the c-accesses of a line that turns bad late
read; the cycles an REU transfer takes from each cycle of a line, and when it reads each byte; which dummy reads reach a chip."""

import argparse, pathlib, re, subprocess

from vic_timing import pad, slide, sync

STILL = (330, 340, 400, 480)
PAIRS = ((0, 1), (3, 7))
# name: (address, length)
PARTS = {
    "sprite-sprite": (0x4000, 0x1000), "sprite-background": (0x5000, 0x1000),
    "collision cycle": (0x6000, 0x100), "late bad line": (0x6100, 0x500), "REU cycles": (0x6600, 0x200),
    "REU bytes": (0x6800, 0x100), "dummy reads": (0x6900, 7),
}


def wait(n):
    """About n cycles, the same number every time."""
    outer = max(1, n // 1001)
    label = f"w{wait.n}"
    wait.n += 1
    rest = max(1, (n - outer * 1001) // 5)
    return f" ldx #{outer}\n{label}: ldy #199\n{label}b: dey\n bne {label}b\n dex\n bne {label}\n ldx #{rest}\n{label}r: dex\n bne {label}r"


wait.n = 0


def delayed(count):
    """Takes `count` - 1 - A more cycles (A = 0 to count - 1, count < 128)."""
    n = delayed.n
    delayed.n += 1
    return f" sta br{n}+1\n lda #{count - 1}\n sec\n sbc br{n}+1\n sta br{n}+1\n clc\nbr{n}: bcc br{n}+2\n{slide(count + 1)}"


delayed.n = 0


def store(label, start):
    """A subroutine that appends A to the results from `start`."""
    return f"{label}: sta ${start:04x}\n inc {label}+1\n bne {label}x\n inc {label}+2\n{label}x: rts"


def collisions():
    out = []
    for a, b in PAIRS:
        for x in STILL:
            k = collisions.n
            collisions.n += 1
            out.append(f"""
 lda #{1 << a | 1 << b}
 sta $d015
 lda #{x & 255}
 sta ${0xD000 + 2 * b:04x}
 lda #0
 sta xlo
 sta xhi
c{k}: lda xlo
 sta ${0xD000 + 2 * a:04x}
 lda #{(x >> 8) << b}
 ldy xhi
 beq c{k}l
 ora #{1 << a}
c{k}l: sta $d010
 jsr frame
 lda $d01e
 lda $d01f
 jsr frame
 lda $d01e
 jsr put1
 lda $d01f
 jsr put2
 inc xlo
 bne c{k}
 inc xhi
 lda xhi
 cmp #2
 bne c{k}
""")
    return "\n".join(out)


collisions.n = 0


def cycle(register, mask):
    k = cycle.n
    cycle.n += 1
    return f"""
 lda #0
 sta delay
y{k}: jsr sync
 lda $d01e
 lda $d01f
 lda #$ff
 sta $d019
 ldx #118
y{k}w: dex
 bne y{k}w
 lda delay
{delayed(126)}
 lda ${register:04x}
 and #{mask}
 jsr put3
 lda #$ff
 sta $d019
 inc delay
 lda delay
 cmp #126
 beq *+5
 jmp y{k}
"""


cycle.n = 0


def late(opcode, k):
    """The columns of the row whose c-accesses read $FF, eight at a time, with `opcode` after the write to $D011."""
    return f"""
 lda #0
 sta delay
l{k}: lda #0
 sta part
l{k}p: ldx part
 ldy #0
 lda #0
 sta $d010
 lda starts,x
l{k}s: sta $d000,y
 clc
 adc #8
 iny
 iny
 cpy #16
 bne l{k}s
 lda msbs,x
 sta $d010
 jsr sync
 lda #$1b
 sta $d011
{wait(19480)}
 lda delay
{delayed(126)}
 lda #$1d
 sta $d011
 {opcode}
 {opcode}
 {opcode}
 lda $d01f
 ldx #250
l{k}w: dex
 bne l{k}w
 lda $d01f
 jsr put4
 lda #0
 sta $d011
 inc part
 lda part
 cmp #5
 beq *+5
 jmp l{k}p
 inc delay
 lda delay
 cmp #126
 beq *+5
 jmp l{k}
"""


def reu(command, k):
    return f"""
 lda #0
 sta delay
r{k}: jsr sync
 lda #$1b
 sta $d011
{wait(20210)}
 jsr program
 lda delay
{delayed(63)}
 lda #{command}
 sta $df01
 lda $dc04
 ldx $dc05
 jsr put5
 txa
 jsr put5
 lda #0
 sta $d011
 inc delay
 lda delay
 cmp #63
 beq *+5
 jmp r{k}
"""


def source():
    dummy = "\n".join(f"""
 lda #$81
 sta $dc0d
 lda #0
 sta $dc05
 lda #20
 sta $dc04
 lda #$19
 sta $dc0e
 lda $dc0d
 ldy #20
d{k}: dey
 bne d{k}
 ldx #$10
 ldy #$10
{code}
 lda $dc0d
 jsr put7
""" for k, code in enumerate((" nop", " lda $dcfd,x", " lda ($fb),y", " sta $dbfd,x", " ldx #13\n lda $dc00,x\n lda #0", " inc $dcfd,x",
                              " lda $dbfd,x\n lda #0")))
    return f""".org $0801
 .byte $0b,$08,$0a,$00,$9e,$32,$30,$36,$31,$00,$00,$00
start:
 sei
 cld
 lda #$7f
 sta $dc0d
 sta $dd0d
 lda $dc0d
 lda $dd0d
 lda #0
 sta $d011
 sta $d015
 sta $d017
 sta $d01a
 sta $d010
 sta $d01b
 sta $d01c
 sta $d01d
 lda #$fd
 sta $fb
 lda #$dc
 sta $fc
 lda #$1c       ; screen $0400, characters $3000
 sta $d018
 ldx #0
fill: lda #1
 sta $0400,x
 sta $0500,x
 sta $0600,x
 sta $0700,x
 lda #0
 sta $d800,x
 sta $d900,x
 sta $da00,x
 sta $db00,x
 sta $3000,x
 sta $3700,x
 sta $3800,x
 inx
 bne fill
; part 1: sprites with the first and the last pixel of one row, over characters with one
 lda #$81
 sta $3008
 sta $3009
 sta $300a
 sta $300b
 sta $300c
 sta $300d
 sta $300e
 sta $300f
 lda #$80
 sta $3800
 lda #$01
 sta $3802
 ldx #7
ptr: lda #$e0
 sta $07f8,x
 dex
 bpl ptr
 ldx #15
 lda #100
ypos: sta $d000,x
 dex
 bpl ypos
 lda #$c8
 sta $d016
 jsr frame
 lda #$1b
 sta $d011
{collisions()}
; part 2: two sprites on top of each other
 lda #0
 sta $d011
 sta $d010
 lda #100
 sta $d000
 sta $d002
 lda #3
 sta $d015
{cycle(0xD01E, 255)}
{cycle(0xD019, 7)}
; part 3: only the character $FF shows, unless its colour makes it multicolor
 lda #0
 ldx #7
blank: sta $3008,x
 dex
 bpl blank
 lda #$55
 ldx #7
solid: sta $37f8,x
 dex
 bpl solid
 lda #$ff
 sta $3800
 lda #0
 sta $3802
 ldx #14
 lda #103
ylate: sta $d001,x
 dex
 dex
 bpl ylate
 lda #$ff
 sta $d015
 lda #$d8
 sta $d016
{late("nop", 0)}
{late("bit $24", 1)}
; part 4: the REU
 lda #$05
 sta $d015
{reu(0x90, 0)}
{reu(0x91, 1)}
{reu(0x92, 2)}
{reu(0x93, 3)}
 jsr sync
 lda #$1b
 sta $d011
{wait(20210)}
 jsr program
 lda #$04
 sta $df02
 lda #$dc
 sta $df03
 lda #255
 sta $df07
 lda #$80
 sta $df0a
 lda #$90
 sta $df01
 lda #0
 sta $df02
 sta $df04
 sta $df0a
 lda #$68
 sta $df03
 lda #$40
 sta $df05
 lda #255
 sta $df07
 lda #$91
 sta $df01
; part 5: dummy reads of a CIA's interrupt register
 lda #0
 sta $d011
 sta $d015
{dummy}
 lda #7
 sta $d020
end: jmp end
program: lda #0
 sta $df02
 sta $df04
 sta $df06
 sta $df08
 sta $df09
 sta $df0a
 lda #$20
 sta $df03
 lda #$40
 sta $df05
 lda #100
 sta $df07
 rts
{store("put1", PARTS["sprite-sprite"][0])}
{store("put2", PARTS["sprite-background"][0])}
{store("put3", PARTS["collision cycle"][0])}
{store("put4", PARTS["late bad line"][0])}
{store("put5", PARTS["REU cycles"][0])}
{store("put7", PARTS["dummy reads"][0])}
{sync(63)}
starts: .byte {",".join(str((24 + 64 * i) & 255) for i in range(5))}
msbs: .byte {",".join(str(sum(1 << n for n in range(8) if 24 + 64 * i + 8 * n > 255)) for i in range(5))}
xlo: .byte 0
xhi: .byte 0
delay: .byte 0
part: .byte 0
prev: .byte 0
tlo: .byte 0
thi: .byte 0
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir", type=pathlib.Path)
    ap.add_argument("--rcasm", default="rcasm")
    ap.add_argument("--x64sc", default="x64sc")
    args = ap.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    (args.dir / "limits.asm").write_text(source())
    subprocess.run([args.rcasm, "limits.asm", "--cpu", "6502", "-f", "prg", "-o", "limits.prg", "--symbols", "limits.sym", "--force"],
                   cwd=args.dir, check=True)
    symbols = dict(re.findall(r"^(\w+) = \$(\w+)", (args.dir / "limits.sym").read_text(), re.M))
    assert int(symbols["thi"], 16) < 0x3000, "the program reaches its characters"
    (args.dir / "limits.mon").write_text('bsave "limits.bin" 0 4000 7fff\nquit\n')
    (args.dir / "limits.bin").unlink(missing_ok=True)
    subprocess.run(
        [args.x64sc, "-default", "-VICIImodel", "6569", "-reu", "-reusize", "512", "-warp", "-sounddev", "dummy", "-initbreak", f"0x{symbols['end']}",
         "-moncommands", "limits.mon", "-limitcycles", "400000000", "-autostartprgmode", "1", "-autostart", "limits.prg"],
        cwd=args.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=110)
    assert (args.dir / "limits.bin").stat().st_size == 0x4000


if __name__ == "__main__":
    main()
