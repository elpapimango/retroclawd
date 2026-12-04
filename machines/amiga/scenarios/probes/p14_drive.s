; p14_drive.s: the drive status lines on CIA-A port A with no disk in DF0. Results at $40000: +0 $600DF00D, then bytes:
;  +4 PRA now, +5 PRB now, +6 DDRA, +7 DDRB, +8 PRA with DF0 selected (motor off), +9 PRA with DF0 selected and motor on right away,
;  +10 PRA after ~30 frames of motor on, +11 PRA after deselecting (all selects high), then the same four reads of CIA-B PRB at +12..+15.
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     $40004,a2
    move.b  $bfe001,(a2)+
    move.b  $bfd100,(a2)+
    move.b  $bfe201,(a2)+
    move.b  $bfd300,(a2)+
    move.b  #$ff,$bfd300        ; DDRB all outputs
    move.b  #$f7,$bfd100        ; DF0 selected, motor off
    move.b  $bfe001,(a2)+
    move.b  #$77,$bfd100        ; DF0 selected, motor on
    move.b  $bfe001,(a2)+
    move.w  #30,d2
w1: move.w  $dff006,d0
    lsr.w   #8,d0
    cmp.w   #$40,d0
    bne.s   w1
w2: move.w  $dff006,d0
    lsr.w   #8,d0
    cmp.w   #$40,d0
    beq.s   w2
    dbra    d2,w1
    move.b  $bfe001,(a2)+
    move.b  #$ff,$bfd100        ; deselected, motor off
    move.b  $bfe001,(a2)+
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
