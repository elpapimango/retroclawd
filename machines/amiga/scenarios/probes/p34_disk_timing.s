; p34_disk_timing.s: drive timing and status lines. Results from $40000: $600DF00D, then
;  PRA reads (bytes) and stamps ({TB.w,TA.w}, both counting down from $FFFF; one tick = 5 colour clocks):
;  +4 PRA with DF0 selected before the motor starts; stamp at motor on; stamp at /RDY; PRA at /RDY; then 8 stamps of CIA-B FLAG (the index pulse),
;  then PRA before and after a step in and a step out (/CHNG), and the TK0 bit.
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    lea     $bfe001,a5
    lea     $bfd000,a4
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    move.b  #0,$e00(a5)
    move.b  #0,$f00(a5)
    move.b  #$ff,$400(a5)
    move.b  #$ff,$500(a5)
    move.b  #$ff,$600(a5)
    move.b  #$ff,$700(a5)
    move.b  #$11,$e00(a5)
    move.b  #$51,$f00(a5)
    lea     $40004,a2
    move.b  #$ff,$300(a4)
    move.b  #$ff,$100(a4)
    move.b  #$f7,$100(a4)       ; DF0 selected, motor off
    bsr     rdpra          ; PRA, motor off, selected
    move.b  #$7f,$100(a4)
    bsr     stamp
    move.b  #$77,$100(a4)       ; motor on with DF0 selected
    bsr     rdpra          ; PRA right after
rdy: btst   #5,(a5)
    bne.s   rdy
    bsr     stamp
    bsr     rdpra
    ; index pulses
    move.b  $d00(a4),d0         ; clear the CIA-B interrupt flags
    moveq   #7,d6
ix: btst    #4,$d00(a4)
    beq.s   ix
    bsr     stamp
    dbra    d6,ix
    ; /CHNG: before and after a step in and out
    bsr     rdpra
    move.b  #$75,$100(a4)       ; DIR inwards (low), /STEP falls
    move.b  #$77,$100(a4)
    bsr     pause
    bsr     rdpra
    move.b  #$76,$100(a4)       ; outwards
    move.b  #$77,$100(a4)
    bsr     pause
    bsr     rdpra
    bsr     rdpra
    ; motor off: /RDY and the identification
    move.b  #$ff,$100(a4)
    move.b  #$f7,$100(a4)
    bsr     rdpra
    move.b  #$ff,$100(a4)
    bsr     rdpra
    move.l  #$600df00d,$40000
done: bra.s done

rdpra:
    moveq   #0,d0
    move.b  (a5),d0
    move.w  d0,(a2)+
    rts

pause:
    move.w  #3000,d7
pz: dbra    d7,pz
    rts

; The timers run on between the byte reads, so a borrow can fall between two of them. Each high part is read before and after its low
; part, and the low part tells which of the two belongs to it. Reading again until it is stable would delay the stamp.
stamp:
    moveq   #0,d3
    move.b  $700(a5),d3
    lsl.w   #8,d3
    move.b  $600(a5),d3
    moveq   #0,d1
    move.b  $500(a5),d1
    lsl.w   #8,d1
    move.b  $400(a5),d1
    moveq   #0,d4
    move.b  $500(a5),d4
    tst.b   d1
    bpl.s   ta_ok           ; low byte small: no borrow before it was read
    lsl.w   #8,d4
    move.b  d1,d4
    move.w  d4,d1
ta_ok:
    moveq   #0,d4
    move.b  $700(a5),d4
    lsl.w   #8,d4
    move.b  $600(a5),d4
    tst.w   d1
    bpl.s   tb_ok           ; the same for TB, which counts TA's underflows
    move.w  d4,d3
tb_ok:
    move.w  d3,(a2)+
    move.w  d1,(a2)+
    rts
