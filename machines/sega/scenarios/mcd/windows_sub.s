; windows_sub.s: the sub-CPU half of the `windows` Mega-CD probe (fact C16): only the loader, then it idles. The probe is
; the main CPU's reads of the cartridge-boot (mode 1) windows `$400000`, `$420000` and `$600000` next to the places they
; mirror (see windows_main.s).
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
    move.b  #$AA,$FF800F
forever:
    bra.s   forever
