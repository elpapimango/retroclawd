; pcm_sub.s: the sub-CPU half of the `pcm` Mega-CD probe: the PCM chip's sign convention (fact P6). Channel 0 plays at
; step 1.0, ENV and PAN full, from wave RAM bank 0, which holds one constant byte with the loop stop $FF at its end (loop
; address 0): first $FE (sign bit set, magnitude 126) for about half a second, then $7E (sign bit clear, magnitude 126) for
; as long, then the channel stops. Run with run_mcd_probe.py --audio: the direction of the output's step at each change
; tells which sign is positive, also in an emulator that filters out a constant level. Status word $20: $5AA5 at the end.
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
    move.b  #$FF,$FF0011            ; all channels off
    move.b  #$C0,$FF000F            ; sounding on, channel 0
    move.b  #$FF,$FF0001            ; ENV
    move.b  #$FF,$FF0003            ; PAN
    move.b  #$00,$FF0005            ; FDL
    move.b  #$08,$FF0007            ; FDH: step 1.0
    move.b  #$00,$FF0009            ; LSL
    move.b  #$00,$FF000B            ; LSH: loop address 0
    move.b  #$00,$FF000D            ; ST: start at 0
    move.b  #$FE,d0
    bsr.w   fill
    move.b  #$FE,$FF0011            ; channel 0 on
    bsr.w   delay
    move.b  #$7E,d0
    bsr.w   fill
    bsr.w   delay
    move.b  #$FF,$FF0011            ; all off
    move.w  #$5AA5,$FF8020
    move.b  #$AA,$FF800F
forever:
    bra.s   forever

; wave RAM bank 0 (sub $FF2001, odd bytes) with d0, the loop stop at its last byte
fill:
    move.b  #$80,$FF000F            ; sounding on, bank 0
    lea     $FF2001,a0
    move.w  #4094,d1
@byte:
    move.b  d0,(a0)
    addq.l  #2,a0
    dbf     d1,@byte
    move.b  #$FF,(a0)
    move.b  #$C0,$FF000F            ; back to channel 0
    rts

; about half a second at 12.5 MHz
delay:
    move.l  #300000,d1
@turn:
    subq.l  #1,d1
    bne.s   @turn
    rts
