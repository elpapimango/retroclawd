; The addresses the manual gives to nothing, from the 68000's side: a read, and a read after a write, of each.
setup:  rts
finish: lea     o_list(pc),a1
o_next: move.l  (a1)+,d0
        beq.s   o_end
        movea.l d0,a2
        move.w  (a2),(a0)+
        move.w  #$5A5A,(a2)
        nop
        move.w  (a2),(a0)+
        bra.s   o_next
o_end:  rts
o_list: dc.l    $A1510E,$A15140,$A15170,$A1518C,$A151A0,$A151FC,0
