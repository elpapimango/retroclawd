; What a CD32's address map answers (word and byte reads) and what an access costs (scan lines of 2000 accesses), for facts AK12 and AK13.
; Run by scenarios/cd32_trace.py --probe; results from $1D0000: per address word.w, byte.b, 0.b ; then per timing case lines.w
    .org $1c0000
    move.w #$2700,sr
    move.w #$7fff,$dff09a
    move.w #$7fff,$dff096
    lea $1d0000,a1
    lea addrs(pc),a2
l1: move.l (a2)+,d0
    beq.s l2
    movea.l d0,a0
    move.w (a0),(a1)+
    move.b 1(a0),(a1)+
    clr.b (a1)+
    bra.s l1
l2: lea $1d0200,a1
    lea cases(pc),a2
l3: move.l (a2)+,d0
    beq.s l9
    movea.l d0,a0
    ; wait for the start of a line 0 .. then count
    bsr.s run
    bra.s l3
l9: move.w #$dddd,(a1)+
end: bra.s end
run:
    lea $dff004,a3
w1: move.l (a3),d1
    andi.l #$1ff00,d1
    bne.s w1
w2: move.l (a3),d1
    andi.l #$1ff00,d1
    beq.s w2
    move.w #499,d2
rl: move.l (a0),d3
    move.l (a0),d3
    move.l (a0),d3
    move.l (a0),d3
    dbf d2,rl
    bsr.s stamp
w3: move.l (a3),d1
    andi.l #$1ff00,d1
    bne.s w3
w4: move.l (a3),d1
    andi.l #$1ff00,d1
    beq.s w4
    move.w #499,d2
wl: move.l d3,(a0)
    move.l d3,(a0)
    move.l d3,(a0)
    move.l d3,(a0)
    dbf d2,wl
stamp:
    move.l (a3),d1
    andi.l #$1ffff,d1
    move.l d1,(a1)+
    rts
addrs:
    dc.l $a00000,$a80000,$b00000,$b7fffe,$b80000,$b80002,$b80040,$b87ffe,$b88000,$b90000,$bc0000,$be0000,$bf0000
    dc.l $c00000,$c80000,$d00000,$d7fffe,$d80000,$da0000,$da8000,$daa000,$dc0000,$dc0002,$dd0000,$de0000,$de1000,$de1000,$dee000
    dc.l $df0000,$e00000,$e00002,$e7fffe,$e80000,$e90000,$ef0000,$f00000,$f00002,$f7fffe,$f80000,$200000,$400000,$9ffffe,$a00100,$b20000,0
cases:
    dc.l $100000,$b80038,$b80000,$e00000,$f80000,$b80030,0
