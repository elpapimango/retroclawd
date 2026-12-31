"""The Arcade Card, `$1803` bit 1 and the CD audio's level (facts A1-A4, D26) in Beetle PCE Fast and here.

    python arcade_probe.py WORKDIR --disc SOURCE_DISC --core DLL --system DIR --rcasm EXE [--seed N]

Builds a test disc (examples/mkdisc.rs; the source disc gives the BIOS its licence text) whose program first plays track 1 and notes
`$1803` and `$1805/$1806`, then does some 3000 random accesses to the Arcade Card's registers and data banks and keeps every byte read.
"""
import argparse, pathlib, random, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]
ap = argparse.ArgumentParser()
ap.add_argument("work", type=pathlib.Path)
for name in ("disc", "core", "system", "rcasm"):
    ap.add_argument("--" + name, required=True)
ap.add_argument("--seed", type=int, default=1)
a = ap.parse_args()
a.work = a.work.resolve()
a.work.mkdir(parents=True, exist_ok=True)

rng = random.Random(a.seed)
ops, reads = [], []
while len(reads) < 1900:
    port = rng.randrange(4) << 4
    kind = rng.randrange(20)
    if kind < 2:      # an address near the others, so that ports meet
        base = rng.choice([0, 0x1FFFF0, 0x12345 & ~15, 0xFFFFF0]) + rng.randrange(16)
        ops += [(1, port + 2 + i, base >> 8 * i & 255) for i in range(3)]
    elif kind < 4:
        ops += [(1, port + 5, rng.choice([0, 1, 5, 0xF8, 0xFF])), (1, port + 6, rng.choice([0, 0, 0xFF]))]
    elif kind < 5:
        ops += [(1, port + 7, rng.choice([0, 1, 2, 0xFF])), (1, port + 8, rng.choice([0, 0, 0xFF]))]
    elif kind < 6:
        ops.append((1, port + 9, rng.randrange(256)))
    elif kind < 7:
        ops.append((1, port + 10, rng.randrange(256)))
    elif kind < 11:
        ops.append(rng.choice([(1, port + rng.randrange(2), rng.randrange(256)), (3, port >> 4, rng.randrange(256))]))
    elif kind < 14:
        ops.append(rng.choice([(2, port + rng.randrange(2), 0), (4, port >> 4, 0)]))
    elif kind < 17:
        ops.append((2, port + rng.randrange(16), 0))
    elif kind < 18:
        ops.append((1, 0xE0 + rng.randrange(6), rng.randrange(256)))
    else:
        ops.append((2, rng.choice([0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xF0, 0xFC, 0xFD, 0xFE, 0xFF, 0x80, 0xC5]), 0))
    reads = [o for o in ops if o[0] in (2, 4)]

source = (HERE / "cards" / "cddrive.asm").read_text(encoding="utf-8")
head = source[: source.index("cmds:")].replace("done:\n", "done:\n    jmp extra\n", 1)
program = head + """
cmds:
    .byte 10, $D8,$00,$01,0,0,0,0,0,0,$80  ; search track 1
    .byte 10, $D9,$02,$02,0,0,0,0,0,0,$80  ; play to track 2
    .byte 0
extra:
    ldx #0
five:                      ; $1803 eight times, from an even count of reads on
    lda $1803
    sta $2100,x
    inx
    cpx #8
    bne five
    lda #$00
    sta ptr
    lda #$22
    sta ptr+1
level:                     ; 170 times: take the level, then both of its bytes for both channels
    sta $1805
    ldy #0
    ldx #2
both:
    lda $1803
    and #$02
    sta (ptr),y
    iny
    lda $1805
    sta (ptr),y
    iny
    lda $1806
    sta (ptr),y
    iny
    dex
    bne both
    lda ptr
    clc
    adc #6
    sta ptr
    bcc same
    inc ptr+1
same:
    ldx #200
rest:
    dex
    bne rest
    lda ptr+1
    cmp #$26
    bne level
    lda #<table
    sta cmdp
    lda #>table
    sta cmdp+1
    lda #$00
    sta ptr
    lda #$28
    sta ptr+1
    tma #$08
    pha
traffic:
    ldy #1
    lda (cmdp),y
    tax
    iny
    lda (cmdp),y
    tay
    lda (cmdp)
    beq over
    cmp #1
    beq regw
    cmp #2
    beq regr
    pha
    txa
    ora #$40
    tam #$08               ; the port's bank at $6000
    pla
    cmp #3
    beq bankw
    lda $6123
    bra keep
bankw:
    tya
    sta $7001
    bra step
regw:
    tya
    sta $1A00,x
    bra step
regr:
    lda $1A00,x
keep:
    sta (ptr)
    inc ptr
    bne step
    inc ptr+1
step:
    pla
    pha
    tam #$08
    lda cmdp
    clc
    adc #3
    sta cmdp
    bcc traffic
    inc cmdp+1
    bra traffic
over:
    lda #$A5
    sta $27FF
stay:
    bra stay
table:
""" + "".join(f"    .byte {o},{r},{v}\n" for o, r, v in ops) + "    .byte 0,0,0\n"
(a.work / "p.asm").write_text(program, encoding="utf-8")
run = lambda cmd, **kw: subprocess.run([str(c) for c in cmd], check=True, capture_output=True, cwd=REPO, **kw)
run([a.rcasm, "--force", a.work / "p.asm", "-o", a.work / "p.bin"])
run(["cargo", "run", "-q", "--release", "-p", "pcengine", "--example", "mkdisc", "--target-dir", "target/vd", "--", a.disc,
     a.work / "p.bin", a.work])
script = a.work / "input.txt"
script.write_text("350 start\n370 -\n")
FRAMES = 900
run([sys.executable, "rctools/scripts/libretro_run.py", a.core, a.work / "test.cue", "--frames", FRAMES, "--system-dir", a.system,
     "--device", "0=1", "--input", script, "--out-ram", a.work / "ref.bin"])
import os
run(["cargo", "run", "-q", "--release", "-p", "pcengine", "--example", "probe", "--target-dir", "target/vd"], env=dict(
    os.environ, SYSCARD=str(pathlib.Path(a.system) / "syscard3.pce"), DISC=str(a.work / "test.cue"), FRAMES=str(FRAMES),
    PRESS="349:Joy1Run,369:-Joy1Run", CONSOLE="pce", RAMOUT=str(a.work / "our.bin"), ARCADE="1"))
ref, our = ((a.work / f"{n}.bin").read_bytes() for n in ("ref", "our"))
print("finished", *(hex(m[0x7FF]) for m in (ref, our)))
print("$1803 ", *(m[0x100:0x108].hex(" ") for m in (ref, our)), sep="\n  ")
for name, m in (("reference", ref), ("ours", our)):
    rows = [m[0x200 + 3 * i: 0x203 + 3 * i] for i in range(340)]
    print("level", name, "flags", "".join(str(r[0] >> 1) for r in rows[:12]),
          "greatest", *(max(r[1] | r[2] << 8 for r in rows if r[0] == f) for f in (0, 2) if any(r[0] == f for r in rows)))
n = len(reads)
wrong = [i for i in range(n) if ref[0x800 + i] != our[0x800 + i]]
print("Arcade Card:", n, "reads,", len(wrong), "different", [(i, reads[i][:2], hex(ref[0x800 + i]), hex(our[0x800 + i])) for i in wrong[:8]])
