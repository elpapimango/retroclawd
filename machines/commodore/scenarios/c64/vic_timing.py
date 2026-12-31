"""Builds the VIC-II timing probe for each chip and runs it in VICE's x64sc (a black box).

    vic_timing.py DIR [--rcasm PATH] [--x64sc PATH]

DIR gets p63/p65/p64.prg (6569, 6567R8, 6567R56A: named after the cycles of a line) and ref63/ref65/ref64.bin, the memory
$4000-$53FF each leaves in VICE; `crates/machines/c64/tests/vic_timing.rs` compares ours with them. What is in it: from
$4000, CIA timer values read every 16 cycles with one sprite on (sprites 0-7, then all), each from eight starting cycles;
$5200, the timer over one frame; $5300, the timer after sprite 0 was enabled in one of 68 successive cycles of its line,
which shows the last cycle that still starts its DMA."""

import argparse, pathlib, re, subprocess

CHIPS = {63: "6569", 65: "6567", 64: "6567r56a"}


def pad(n):   # n cycles, n>=2
    out=[]
    if n%2: out.append(' bit $ea'); n-=3
    return '\n'.join(out+[' nop']*(n//2))


def slide(n):
    return ' .byte '+','.join(['$c9']*(n-2)+['$24','$ea'])


def sync(line):
    """`sync` returns at the same cycle of raster line 90, with CIA 1's timer A just started; `frame` waits for line 0."""
    return f"""frame: lda $d011
 bpl frame
f2: lda $d011
 bmi f2
 rts
sync: jsr frame
 lda $d012
 sta prev
s1: lda $d012
 tay
 sec
 sbc prev
 sty prev
 cmp #2
 beq s2
{pad(line + 1 - 23)}
 jmp s1
s2: 
s3: lda $d012
 cmp #90
 beq s4
{pad(line-11)}
 jmp s3
s4: lda $dc04
 sta tlo
 lda $dc05
 sta thi
 lda #$ff
 sta $dc04
 sta $dc05
 lda #$11
 sta $dc0e
 rts
"""


def source(line):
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
 ldx #15
 lda #100
ypos: sta $d000,x
 dex
 bpl ypos
 jsr frame
 jsr frame
 lda #$40
 sta store+2
 lda #0
 sta store+1
 sta spr
nextspr: lda #0
 sta delay
nextdelay: jsr sync
 ldx spr
 lda masks,x
 sta $d015
 lda #7
 sec
 sbc delay
 sta br+1
 clc
br: bcc br+2
{slide(9)}
 ldy #0
rec: lda $dc04
store: sta $4000,y
 iny
 cpy #64
 bne rec
 lda #0
 sta $d015
 lda store+1
 clc
 adc #64
 sta store+1
 bcc nocarry
 inc store+2
nocarry: inc delay
 lda delay
 cmp #8
 bne nextdelay
 inc spr
 lda spr
 cmp #9
 bne nextspr
; frame length
 jsr sync
 jsr sync
 lda $5404
 lda tlo
 sta $5200
 lda thi
 sta $5201
; the cycle of the last sprite DMA check
 lda #0
 sta delay
nexte: jsr sync
 ldx #117
w1: dex
 bne w1
 lda #68
 sec
 sbc delay
 sta br2+1
 lda #1
 clc
br2: bcc br2+2
{slide(70)}
 sta $d015
 ldx #0
w2: dex
 bne w2
w3: dex
 bne w3
 lda $dc04
 ldy $dc05
 pha
 lda delay
 asl a
 tax
 pla
 sta $5300,x
 tya
 sta $5301,x
 lda #0
 sta $d015
 inc delay
 lda delay
 cmp #68
 beq done
 jmp nexte
done: lda #7
 sta $d020
end: jmp end
{sync(line)}masks: .byte 1,2,4,8,16,32,64,128,255
spr: .byte 0
delay: .byte 0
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
    runs = []
    for line, chip in CHIPS.items():
        (args.dir / f"p{line}.asm").write_text(source(line))
        subprocess.run([args.rcasm, f"p{line}.asm", "--cpu", "6502", "-f", "prg", "-o", f"p{line}.prg", "--symbols", f"p{line}.sym", "--force"],
                       cwd=args.dir, check=True)
        end = re.search(r"^end = \$(\w+)", (args.dir / f"p{line}.sym").read_text(), re.M)[1]
        (args.dir / f"p{line}.mon").write_text(f'bsave "ref{line}.bin" 0 4000 53ff\nquit\n')
        (args.dir / f"ref{line}.bin").unlink(missing_ok=True)
        runs.append(subprocess.Popen(
            [args.x64sc, "-default", "-VICIImodel", chip, "-warp", "-sounddev", "dummy", "-initbreak", f"0x{end}", "-moncommands",
             f"p{line}.mon", "-limitcycles", "60000000", "-autostartprgmode", "1", "-autostart", f"p{line}.prg"],
            cwd=args.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    for run in runs:
        run.wait(timeout=100)
    for line in CHIPS:
        assert (args.dir / f"ref{line}.bin").stat().st_size == 0x1400, f"no dump for {CHIPS[line]}"


if __name__ == "__main__":
    main()
