; p39_memlist.s: exec's memory list as the Kickstart built it. Results from $40000: $600DF00D, then per node (up to 8) { attrs.w, pad.w, lower.l, upper.l, free.l } = 16 bytes at $40010;
; $40004 = number of nodes, $40008 = SysBase, $4000C = MaxLocMem (SysBase+$3E).
    .org $30000
    .opt autobranch
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.l  4.w,a0
    move.l  a0,$40008
    move.l  $3e(a0),$4000c
    lea     $142(a0),a1             ; MemList header: lh_Head
    move.l  (a1),a1
    lea     $40010,a2
    moveq   #0,d6
nx: tst.l   (a1)                    ; the tail node has ln_Succ = 0
    beq.s   done
    move.w  14(a1),(a2)+            ; mh_Attributes
    move.w  #0,(a2)+
    move.l  20(a1),(a2)+            ; mh_Lower
    move.l  24(a1),(a2)+            ; mh_Upper
    move.l  28(a1),(a2)+            ; mh_Free
    addq.w  #1,d6
    move.l  (a1),a1
    cmp.w   #8,d6
    bne.s   nx
done:
    move.l  d6,$40004
    move.l  #$600df00d,$40000
fin: bra.s fin
