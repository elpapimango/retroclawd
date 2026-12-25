; tone.s: YM2151 channel 0, one operator alone (algorithm 7), key code $4A: a sine of 440 Hz x 4 / 3.579545 = 491.68 Hz on the X68000's 4 MHz.
    .org $2000
start:
    bra.s   main
    nop
main:
    lea     table(pc),a0
next:
    moveq   #0,d1
    move.b  (a0)+,d1
    beq.s   done
    moveq   #0,d2
    move.b  (a0)+,d2
wait1:
    tst.b   $e90003
    bmi.s   wait1
    move.b  d1,$e90001
wait2:
    tst.b   $e90003
    bmi.s   wait2
    move.b  d2,$e90003
    bra.s   next
done:
    bra.s   done
table:
    dc.b    $08,$00         ; key off
    dc.b    $20,$c7         ; both sides, algorithm 7
    dc.b    $28,$4a,$30,$00 ; A, no fraction
    dc.b    $38,$00
    dc.b    $40,$01,$60,$10 ; first operator: multiple 1, level -12 dB
    dc.b    $48,$01,$68,$7f,$50,$01,$70,$7f,$58,$01,$78,$7f
    dc.b    $80,$1f,$a0,$00,$c0,$00,$e0,$0f
    dc.b    $08,$08         ; the first operator's key on
    dc.b    0,0
