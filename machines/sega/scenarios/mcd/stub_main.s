; stub_main.s: the main-CPU code on every probe disc, after the IP's security block (the BIOS loads the IP from disc offset
; $200 to $7FF and runs this at $FF0584, so it must stay within 0x7C bytes). It waits until the sub program's main routine
; runs (its flag $A1200F = $FC), takes the sub-CPU's bus (SBRQ, bit 1 of $A12001, until it is granted), copies the probe's
; main program (run_mcd_probe.py puts it at $7000 of program RAM, which the main CPU sees at $027000 with bank 0) to $FF1000,
; gives the bus back, answers $FE and runs the program there. Word RAM is not used: the BIOS leaves it in 1M mode.
    .org $FF0584
    move.w  #$2700,sr
started:
    cmpi.b  #$FC,$A1200F
    bne.s   started
    bset    #1,$A12001
granted:
    btst    #1,$A12001
    beq.s   granted
    lea     $027000,a0
    lea     $FF1000,a1
    move.w  #$3FF,d0
copy:
    move.l  (a0)+,(a1)+
    dbf     d0,copy
    bclr    #1,$A12001
    move.b  #$FE,$A1200E
    jmp     $FF1000
