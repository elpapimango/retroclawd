; pce-vdcread: what reads of the video controller's ports give at power-on and after a VRAM read set-up. Stores to $40..:
; $0000 (status), $0001, $0002, $0003, $00FC-$00FF (the window's last mirror), then after MARR = $0000 and a read of the
; data ports: $0002, $0003, $00FE, $00FF.
    .include "common.inc"
    .org $E000
start:
    preamble
    lda $0001
    sta $41
    lda $0002
    sta $42
    lda $0003
    sta $43
    lda $00FC
    sta $44
    lda $00FD
    sta $45
    lda $00FE
    sta $46
    lda $00FF
    sta $47
    vdc 1,$00,$00           ; MARR = 0
    lda $0002
    sta $48
    lda $0003
    sta $49
    lda $00FE
    sta $4A
    lda $00FF
    sta $4B
    lda #$5A
    sta $4F
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
