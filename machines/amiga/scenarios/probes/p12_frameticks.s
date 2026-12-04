; p12_frameticks.s: CIA-A timer A (continuous, E clock) read at each frame boundary (V falls from over 250 to under 100). Results at $40000:
; +0 $600DF00D, +4 the 120 TA values (words). Differences give the E clocks per frame (modulo 65536: a frame is far shorter).
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.b  #$7f,$bfed01
    move.b  #$00,$bfee01
    move.b  #$ff,$bfe401
    move.b  #$ff,$bfe501
    move.b  #$11,$bfee01
    move.b  #$01,$bfee01
    moveq   #0,d6
    moveq   #0,d3
    lea     $40004,a2
loop:
    bsr.w   getv
    cmp.w   #250,d3
    blt.w   no
    cmp.w   #100,d0
    bge.w   no
    moveq   #0,d2
    move.b  $bfe501,d2
    lsl.w   #8,d2
    move.b  $bfe401,d2
    move.w  d2,(a2)+
    addq.w  #1,d6
    cmp.w   #120,d6
    beq.w   fin
no: move.w  d0,d3
    bra.w   loop
fin:
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
getv:
    move.w  $dff004,d1
    move.w  $dff006,d0
    lsr.w   #8,d0
    and.w   #1,d1
    lsl.w   #8,d1
    or.w    d1,d0
    rts
