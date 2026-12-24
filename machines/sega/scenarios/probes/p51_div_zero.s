; P51: what the 68000 stacks when it divides by zero (vector 5): the PC, as its distance from the start of the instruction, and the
; low byte of the status register. For DIVS Dn, DIVU (d16,An), DIVU #0 (an instruction of 2, 4 and 4 bytes) and DIVS (An)+.
; Result at RAM offset 0: for each a word (distance) and a word (status, CCR all set before).
; mkrom: --vector 5=0x204
    .org $200
    bra.w   main
divided:
    move.l  2(sp),d7
    sub.l   a4,d7
    move.w  d7,(a2)+
    move.w  (sp),d7
    and.w   #$FF,d7
    move.w  d7,(a2)+
    move.l  a5,2(sp)
    rte
main:
    lea     $FF0000,a2
    lea     $FF0100,a0
    clr.l   (a0)
    moveq   #0,d6
    move.l  #$12345,d0
    lea     i1(pc),a4
    lea     n1(pc),a5
    move    #$1F,ccr
i1: divs.w  d6,d0
n1: lea     i2(pc),a4
    lea     n2(pc),a5
    move    #$1F,ccr
i2: divu.w  2(a0),d0
n2: lea     i3(pc),a4
    lea     n3(pc),a5
    move    #$1F,ccr
i3: divu.w  #0,d0
n3: lea     i4(pc),a4
    lea     n4(pc),a5
    move    #$1F,ccr
i4: divs.w  (a0)+,d0
n4: bra.s   n4
