; Runs the list `steps` (made by regss.py) instead of the copy loop: every step is a read or a write by this processor or, through
; the communication words, by the master SH-2. What is read goes to work RAM from $FF0000, one long each.
; A step: byte who and what (see below), byte size (1, 2, 4), word 0, long address, long value.
setup:  lea     COMM,a1
        moveq   #0,d0
        move.l  d0,8(a1)
        move.l  d0,4(a1)
        move.l  d0,(a1)
        lea     $FF0000,a0
        lea     steps,a2
        move.w  #$8004,$C00004          ; the display on, or its blank flag never falls
        move.w  #$8144,$C00004
        move.w  #$8C81,$C00004
        moveq   #0,d7                   ; steps the SH-2 has done
g_next: moveq   #0,d0
        move.b  (a2)+,d0
        moveq   #0,d1
        move.b  (a2)+,d1
        addq.l  #2,a2
        movea.l (a2)+,a3
        move.l  (a2)+,d2
        tst.b   d0
        beq.w     g_end
        cmpi.b  #1,d0                   ; 1: read here
        beq.w     g_read
        cmpi.b  #2,d0                   ; 2: write here
        beq.w     g_write
        cmpi.b  #3,d0                   ; 3: wait `value` loops
        beq.w     g_wait
        cmpi.b  #4,d0                   ; 4: wait for the start of a vertical blank
        beq.w     g_blank
; 5 read, 6 write, 7 status register: the SH-2
        addq.w  #1,d7
        andi.w  #$7F,d7
        move.l  a3,4(a1)
        move.l  d2,8(a1)
        move.b  d7,d3
        lsl.w   #8,d0
        or.w    d1,d0
        move.w  d0,$E(a1)
        move.w  d7,(a1)
g_ack:  cmp.w   2(a1),d7
        bne.s   g_ack
        cmpi.w  #$500,d0
        bcs.w     g_next
        cmpi.w  #$600,d0
        bcc.w     g_next
        move.l  8(a1),(a0)+
        bra.w     g_next
g_read: moveq   #0,d0
        cmpi.b  #1,d1
        beq.s   g_r1
        cmpi.b  #2,d1
        beq.s   g_r2
        move.l  (a3),d0
        bra.s   g_r4
g_r1:   move.b  (a3),d0
        bra.s   g_r4
g_r2:   move.w  (a3),d0
g_r4:   move.l  d0,(a0)+
        bra.w     g_next
g_write: cmpi.b  #1,d1
        beq.s   g_w1
        cmpi.b  #2,d1
        beq.s   g_w2
        move.l  d2,(a3)
        bra.w     g_next
g_w1:   move.b  d2,(a3)
        bra.w     g_next
g_w2:   move.w  d2,(a3)
        bra.w     g_next
g_wait: subq.l  #1,d2
        bne.s   g_wait
        bra.w     g_next
g_blank: move.w  $C00004,d0
        btst    #3,d0
        bne.s   g_blank
g_b1:   move.w  $C00004,d0
        btst    #3,d0
        beq.s   g_b1
        bra.w     g_next
g_end:  move.l  #$600D600D,$FFFFF0
g_halt: bra.s   g_halt
finish: rts
steps:
        .include "regss.inc"
