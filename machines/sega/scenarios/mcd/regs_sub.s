; regs_sub.s: the sub-CPU half of the `regs` Mega-CD probe, a sub program as the BIOS loads it at $6000 (the header layout
; is the one the owner's discs have: an 11-byte name, the offset of the user header at +$18, and in the user header the
; offsets of the init, main and level 2 routines, ended by 0). Its main routine writes eight words to the communication
; status registers ($FF8020-$FF802F, the main CPU reads them at $A12020) and then sets its flag ($FF800F) to $AA:
;   $20  $FF800A (CDC DMA address) as the BIOS leaves it
;   $22  $FF800A after writing $1234 to it
;   $24  $FF800A after a byte write of $03 to $FF8004 (the CDC mode register's high byte, the destination)
;   $26  $FF800A after writing $1234 again and a byte write of $00 to $FF8005 (the register address)
;   $28  $FF8030 (general purpose timer) as the BIOS leaves it
;   $2A  $FF8030 after writing $0055
;   $2C  $FF8004 (CDC mode / register address word) after the writes above
;   $2E  $5AA5 (marks the end)
    .org $6000
    dc.b    "MAIN-RCPROB"
    dc.b    0
    dc.w    0,0
    dc.l    0,0
    dc.l    $20
    dc.l    0
uhead:
    dc.w    init-uhead,main-uhead,int2-uhead,0
init:
    rts
int2:
    rts
main:
    ; the loader: the flag $FC tells the main CPU's stub (stub_main.s) that this program runs; it takes this CPU's bus, copies
    ; the probe's main program from $7000 (run_mcd_probe.py puts it there) and answers $FE
    move.b  #$FC,$FF800F
@copied:
    cmpi.b  #$FE,$FF800E
    bne.s   @copied
probe:
    move.w  $FF800A,$FF8020
    move.w  #$1234,$FF800A
    move.w  $FF800A,$FF8022
    move.b  #$03,$FF8004
    move.w  $FF800A,$FF8024
    move.w  #$1234,$FF800A
    move.b  #$00,$FF8005
    move.w  $FF800A,$FF8026
    move.w  $FF8030,$FF8028
    move.w  #$0055,$FF8030
    move.w  $FF8030,$FF802A
    move.w  #0,$FF8030
    move.w  $FF8004,$FF802C
    move.w  #$5AA5,$FF802E
    move.b  #$AA,$FF800F
forever:
    bra.s   forever
