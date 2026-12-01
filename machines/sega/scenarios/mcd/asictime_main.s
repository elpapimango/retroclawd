; asictime_main.s: the main-CPU half of the `asictime` Mega-CD probe (see asictime_sub.s), the same as asic_main.s;
; its image buffer copies are of no use here. Results from $FFF000 (big-endian):
;   $000.l 'MCDP'
;   $010   the sub-CPU's eight status words (busy-loop turns of runs 0-7)
;   $030.l 'DONE'
;   $100   the eight image buffers, 128 bytes each (run n at $100 + n x $80): word RAM $210000 + n x $100 seen by this CPU
; A wait gives up after 2000000 polls.
    .org $FF1000
    move.w  #$2700,sr
    lea     $FFF000,a2
    move.l  #$4D434450,(a2)
    moveq   #$01,d1
    bsr.w   await                   ; the sub is ready for word RAM
    bset    #1,$A12003              ; DMNA: word RAM to the sub-CPU
    move.l  #$AA,d1
    bsr.w   await
@back:
    btst    #0,$A12003
    beq.s   @back
    lea     $FFF010,a2
    lea     $A12020,a0
    moveq   #7,d0
@status:
    move.w  (a0)+,(a2)+
    dbf     d0,@status
    lea     $FFF100,a2
    lea     $210000,a0
    moveq   #7,d1
@buffer:
    move.l  a0,a1
    moveq   #31,d0
@long:
    move.l  (a1)+,(a2)+
    dbf     d0,@long
    lea     $100(a0),a0
    dbf     d1,@buffer
    move.l  #$444F4E45,$FFF030
done:
    bra.s   done

; waits until the sub-CPU's flag is d1
await:
    move.l  #2000000,d4
@poll:
    cmp.b   $A1200F,d1
    beq.s   @done
    subq.l  #1,d4
    bne.s   @poll
@done:
    rts
