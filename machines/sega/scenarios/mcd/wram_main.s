; wram_main.s: the main-CPU half of the `wram` Mega-CD probe (see wram_sub.s). Results from $FFF000 (big-endian):
;   $00.l  'MCDP'
;   $04.w  $A12003 once the sub reports 1M mode
;   $06.w  $A12003 right after a byte write of $00 (DMNA = 0)    $08.w  after the sub toggled RET
;   $0A.w  $A12003 right after a byte write of $02 (DMNA = 1)    $0C.w  after the sub toggled RET
;   $10    the sub-CPU's eight status words
;   $30.l  'DONE'
; A wait gives up after 2000000 polls.
    .org $FF1000
    move.w  #$2700,sr
    lea     $FFF000,a2
    move.l  #$4D434450,(a2)+
    moveq   #$01,d1
    bsr.w   await
    moveq   #0,d0
    move.b  $A12003,d0
    move.w  d0,(a2)+
    move.b  #$00,$A12003
    move.b  $A12003,d0
    move.w  d0,(a2)+
    move.b  #$01,$A1200E
    moveq   #$02,d1
    bsr.w   await
    move.b  $A12003,d0
    move.w  d0,(a2)+
    move.b  #$02,$A12003
    move.b  $A12003,d0
    move.w  d0,(a2)+
    move.b  #$02,$A1200E
    move.l  #$AA,d1
    bsr.w   await
    move.b  $A12003,d0
    move.w  d0,(a2)+
    lea     $FFF010,a2
    lea     $A12020,a0
    moveq   #7,d0
copy:
    move.w  (a0)+,(a2)+
    dbf     d0,copy
    lea     $FFF030,a2
    move.l  #$444F4E45,(a2)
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
