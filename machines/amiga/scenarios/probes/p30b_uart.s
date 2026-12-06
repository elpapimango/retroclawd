; p30b_uart.s: transmit timing. SERPER = 99 (100 colour clocks a bit). Two bytes written back to back.
; results: $40000 magic, $40004 SERDATR idle, $40006 SERDATR with nothing connected after SERPER written,
; then rows of (VHPOSR, SERDATR, INTREQR&1) polled after each write.
    .org $30000
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.w  #$7fff,$dff09c
    lea     $40004,a2
    move.w  $dff018,(a2)+
    move.w  #99,$dff032
    move.w  $dff018,(a2)+
    move.w  #$0001,$dff09c
    move.w  $dff006,(a2)+
    move.w  #$0141,$dff030
    move.w  #59,d7
l1: move.w  $dff006,(a2)+
    move.w  $dff018,(a2)+
    move.w  $dff01e,d0
    andi.w  #$0801,d0
    move.w  d0,(a2)+
    dbra    d7,l1
    move.w  #$0141,$dff030
    move.w  $dff006,(a2)+
    move.w  #$0155,$dff030
    move.w  #139,d7
l2: move.w  $dff006,(a2)+
    move.w  $dff018,(a2)+
    move.w  $dff01e,d0
    andi.w  #$0801,d0
    move.w  d0,(a2)+
    dbra    d7,l2
    move.l  #$600df00d,$40000
done: bra.s done
