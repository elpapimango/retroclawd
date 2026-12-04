; p26_f00000_dump.s: copies $F00000-$F0FFFF (64 KiB, longs) to $100000 in chip RAM, then $F10000-$F1FFFF to $110000.
    .org $30000
    lea     sup(pc),a5
    jsr     -30(a6)
sup:
    move.w  #$2700,sr
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     $f00000,a0
    lea     $100000,a1
    move.l  #$7fff,d0
cp:
    move.w  (a0)+,(a1)+
    dbra    d0,cp
    move.l  #$600dc0de,$400fc
done:
    bra.s   done
