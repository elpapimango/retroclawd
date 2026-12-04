; p04_mirror.s: chip RAM mirrors and the ROM mirror. Writes a word at $50100 then reads it at $50100+k*$80000 (k=0..3), then reads the ROM's
; first word at $F80000+k*$10000 for k=0..7 and at $E00000,$E40000,$E80000,$F00000,$F40000,$FC0000. Results from $40004 (words).
; $40000 = $600DF00D when done.
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.w  #$beef,$50100
    lea     $40004,a2
    lea     $50100,a0
    moveq   #3,d1
c1: move.w  (a0),(a2)+
    adda.l  #$80000,a0
    dbra    d1,c1
    lea     $f80000,a0
    moveq   #7,d1
r1: move.w  (a0),(a2)+
    adda.l  #$10000,a0
    dbra    d1,r1
    move.w  $e00000,(a2)+
    move.w  $e40000,(a2)+
    move.w  $f00000,(a2)+
    move.w  $f40000,(a2)+
    move.w  $fc0000,(a2)+
    move.w  $fe0000,(a2)+
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
