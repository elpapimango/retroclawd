; p03_ram.s: where RAM answers. Writes the word $A500+n at the first word of every 64 KiB block of $C00000-$DFFFFF (slow range) and of
; $200000-$9FFFFF (Zorro II range), then reads every block back. Results: $40000 = $600DF00D when done; from $40004 the 32 slow-range words,
; then the 128 Zorro II words. A block that holds RAM reads back what was written (unless two blocks mirror one another).
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     $c00000,a0
    moveq   #31,d1
    move.w  #$a500,d0
w1: move.w  d0,(a0)
    addq.w  #1,d0
    adda.l  #$10000,a0
    dbra    d1,w1
    lea     $200000,a0
    move.w  #127,d1
    move.w  #$a600,d0
w2: move.w  d0,(a0)
    addq.w  #1,d0
    adda.l  #$10000,a0
    dbra    d1,w2
    lea     $40004,a2
    lea     $c00000,a0
    moveq   #31,d1
r1: move.w  (a0),(a2)+
    adda.l  #$10000,a0
    dbra    d1,r1
    lea     $200000,a0
    move.w  #127,d1
r2: move.w  (a0),(a2)+
    adda.l  #$10000,a0
    dbra    d1,r2
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
