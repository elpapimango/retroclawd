    .org $30000
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.w  #399,$dff032
    move.w  #$0001,$dff09c
    move.w  $dff006,d1
    move.w  #0x0100,$dff030
w1: btst    #4,$dff018
    beq.s   w1
    move.w  $dff006,d2
    lea     $40004,a2
    move.w  d1,(a2)+
    move.w  d2,(a2)+
    move.l  #$600df00d,$40000
done: bra.s done
