; windows_main.s: the main-CPU half of the `windows` Mega-CD probe (fact C16): long words read from the cartridge-boot
; (mode 1) windows and the places they should mirror, while the machine boots a disc. Results from $FFF000 (big-endian):
;   $00.l  'MCDP'
;   $04    longs read at $000000, $400000, $000100, $400100, $000200, $400200 (the BIOS and its window)
;   $1C    longs read at $020000 and $420000 (program RAM bank 0 and its window, with the sub-CPU's bus requested)
;   $24    longs read at $200000 and $600000 (word RAM and its window)
;   $2C.l  'DONE'
    .org $FF1000
    move.w  #$2700,sr
    lea     $FFF000,a2
    move.l  #$4D434450,(a2)+
    move.l  $000000,(a2)+
    move.l  $400000,(a2)+
    move.l  $000100,(a2)+
    move.l  $400100,(a2)+
    move.l  $000200,(a2)+
    move.l  $400200,(a2)+
    bset    #1,$A12001              ; the sub-CPU's bus
@granted:
    btst    #1,$A12001
    beq.s   @granted
    move.l  $020000,(a2)+
    move.l  $420000,(a2)+
    bclr    #1,$A12001
    move.l  $200000,(a2)+
    move.l  $600000,(a2)+
    move.l  #$444F4E45,(a2)
done:
    bra.s   done
