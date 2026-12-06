; p58_copper_restart.s: does the Copper start its list again every frame? The list sets COLOR00 blue at the top, red from line $64.
; If the list ran once only the whole frame would be red (the red move at line $64 of the first frame stays in the register).
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    lea     $41000,a1
    lea     cop(pc),a0
    moveq   #7,d7
cc: move.l (a0)+,(a1)+
    dbra    d7,cc
    move.l  #$41000,$80(a6)
    move.w  d0,$88(a6)
    move.w  #$8380,$96(a6)
done: bra.s done
cop:
    dc.w    $180,$000F
    dc.w    $6401,$FFFE
    dc.w    $180,$0F00
    dc.l    $fffffffe
