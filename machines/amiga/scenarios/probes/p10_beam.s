; p10_beam.s: the beam counter. Interrupts and DMA off. Results at $40000:
;   +0   $600DF00D when done
;   +4   max V seen (word), +6 VPOSR at that moment, +8 OR of all VPOSR, +10 AND of all VPOSR
;   +12  min V seen after the first maximum (word; the V counter restarts at 0 or 1)
;   +16  256 pairs (VPOSR, VHPOSR) sampled back to back with a fixed loop
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    moveq   #0,d3
    moveq   #0,d4
    moveq   #0,d5
    move.w  #$ffff,d6
    move.w  #$ffff,d7
    lea     max(pc),a0
    move.w  #30000,d1
l1: move.w  $dff004,d0
    move.w  $dff006,d2
    or.w    d0,d5
    and.w   d0,d6
    move.w  d0,d4
    and.w   #1,d4
    lsl.w   #8,d4
    move.w  d2,d3
    lsr.w   #8,d3
    or.w    d4,d3
    cmp.w   (a0),d3
    bls.s   l2
    move.w  d3,(a0)
    move.w  d0,2(a0)
l2: dbra    d1,l1
    move.w  (a0),$40004
    move.w  2(a0),$40006
    move.w  d5,$40008
    move.w  d6,$4000a
    lea     $40010,a2
    move.w  #255,d1
b1: move.w  $dff004,(a2)+
    move.w  $dff006,(a2)+
    nop
    nop
    nop
    dbra    d1,b1
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
max:  dc.w 0
maxv: dc.w 0
