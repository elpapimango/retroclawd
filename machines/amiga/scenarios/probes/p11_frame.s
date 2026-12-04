; p11_frame.s: the length of a frame. CIA-A timer A (continuous, E clock, latch $FFFF) with timer B counting its underflows
; measures the time between the 1st and the 51st frame boundary (V falls from over 250 to under 100). Interrupts and DMA off.
; Results at $40000: +0 $600DF00D, +4 TB counter, +6 TA counter (word each), +8 number of boundaries seen.
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.b  #$7f,$bfed01        ; no CIA-A interrupts
    move.b  #$00,$bfee01        ; stop both timers first (Kickstart left them running)
    move.b  #$00,$bfef01
    move.b  #$ff,$bfe401        ; TA latch lo
    move.b  #$ff,$bfe501        ; TA latch hi (stopped timer: the counter loads)
    move.b  #$ff,$bfe601
    move.b  #$ff,$bfe701
    moveq   #0,d6               ; boundary count
    moveq   #0,d3               ; previous V
w1: bsr.w   getv
    cmp.w   #250,d3
    blt.w     w1b
    cmp.w   #100,d0
    bge.w     w1b
    bra.w     start
w1b: move.w d0,d3
    bra.w     w1
start:
    move.b  #$41,$bfef01
    move.b  #$11,$bfee01        ; CRA: force load + start (E clock, continuous)
    move.b  #$01,$bfee01
    moveq   #0,d3
    move.w  d0,d3
w2: bsr.w   getv
    cmp.w   #250,d3
    blt.w     w2b
    cmp.w   #100,d0
    bge.w     w2b
    addq.w  #1,d6
    cmp.w   #50,d6
    beq.w     fin
w2b: move.w d0,d3
    bra.w     w2
fin:
    move.b  #$00,$bfee01
    move.b  #$00,$bfef01
    moveq   #0,d0
    move.b  $bfe701,d0
    lsl.w   #8,d0
    move.b  $bfe601,d0
    move.w  d0,$40004
    moveq   #0,d0
    move.b  $bfe501,d0
    lsl.w   #8,d0
    move.b  $bfe401,d0
    move.w  d0,$40006
    move.w  d6,$40008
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
