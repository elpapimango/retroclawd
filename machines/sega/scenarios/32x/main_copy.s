; The 68000's side of every 32X probe: starts both SH-2s, then stores the longs the master sends through the communication
; words into work RAM from $FF0000. Assembled at $880800, where the initial program (cartridge $3F0-$7FF) ends.
; Protocol: the master puts a long into words 4 and 5 and the number of the long (from 1) into word 0; the answer is the same
; number in word 1. Number $FFFF ends it.
COMM    equ $A15120
        .org $880800
start:  move.w  #$2700,sr
        lea     $FF0000,a0
        moveq   #0,d0
        move.w  #$3FFF,d1
m_clear: move.l  d0,(a0)+
        dbra    d1,m_clear
        lea     COMM,a1
m_m:     cmpi.l  #$4D5F4F4B,(a1)         ; "M_OK"
        bne.s   m_m
m_s:     cmpi.l  #$535F4F4B,4(a1)        ; "S_OK"
        bne.s   m_s
        jsr     setup
        lea     COMM,a1
        moveq   #0,d0
        move.l  d0,8(a1)
        move.l  d0,4(a1)
        move.l  d0,(a1)                 ; both go
        lea     $FF0000,a0
        moveq   #1,d2
m_next:  move.w  (a1),d0
        cmpi.w  #$FFFF,d0
        beq.s   m_end
        cmp.w   d2,d0
        bne.s   m_next
        move.l  8(a1),(a0)+
        move.w  d0,2(a1)
        addq.w  #1,d2
        bra.s   m_next
m_end:   move.l  #$600D600D,$FFFFF0
        jsr     finish
m_halt:  bra.s   m_halt
