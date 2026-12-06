; p50_aga_col.s: AGA colour write semantics (LOCT). No bitplanes: the screen is COLOR00. A Copper list changes BPLCON3 and COLOR00 on
; successive lines; each stage's colour is read from the picture.
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    move.b  #0,$bfee01
    lea     $41000,a1
    lea     cop(pc),a0
    move.w  #63,d7
cc: move.l (a0)+,(a1)+
    dbra    d7,cc
    move.w  #$2c81,$8e(a6)
    move.w  #$f4c1,$90(a6)
    move.w  #$0200,$100(a6)
    move.l  #$41000,$80(a6)
    move.w  d0,$88(a6)
    move.w  #$8380,$96(a6)
done: bra.s done
cop:
    dc.w    $5001,$fffe
    dc.w    $106,$0000
    dc.w    $180,$0f5a
    dc.w    $6001,$fffe
    dc.w    $106,$0200
    dc.w    $180,$0123
    dc.w    $7001,$fffe
    dc.w    $106,$0000
    dc.w    $180,$0678
    dc.w    $8001,$fffe
    dc.w    $106,$0200
    dc.w    $180,$0000
    dc.w    $9001,$fffe
    dc.w    $106,$0000
    dc.w    $180,$0ace
    dc.w    $a001,$fffe
    dc.w    $106,$0200
    dc.w    $180,$0135
    dc.w    $b001,$fffe
    dc.w    $106,$0000
    dc.w    $180,$0fff
    dc.w    $c001,$fffe
    dc.w    $106,$0200
    dc.w    $180,$0fff
    dc.w    $d001,$fffe
    dc.w    $106,$0000
    dc.w    $180,$0000
    dc.l    $fffffffe
