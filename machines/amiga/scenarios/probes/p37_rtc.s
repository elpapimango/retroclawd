; p37_rtc.s: the RP5C01 clock at $DC0000 as the reference shows it (OS off).
; Results from $40000: $600DF00D; $40004 bytes $DC0000-$DC003F (64 bytes read as bytes); $40044 = the same after writing 5 to register 0 in bank 0 and
; 9 to register 2 in bank 2 (RAM) and reading them back: 4 bytes ($DC0003 bank 0, bank 1 reg A and B, bank 2 reg 2).
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    lea     $dc0000,a0
    lea     $40004,a2
    move.w  #63,d7
rd: move.b  (a0)+,(a2)+
    dbra    d7,rd
    lea     $dc0000,a0
    lea     $40044,a2
    move.b  #0,$37(a0)              ; mode: timer enable off, bank 0
    move.b  #5,$3(a0)
    move.b  $3(a0),(a2)+
    move.b  #1,$37(a0)              ; bank 1
    move.b  $2b(a0),(a2)+           ; reg A: 12/24 hours
    move.b  $2f(a0),(a2)+           ; reg B: leap year counter
    move.b  #2,$37(a0)              ; bank 2: RAM
    move.b  #9,$b(a0)
    move.b  $b(a0),(a2)+
    move.l  #$600df00d,$40000
done: bra.s done
