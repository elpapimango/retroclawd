; p23_linef_frame.s: the frame a 68040 without FPU stacks for an FPU instruction (line F, vector 11). Case n at $50000+64n runs
; with a known stack; the handler stores SP-before minus SP-now at $40000+64n and 24 words of the frame at $40004+64n. The
; probe's own stack is saved in D6 and restored by the handler. Cases: 0 fnop ($F280 0000), 1 fmove.x fp0,fp1 ($F200 0480),
; 2 fmove.l (a0),fp0 ($F210 4000), 3 fsave (a1) ($F311), 4 a line F opcode with no coprocessor id 0 ($F680 .. move16? no: $F000 0000).
    .org $30000
    lea     sup(pc),a5
    jsr     -30(a6)
sup:
    move.w  #$2700,sr
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     handler(pc),a0
    lea     8,a1
    moveq   #61,d0
fill:
    move.l  a0,(a1)+
    dbra    d0,fill
    lea     table(pc),a2
    lea     $40000,a3
    lea     $50000,a4
    moveq   #4,d5
next:
    movea.l a4,a6
    move.w  (a2)+,(a6)+
    move.w  (a2)+,(a6)+
    move.w  (a2)+,(a6)+
    move.w  #$4e75,(a6)+
    move.l  sp,d6
    lea     $60000,a0
    lea     $60100,a1
    jsr     (a4)
    bra.s   resume
handler:
    move.l  d6,d7
    sub.l   sp,d7
    move.l  d7,(a3)
    lea     4(a3),a6
    moveq   #23,d4
    movea.l sp,a0
cpy:
    move.w  (a0)+,(a6)+
    dbra    d4,cpy
    move.l  d6,sp
resume:
    lea     64(a3),a3
    lea     64(a4),a4
    dbra    d5,next
    move.l  #$600dc0de,$40ffc
done:
    bra.s   done
table:
    dc.w    $f280,$0000,$0000
    dc.w    $f200,$0480,$0000
    dc.w    $f210,$4000,$0000
    dc.w    $f311,$0000,$0000
    dc.w    $f000,$0000,$0000
