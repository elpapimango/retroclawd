; pcm_main.s: the main-CPU half of the `pcm` Mega-CD probe, the same as regs_main.s (stub_main.s copies it to $FF1000 and runs it there). Results in work RAM from $FFF000 (big-endian):
;   $00.l  'MCDP'
;   $04.l  the long word at $000070 (the level 4 vector the H-INT vector register stands in for) as the BIOS leaves it
;   $08.w  $A12006 (H-INT vector register) as the BIOS leaves it
;   $0A.l  $000070 after writing $1234 to $A12006
;   $0E.w  $A12006 after that write
;   $10    16 words: the sub-CPU's results, its communication status words $A12020-$A1202F (see pcm_sub.s)
;   $30.l  'DONE'
    .org $FF1000
    move.w  #$2700,sr
    lea     $FFF000,a2
    move.l  #$4D434450,(a2)+
    move.l  $70,(a2)+
    move.w  $A12006,(a2)+
    move.w  #$1234,$A12006
    move.l  $70,(a2)+
    move.w  $A12006,(a2)+
    lea     $FFF010,a2
wait:
    cmpi.b  #$AA,$A1200F            ; the sub-CPU's flag: its results are in the status words
    bne.s   wait
    lea     $A12020,a0
    moveq   #7,d0
copy:
    move.w  (a0)+,(a2)+
    dbf     d0,copy
    lea     $FFF030,a2
    move.l  #$444F4E45,(a2)
done:
    bra.s   done
