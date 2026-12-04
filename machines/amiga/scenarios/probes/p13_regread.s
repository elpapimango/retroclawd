; p13_regread.s: what a word read of every custom register offset returns (the registers that change with the beam, VPOSR/VHPOSR, are
; sampled too and are not comparable). Interrupts and DMA off, everything else as Kickstart left it. $40000 = $600DF00D, then 256 words
; from $40004: the word read at $DFF000 + 2*i. The read goes through a register so the bus word that follows is not the program's.
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     $dff000,a0
    lea     $40004,a2
    moveq   #0,d1
    move.w  #255,d2
l1: move.w  (a0)+,(a2)+
    dbra    d2,l1
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
