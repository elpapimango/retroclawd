; p35_input.s: keyboard bytes and the controller ports, sampled once a frame for 400 frames (OS off).
; Results from $40000: $600DF00D, then $40004 key count.w, wire bytes at $40100 (b each, up to 200), frame samples from $40200:
;  { joy0dat.w, joy1dat.w, potgor.w, pra.b, icr.b } = 8 bytes a frame (icr = the ICR bits seen during the frame, OR-ed).
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    lea     $bfe001,a5
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    move.b  #0,$e00(a5)
    move.b  #0,$f00(a5)
    move.b  #$0f,$d00(a5)           ; mask off (data still latches)
    move.b  $d00(a5),d0             ; clear pending
    lea     $40100,a2
    lea     $40200,a3
    moveq   #0,d6                   ; key count
    move.w  #399,d7
frame:
    moveq   #0,d5                   ; ICR bits this frame
waitv:
    move.b  $d00(a5),d0
    btst    #3,d0
    beq.s   nokey
    or.b    d0,d5
    move.b  $c00(a5),d1
    move.b  d1,(a2)+
    addq.w  #1,d6
    move.b  #$40,$e00(a5)           ; handshake: SP output for ~200 us
    move.w  #150,d2
hs: dbra    d2,hs
    move.b  #0,$e00(a5)
    bra.s   waitv
nokey:
    or.b    d0,d5
    btst    #5,$1f(a6)
    beq.s   waitv
    move.w  #$0020,$9c(a6)
    move.w  $a(a6),(a3)+
    move.w  $c(a6),(a3)+
    move.w  $16(a6),(a3)+
    move.b  (a5),(a3)+
    move.b  d5,(a3)+
    dbra    d7,frame
    move.w  d6,$40004
    move.l  #$600df00d,$40000
done: bra.s done
