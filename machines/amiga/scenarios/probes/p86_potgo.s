; p86_potgo.s: POTGOR for eight values of POTGO, once a frame for 100 frames (OS off): who wins on a pot pin that the machine drives and
; a pressed button pulls low. Hold the mouse buttons in PUAE: --lr=--device --lr=0=2, and --lr=--mouse --lr=FRAME:0,0:rm for each frame
; from 100 to 390 (l left, r right, m middle); --frames 390.
; Results from $40000: $600DF00D, then from $40100 a word for each value of the table, 16 bytes a frame.
    .org $30000
    .opt autobranch
    lea     $dff000,a6
    move.w  #$7fff,$9a(a6)
    move.w  #$7fff,$96(a6)
    move.w  #$7fff,$9c(a6)
    lea     $40100,a3
    move.w  #99,d7
frame:
    btst    #5,$1f(a6)
    beq.s   frame
    move.w  #$0020,$9c(a6)
    lea     values(pc),a2
    moveq   #7,d6
value:
    move.w  (a2)+,$34(a6)
    move.w  #400,d2                 ; several scan lines for the pins to settle
settle:
    dbra    d2,settle
    move.w  $16(a6),(a3)+
    dbra    d6,value
    dbra    d7,frame
    move.l  #$600df00d,$40000
done: bra.s done
values:
    dc.w    $0000,$ff00,$f600,$ef00,$fa00,$aa00,$0c00,$f000
