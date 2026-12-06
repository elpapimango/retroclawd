; p32_disk_read.s: disk DMA reads from DF0 (the probe's own boot disk). Results from $40000: $600DF00D, then per test a record
;  { len.w, stamp.l (before the second DSKLEN write), stamp.l (after DSKBLK), intreqr.w, dskbytr.w, timeout.w } and the DSKBYTR bursts.
; A stamp is { TB.w, TA.w }: CIA-A timer B counts timer A underflows (both count down from $FFFF; one tick = 10 colour clocks / 2).
; Buffers: test 1 $60000 (a revolution and more), 2 $64000 (WORDSYNC), 3-6 $65000.., 7 $69000 (one DSKLEN write), 8 $6A000 (length 0).
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    lea     $bfe001,a5
    lea     $bfd000,a4
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    ; CIA-A timers: A continuous from $FFFF, B counts A's underflows
    move.b  #0,$e00(a5)
    move.b  #0,$f00(a5)
    move.b  #$ff,$400(a5)
    move.b  #$ff,$500(a5)
    move.b  #$ff,$600(a5)
    move.b  #$ff,$700(a5)
    move.b  #$11,$e00(a5)
    move.b  #$51,$f00(a5)
    ; the buffers hold $5555 until a read changes them
    lea     $60000,a0
    move.w  #$2bff,d0
fill: move.l #$55555555,(a0)+
    dbra    d0,fill
    lea     $40004,a2
    ; motor on, DF0 selected, wait for /RDY, seek to track 0
    move.b  #$ff,$300(a4)
    move.b  #$ff,$100(a4)
    move.b  #$7f,$100(a4)
    move.b  #$77,$100(a4)
rdy: btst   #5,(a5)
    bne.s   rdy
seek: btst  #4,(a5)
    beq.s   at0
    move.b  #$76,$100(a4)
    move.b  #$77,$100(a4)
    bsr     pause
    bra.s   seek
at0:
    ; test 1: a revolution and more, no sync
    move.w  #$2000,d0
    moveq   #0,d6
    lea     $60000,a0
    bsr     runtest
    ; test 2: WORDSYNC $4489, 256 words
    move.w  #$4489,$7e(a6)
    move.w  #$0100,d0
    moveq   #1,d6
    lea     $64000,a0
    bsr     runtest
    ; tests 3-6: lengths 1, 2, 100, $1000 without sync
    moveq   #0,d6
    move.w  #1,d0
    lea     $65000,a0
    bsr     runtest
    move.w  #2,d0
    lea     $65100,a0
    bsr     runtest
    move.w  #100,d0
    lea     $65200,a0
    bsr     runtest
    move.w  #$1000,d0
    lea     $66000,a0
    bsr     runtest
    ; test 7: one DSKLEN write only: no DMA
    move.w  #$0400,$9e(a6)
    move.w  #$0002,$9c(a6)
    move.l  #$69000,$20(a6)
    move.w  #$8100,$24(a6)
    move.w  #$8210,$96(a6)
    bsr     waitblk
    move.w  #$0100,(a2)+
    move.w  d5,(a2)+
    move.w  $1e(a6),(a2)+
    move.w  #$0000,$24(a6)
    ; test 8: length 0 (two writes)
    move.w  #$8000,d0
    moveq   #0,d6
    lea     $6a000,a0
    bsr     runtest
    ; test 9: DSKBYTR bursts while a DMA runs, without sync and with WORDSYNC
    move.w  #$0400,$9e(a6)
    move.w  #$0002,$9c(a6)
    move.l  #$6b000,$20(a6)
    move.w  #$8040,$24(a6)
    move.w  #$8040,$24(a6)
    moveq   #47,d2
bur1: move.w $1a(a6),(a2)+
    dbra    d2,bur1
    bsr     waitblk
    move.w  $1a(a6),(a2)+
    move.w  #$8400,$9e(a6)
    move.w  #$0002,$9c(a6)
    move.l  #$6b100,$20(a6)
    move.w  #$8040,$24(a6)
    move.w  #$8040,$24(a6)
    moveq   #63,d2
bur2: move.w $1a(a6),(a2)+
    dbra    d2,bur2
    bsr     waitblk
    move.w  $1a(a6),(a2)+
    ; test 10: from the index pulse: 768 words without sync, to find where sector 0 starts
    move.b  $d00(a4),d0
ixw: btst   #4,$d00(a4)
    beq.s   ixw
    move.w  #$0300,d0
    moveq   #0,d6
    lea     $6c000,a0
    bsr     runtest
    move.l  #$600df00d,$40000
done: bra.s done

pause:
    move.w  #3000,d7
pz: dbra    d7,pz
    rts

; stamp: append TB and TA (read consistently) to (a2)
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
    move.b  $700(a5),d4
    lsl.w   #8,d4
    move.b  $600(a5),d4
    cmp.w   d3,d4
    bne.s   stamp
    move.w  d3,(a2)+
    move.w  d1,(a2)+
    rts

; waitblk: poll INTREQ bit 1 (DSKBLK) up to 0.5 s: d5 = 0 seen, 1 timeout
waitblk:
    move.l  #300000,d7
wb: btst    #1,$1f(a6)
    bne.s   wbok
    subq.l  #1,d7
    bne.s   wb
    moveq   #1,d5
    rts
wbok: moveq #0,d5
    rts

; runtest: d0 = length word (the DMA needs the write twice, bit 15 set by the caller or added here), d6 = 1 for WORDSYNC, a0 = buffer
runtest:
    move.w  #$0400,$9e(a6)
    tst.w   d6
    beq.s   rt1
    move.w  #$8400,$9e(a6)
rt1: move.w #$0002,$9c(a6)
    move.l  a0,d2
    move.w  d2,$22(a6)
    swap    d2
    move.w  d2,$20(a6)
    move.w  #$8210,$96(a6)
    ori.w   #$8000,d0
    move.w  d0,$24(a6)
    move.w  d0,(a2)+
    bsr     stamp
    move.w  d0,$24(a6)
    bsr     waitblk
    bsr     stamp
    move.w  $1e(a6),(a2)+
    move.w  $1a(a6),(a2)+
    move.w  d5,(a2)+
    move.w  #$0000,$24(a6)
    rts
