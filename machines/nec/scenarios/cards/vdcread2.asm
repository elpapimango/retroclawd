; pce-vdcread2: the data ports with registers other than VRR selected. Writes $1234 to VRAM word $0100, sets MARR = $0100,
; then reads ports 2 and 3 with register 5, 0 and 2 selected: $40.. = (5: lo hi) (0: lo hi) (2: lo hi)
    .include "common.inc"
    .org $E000
start:
    preamble
    vdc 0,$00,$01           ; MAWR = $0100
    vdc 2,$34,$12           ; VWR: $1234
    vdc 1,$00,$01           ; MARR = $0100
    st0 #5
    lda $0002
    sta $40
    lda $0003
    sta $41
    st0 #0
    lda $0002
    sta $42
    lda $0003
    sta $43
    st0 #2
    lda $0002
    sta $44
    lda $0003
    sta $45
    lda #$5A
    sta $4F
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
